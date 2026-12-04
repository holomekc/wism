//! Session behaviour against a scripted fake gateway.

#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::fmt::Write as _;
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use tokio::io::DuplexStream;
use tokio_util::codec::Framed;
use wism_gateway::codec::{Frame, FrameCodec};
use wism_gateway::session::{CloseReason, Event, Session, SessionConfig, SessionError};
use wism_proto::bundle::{EntryState, RequestEntry};
use wism_proto::logon::LogonState;
use wism_proto::message_type::MessageType;

struct FakeGateway(Framed<DuplexStream, FrameCodec>);

impl FakeGateway {
    async fn expect(&mut self, ty: MessageType) -> String {
        loop {
            let frame = tokio::time::timeout(Duration::from_secs(600), self.0.next())
                .await
                .expect("gateway waited too long")
                .expect("stream ended")
                .unwrap();
            if frame.msg_type == u16::from(MessageType::KeepAlive) && ty != MessageType::KeepAlive {
                continue;
            }
            assert_eq!(
                frame.msg_type,
                u16::from(ty),
                "unexpected frame {:?}",
                String::from_utf8_lossy(&frame.payload)
            );
            return String::from_utf8(frame.payload).unwrap();
        }
    }

    async fn reply(&mut self, ty: MessageType, xml: &str) {
        self.0
            .send(Frame {
                msg_type: ty.into(),
                payload: xml.as_bytes().to_vec(),
            })
            .await
            .unwrap();
    }

    /// Answers a tbreq with every requested info number set to `value`.
    async fn answer_bundle(&mut self, value: u8) -> String {
        let req = self.expect(MessageType::BundleRequest).await;
        self.answer(&req, value).await;
        req
    }

    async fn answer(&mut self, req: &str, value: u8) {
        let bn = attr(req, "bn");
        let entries = req.split("<ird ").skip(1).fold(String::new(), |mut s, e| {
            let _ = write!(
                s,
                r#"<irs se="{}" ba="{}" in="{}" dl="0x{value:02X}" dh="0x0" st="OK"/>"#,
                attr(e, "se"),
                attr(e, "ba"),
                attr(e, "in")
            );
            s
        });
        self.reply(
            MessageType::BundleResponse,
            &format!(r#"<tbres bn="{bn}" gw="1" st="OK">{entries}</tbres>"#),
        )
        .await;
    }
}

fn attr(xml: &str, name: &str) -> String {
    let xml = format!(" {xml}");
    let start = xml.find(&format!(" {name}=\"")).unwrap() + name.len() + 3;
    xml[start..].split('"').next().unwrap().to_owned()
}

fn read(n: u16) -> RequestEntry {
    RequestEntry::Read {
        seq: format!("A;{n}"),
        bus_address: 0x08,
        infonumbers: vec![n],
        sampling_secs: Some(60),
        service: None,
    }
}

fn start(config: SessionConfig) -> (Session, tokio::sync::mpsc::Receiver<Event>, FakeGateway) {
    let (client, server) = tokio::io::duplex(64 * 1024);
    let (session, events) = Session::start(client, config);
    (
        session,
        events,
        FakeGateway(Framed::new(server, FrameCodec)),
    )
}

const LOGON_OK: &str =
    r#"<direct-logon-response state="ok"><type>Link</type></direct-logon-response>"#;

#[tokio::test]
async fn logs_on_with_the_password() {
    let (session, _events, mut gw) = start(SessionConfig::default());
    let gateway = tokio::spawn(async move {
        let req = gw.expect(MessageType::LogonRequest).await;
        assert!(req.contains("<password>secret</password>"));
        gw.reply(MessageType::LogonResponse, LOGON_OK).await;
        gw
    });
    let res = session.logon("secret").await.unwrap();
    assert_eq!(res.state, LogonState::Ok);
    gateway.await.unwrap();
}

#[tokio::test]
async fn a_refused_logon_is_an_error_with_the_state() {
    let (session, _events, mut gw) = start(SessionConfig::default());
    tokio::spawn(async move {
        gw.expect(MessageType::LogonRequest).await;
        gw.reply(
            MessageType::LogonResponse,
            r#"<direct-logon-response state="busy"/>"#,
        )
        .await;
        gw
    });
    assert!(matches!(
        session.logon("x").await,
        Err(SessionError::LogonRefused(LogonState::Busy))
    ));
}

#[tokio::test]
async fn reads_the_system_config() {
    let (session, _events, mut gw) = start(SessionConfig::default());
    tokio::spawn(async move {
        gw.expect(MessageType::SystemConfigRequest).await;
        gw.reply(
            MessageType::SystemConfigResponse,
            r#"<read-systemconfig-response sid="1"><busconfig type="ebus"><busDevices>
               <busDevice ba="0x8" sv="0x70" sr="0x1" cfg="0x405A" did="0x21"/></busDevices></busconfig>
               </read-systemconfig-response>"#,
        )
        .await;
        gw
    });
    assert_eq!(session.system_config().await.unwrap().bus_devices.len(), 1);
}

#[tokio::test]
async fn reads_the_ism_config() {
    let (session, _events, mut gw) = start(SessionConfig::default());
    tokio::spawn(async move {
        gw.expect(MessageType::IsmConfigRequest).await;
        gw.reply(
            MessageType::IsmConfigResponse,
            r#"<ism-config-response sid="1"><mac-address-lan>02:00:00:00:00:01</mac-address-lan></ism-config-response>"#,
        )
        .await;
        gw
    });
    let config = session.ism_config().await.unwrap();
    assert_eq!(config.mac_address_lan.as_deref(), Some("02:00:00:00:00:01"));
}

#[tokio::test]
async fn pulls_are_split_into_bundles_of_twenty_sent_one_after_another() {
    let (session, _events, mut gw) = start(SessionConfig::default());
    let gateway = tokio::spawn(async move {
        let first = gw.answer_bundle(1).await;
        let second = gw.answer_bundle(2).await;
        (first, second)
    });
    let entries = session.pull((0..25).map(read).collect()).await.unwrap();
    let (first, second) = gateway.await.unwrap();
    assert_eq!(first.matches("<ird ").count(), 20);
    assert_eq!(second.matches("<ird ").count(), 5);
    assert!(first.contains(r#"ty="pull""#));
    assert_eq!(entries.len(), 25);
    assert!(entries.iter().all(|e| e.state == EntryState::Ok));
}

#[tokio::test]
async fn only_one_request_is_in_flight() {
    let (session, _events, mut gw) = start(SessionConfig::default());
    let session = std::sync::Arc::new(session);
    let (a, b) = (session.clone(), session.clone());
    let first = tokio::spawn(async move { a.pull(vec![read(1)]).await });
    let second = tokio::spawn(async move { b.pull(vec![read(2)]).await });
    gw.expect(MessageType::BundleRequest).await;
    // Nothing else may arrive before the first request is answered.
    let early = tokio::time::timeout(Duration::from_millis(200), gw.0.next()).await;
    assert!(early.is_err(), "second request was pipelined");
    gw.reply(
        MessageType::BundleResponse,
        r#"<tbres bn="1" gw="1" st="OK"/>"#,
    )
    .await;
    // The reply above has a bundle id nobody asked for; answer the real ones generically.
    drop(gw);
    let _ = (first.await, second.await);
}

#[tokio::test]
async fn subscribed_values_arrive_as_push_events() {
    let (session, mut events, mut gw) = start(SessionConfig::default());
    let gateway = tokio::spawn(async move {
        let req = gw.answer_bundle(1).await;
        assert!(req.contains(r#"ty="push""#));
        let bn = attr(&req, "bn");
        gw.reply(
            MessageType::BundleResponse,
            &format!(r#"<tbres bn="{bn}" gw="1" st="OK"><irs se="A;7" ba="0x08" in="7" dl="0x2A" dh="0x0" st="OK"/></tbres>"#),
        )
        .await;
        gw
    });
    let initial = session.subscribe(vec![read(7)]).await.unwrap();
    assert_eq!(initial.len(), 1);
    match tokio::time::timeout(Duration::from_secs(5), events.recv())
        .await
        .unwrap()
        .unwrap()
    {
        Event::Push(entries) => assert_eq!(entries[0].value, Some(0x2A)),
        other => panic!("unexpected {other:?}"),
    }
    gateway.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn sends_keep_alive_after_thirty_seconds_of_silence() {
    let (_session, _events, mut gw) = start(SessionConfig::default());
    let before = tokio::time::Instant::now();
    gw.expect(MessageType::KeepAlive).await;
    let waited = before.elapsed();
    assert!(
        waited >= Duration::from_secs(30) && waited <= Duration::from_secs(61),
        "{waited:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_silent_gateway_closes_the_session() {
    let (session, mut events, gw) = start(SessionConfig::default());
    let event = events.recv().await.unwrap();
    assert!(
        matches!(event, Event::Closed(CloseReason::GatewaySilent)),
        "{event:?}"
    );
    assert!(session.pull(vec![read(1)]).await.is_err());
    drop(gw);
}

#[tokio::test(start_paused = true)]
async fn an_unanswered_request_times_out_and_closes_the_session() {
    let config = SessionConfig {
        response_timeout: Duration::from_secs(60),
        ..SessionConfig::default()
    };
    let (session, mut events, mut gw) = start(config);
    let keep_alive_answering = tokio::spawn(async move {
        gw.expect(MessageType::BundleRequest).await;
        loop {
            // Keep the connection alive but never answer the bundle.
            gw.expect(MessageType::KeepAlive).await;
            gw.0.send(Frame {
                msg_type: MessageType::KeepAlive.into(),
                payload: vec![0, 1],
            })
            .await
            .unwrap();
        }
    });
    assert!(matches!(
        session.pull(vec![read(1)]).await,
        Err(SessionError::Timeout)
    ));
    assert!(matches!(
        events.recv().await.unwrap(),
        Event::Closed(CloseReason::ResponseTimeout)
    ));
    keep_alive_answering.abort();
}

#[tokio::test]
async fn close_removes_push_subscriptions_before_disconnecting() {
    let (session, _events, mut gw) = start(SessionConfig::default());
    let gateway = tokio::spawn(async move {
        let push = gw.answer_bundle(1).await;
        let bn = attr(&push, "bn");
        let remove = gw.expect(MessageType::BundleRequest).await;
        assert!(
            remove.contains(r#"ty="remove""#) && remove.contains(&format!(r#"bn="{bn}""#)),
            "{remove}"
        );
        gw.reply(
            MessageType::BundleResponse,
            &format!(r#"<tbres bn="{bn}" gw="1" st="OK"/>"#),
        )
        .await;
        // After the removal the client closes its side.
        assert!(gw.0.next().await.is_none(), "connection still open");
    });
    session.subscribe(vec![read(7)]).await.unwrap();
    session.close().await.unwrap();
    gateway.await.unwrap();
}

#[tokio::test]
async fn a_stop_request_ends_long_requests_between_bundles() {
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let (mut session, _events, mut gw) = start(SessionConfig::default());
    session.stop_on(stopped);
    let gateway = tokio::spawn(async move {
        let first = gw.expect(MessageType::BundleRequest).await;
        // shutdown is requested while the first bundle is being answered
        stop.send(true).unwrap();
        gw.answer(&first, 1).await;
        // no second bundle follows
        let next = tokio::time::timeout(Duration::from_millis(200), gw.0.next()).await;
        assert!(next.is_err(), "unexpected frame after stop: {next:?}");
        gw
    });
    assert!(matches!(
        session.pull((0..25).map(read).collect()).await,
        Err(SessionError::Stopped)
    ));
    drop(gateway.await.unwrap());
}

#[tokio::test(start_paused = true)]
async fn the_close_reason_is_observable_even_when_events_are_not_read() {
    let (session, _events, gw) = start(SessionConfig::default());
    let mut closed = session.closed();
    assert_eq!(*closed.borrow(), None);
    drop(gw);
    closed.changed().await.unwrap();
    assert!(matches!(
        *closed.borrow(),
        Some(CloseReason::ConnectionLost(_))
    ));
}

#[tokio::test(start_paused = true)]
async fn close_waits_until_the_gateway_has_closed_its_side() {
    let (session, _events, mut gw) = start(SessionConfig::default());
    let gateway = tokio::spawn(async move {
        assert!(gw.0.next().await.is_none(), "client side still open");
        // the gateway needs a moment before it closes its side
        tokio::time::sleep(Duration::from_secs(2)).await;
        drop(gw);
    });
    let started = tokio::time::Instant::now();
    session.close().await.unwrap();
    // a new connection right after close() must not reach a gateway still busy with this one
    assert!(started.elapsed() >= Duration::from_secs(2));
    assert!(matches!(
        *session.closed().borrow(),
        Some(CloseReason::ClosedByClient)
    ));
    gateway.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn close_stops_waiting_for_the_gateway_after_the_close_timeout() {
    let (session, _events, mut gw) = start(SessionConfig::default());
    let gateway = tokio::spawn(async move {
        assert!(gw.0.next().await.is_none(), "client side still open");
        gw // never closes its side
    });
    let started = tokio::time::Instant::now();
    session.close().await.unwrap();
    let took = started.elapsed();
    assert!(
        (Duration::from_secs(10)..Duration::from_secs(11)).contains(&took),
        "{took:?}"
    );
    assert!(matches!(
        *session.closed().borrow(),
        Some(CloseReason::ClosedByClient)
    ));
    drop(gateway.await.unwrap());
}

#[tokio::test(start_paused = true)]
async fn a_dropped_session_closes_the_connection() {
    let (session, mut events, mut gw) = start(SessionConfig::default());
    drop(session);
    // the client closes its side instead of keeping the gateway's only LAN slot with keep-alives
    let next = tokio::time::timeout(Duration::from_secs(600), gw.0.next())
        .await
        .expect("connection still open");
    assert!(next.is_none(), "unexpected frame {next:?}");
    assert_eq!(
        events.recv().await,
        Some(Event::Closed(CloseReason::Dropped))
    );
}

#[tokio::test(start_paused = true)]
async fn a_session_dropped_by_an_aborted_task_closes_the_connection() {
    let (session, _events, mut gw) = start(SessionConfig::default());
    let task = tokio::spawn(async move { session.pull(vec![read(1)]).await });
    gw.expect(MessageType::BundleRequest).await;
    task.abort();
    let _ = task.await;
    let next = tokio::time::timeout(Duration::from_secs(600), gw.0.next())
        .await
        .expect("connection still open");
    assert!(next.is_none(), "unexpected frame {next:?}");
}

#[tokio::test(start_paused = true)]
async fn a_cancelled_request_is_answered_before_the_next_one_is_sent() {
    let (session, _events, mut gw) = start(SessionConfig::default());
    let session = std::sync::Arc::new(session);
    let s = session.clone();
    let first = tokio::spawn(async move { s.pull(vec![read(1)]).await });
    let first_req = gw.expect(MessageType::BundleRequest).await;
    first.abort();
    let _ = first.await;
    let s = session.clone();
    let second = tokio::spawn(async move { s.pull(vec![read(2)]).await });
    // the gateway is still busy with the first request
    let early = tokio::time::timeout(Duration::from_secs(10), gw.0.next()).await;
    assert!(
        early.is_err(),
        "request sent while the gateway was busy: {early:?}"
    );
    gw.answer(&first_req, 1).await;
    let second_req = gw.expect(MessageType::BundleRequest).await;
    assert!(second_req.contains(r#"in="2""#), "{second_req}");
    gw.answer(&second_req, 2).await;
    let values = second.await.unwrap().unwrap();
    assert_eq!(values.len(), 1);
    assert_eq!((values[0].infonumber, values[0].value), (2, Some(2)));
}

#[tokio::test(start_paused = true)]
async fn an_unanswered_cancelled_request_times_out_without_a_new_request() {
    let config = SessionConfig {
        response_timeout: Duration::from_secs(60),
        ..SessionConfig::default()
    };
    let (session, mut events, mut gw) = start(config);
    let session = std::sync::Arc::new(session);
    let s = session.clone();
    let first = tokio::spawn(async move { s.pull(vec![read(1)]).await });
    gw.expect(MessageType::BundleRequest).await;
    let sent = tokio::time::Instant::now();
    first.abort();
    let _ = first.await;
    let gateway = tokio::spawn(async move {
        let mut seen = vec![];
        while let Some(Ok(frame)) = gw.0.next().await {
            seen.push(frame.msg_type);
        }
        seen
    });
    assert!(matches!(
        session.pull(vec![read(2)]).await,
        Err(SessionError::Timeout)
    ));
    // bounded by the first request's deadline, not a new one
    assert!(
        sent.elapsed() <= Duration::from_secs(60),
        "{:?}",
        sent.elapsed()
    );
    assert!(matches!(
        events.recv().await.unwrap(),
        Event::Closed(CloseReason::ResponseTimeout)
    ));
    let seen = gateway.await.unwrap();
    assert!(
        !seen.contains(&u16::from(MessageType::BundleRequest)),
        "a request was sent while the gateway was busy: {seen:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn close_does_not_send_removals_while_a_cancelled_request_is_unanswered() {
    let (session, _events, mut gw) = start(SessionConfig::default());
    let session = std::sync::Arc::new(session);
    let subscribe = {
        let s = session.clone();
        tokio::spawn(async move { s.subscribe(vec![read(7)]).await })
    };
    gw.answer_bundle(1).await;
    subscribe.await.unwrap().unwrap();
    let s = session.clone();
    let pull = tokio::spawn(async move { s.pull(vec![read(1)]).await });
    gw.expect(MessageType::BundleRequest).await;
    pull.abort();
    let _ = pull.await;
    let gateway = tokio::spawn(async move {
        let mut seen = vec![];
        while let Some(Ok(frame)) = gw.0.next().await {
            seen.push(frame.msg_type);
        }
        seen
    });
    let started = tokio::time::Instant::now();
    session.close().await.unwrap();
    assert!(
        started.elapsed() <= Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
    let seen = gateway.await.unwrap();
    assert!(
        !seen.contains(&u16::from(MessageType::BundleRequest)),
        "removal sent while the gateway was busy: {seen:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn unread_pushes_do_not_stall_the_answers_to_requests() {
    let (session, mut events, mut gw) = start(SessionConfig::default());
    let gateway = tokio::spawn(async move {
        let push = gw.answer_bundle(1).await;
        let bn = attr(&push, "bn");
        for _ in 0..300 {
            gw.reply(
                MessageType::BundleResponse,
                &format!(r#"<tbres bn="{bn}" gw="1" st="OK"><irs se="A;7" ba="0x08" in="7" dl="0x2A" dh="0x0" st="OK"/></tbres>"#),
            )
            .await;
        }
        gw.answer_bundle(3).await;
        gw
    });
    session.subscribe(vec![read(7)]).await.unwrap();
    // nobody reads the events meanwhile
    let values = session.pull(vec![read(1)]).await.unwrap();
    assert_eq!(values[0].value, Some(3));
    let _gw = gateway.await.unwrap();
    let mut pushes = 0;
    let mut overflow = false;
    while let Ok(event) = events.try_recv() {
        match event {
            Event::Push(_) => {
                assert!(!overflow, "push after the overflow");
                pushes += 1;
            }
            Event::Overflow => overflow = true,
            other @ Event::Closed(_) => panic!("unexpected {other:?}"),
        }
    }
    assert!(overflow, "dropped pushes were not reported");
    assert!(pushes < 300, "{pushes}");
}

/// Captures what the session logs.
#[derive(Clone, Default)]
struct Logs(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Logs {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Logs {
    fn install(&self) -> tracing::subscriber::DefaultGuard {
        let logs = self.clone();
        tracing::subscriber::set_default(
            tracing_subscriber::fmt()
                .with_ansi(false)
                .with_writer(move || logs.clone())
                .finish(),
        )
    }
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

/// Reads everything the client sends until it closes; returns the message types.
fn drain(mut gw: FakeGateway) -> tokio::task::JoinHandle<Vec<String>> {
    tokio::spawn(async move {
        let mut seen = vec![];
        while let Some(Ok(frame)) = gw.0.next().await {
            seen.push(String::from_utf8_lossy(&frame.payload).into_owned());
        }
        seen
    })
}

#[tokio::test(start_paused = true)]
async fn close_after_a_cancelled_request_timed_out_tries_no_removals() {
    let logs = Logs::default();
    let _logging = logs.install();
    let config = SessionConfig {
        response_timeout: Duration::from_secs(2),
        ..SessionConfig::default()
    };
    let (session, _events, mut gw) = start(config);
    let session = std::sync::Arc::new(session);
    let subscribe = {
        let s = session.clone();
        tokio::spawn(async move { s.subscribe(vec![read(7)]).await })
    };
    gw.answer_bundle(1).await;
    subscribe.await.unwrap().unwrap();
    let s = session.clone();
    let pull = tokio::spawn(async move { s.pull(vec![read(1)]).await });
    gw.expect(MessageType::BundleRequest).await;
    pull.abort();
    let _ = pull.await;
    let gateway = drain(gw);
    // the cancelled pull times out while close waits for it: the session is over
    session.close().await.unwrap();
    gateway.await.unwrap();
    let logs = logs.text();
    assert!(!logs.contains("not confirmed as removed"), "{logs}");
}

#[tokio::test(start_paused = true)]
async fn close_removes_no_subscription_that_was_never_sent() {
    let (session, _events, mut gw) = start(SessionConfig::default());
    let session = std::sync::Arc::new(session);
    let s = session.clone();
    let pull = tokio::spawn(async move { s.pull(vec![read(1)]).await });
    let pulled = gw.expect(MessageType::BundleRequest).await;
    pull.abort();
    let _ = pull.await;
    // waits for the cancelled pull, then is cancelled before it was sent
    let s = session.clone();
    let subscribe = tokio::spawn(async move { s.subscribe(vec![read(7)]).await });
    tokio::time::sleep(Duration::from_secs(1)).await;
    subscribe.abort();
    let _ = subscribe.await;
    gw.answer(&pulled, 1).await;
    let gateway = drain(gw);
    let started = tokio::time::Instant::now();
    session.close().await.unwrap();
    let sent = gateway.await.unwrap();
    assert!(
        !sent.iter().any(|f| f.contains(r#"ty="remove""#)),
        "removal of a bundle never subscribed: {sent:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "{:?}",
        started.elapsed()
    );
}
