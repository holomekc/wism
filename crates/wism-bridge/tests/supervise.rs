//! The supervisor: reconnecting with backoff and refusing commands while no gateway session runs.

#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use wism_bridge::guard::HostGuard;
use wism_bridge::sampling::Sampling;
use wism_bridge::serve::{
    Command, Gateway, GatewayError, Input, Served, SessionEvent, Sink, WriteError,
};
use wism_bridge::supervise::{ConnectError, Connector, supervise};
use wism_gateway::backoff::Backoff;
use wism_gateway::session::{CloseReason, Event};
use wism_proto::bundle::{RequestEntry, ResponseEntry};
use wism_proto::logon::LogonState;

/// A gateway whose session ends by itself after `lasts`, or never.
struct FakeGateway {
    lasts: Option<Duration>,
    writes: Arc<Mutex<usize>>,
    closes: Arc<Mutex<usize>>,
}

impl Gateway for FakeGateway {
    async fn pull(&mut self, _: Vec<RequestEntry>) -> Result<Vec<ResponseEntry>, GatewayError> {
        Ok(vec![])
    }
    async fn subscribe(
        &mut self,
        _: Vec<RequestEntry>,
    ) -> Result<Vec<ResponseEntry>, GatewayError> {
        Ok(vec![])
    }
    async fn write(&mut self, _: Vec<RequestEntry>) -> Result<Vec<ResponseEntry>, GatewayError> {
        *self.writes.lock().unwrap() += 1;
        Ok(vec![])
    }
    async fn next_event(&mut self) -> Option<Event> {
        match self.lasts {
            Some(d) => {
                tokio::time::sleep(d).await;
                self.lasts = None;
                Some(Event::Closed(CloseReason::ConnectionLost("test".into())))
            }
            None => std::future::pending().await,
        }
    }
    async fn close(self) {
        *self.closes.lock().unwrap() += 1;
    }
}

/// Scripted attempts: an error, or a session lasting some time (`None` = until shutdown).
enum Attempt {
    Fail(ConnectError),
    Session(Option<Duration>),
    /// Connecting takes this long, then the session runs until shutdown.
    Slow(Duration),
    /// Connecting takes this long, then fails (e.g. detection stopped by a shutdown).
    SlowFail(Duration, ConnectError),
}

struct FakeConnector {
    script: VecDeque<Attempt>,
    attempts: Arc<Mutex<Vec<Instant>>>,
    writes: Arc<Mutex<usize>>,
    closes: Arc<Mutex<usize>>,
}

impl Connector for FakeConnector {
    type Gateway = FakeGateway;

    async fn connect(
        &mut self,
        _shutdown: watch::Receiver<bool>,
    ) -> Result<(FakeGateway, Served), ConnectError> {
        self.attempts.lock().unwrap().push(Instant::now());
        let lasts = match self.script.pop_front().unwrap_or(Attempt::Session(None)) {
            Attempt::Fail(e) => return Err(e),
            Attempt::Session(lasts) => lasts,
            Attempt::Slow(takes) => {
                tokio::time::sleep(takes).await;
                None
            }
            Attempt::SlowFail(takes, e) => {
                tokio::time::sleep(takes).await;
                return Err(e);
            }
        };
        Ok((
            FakeGateway {
                lasts,
                writes: self.writes.clone(),
                closes: self.closes.clone(),
            },
            Served {
                devices: vec![],
                points: vec![],
                targets: HashMap::new(),
                info: serde_json::json!({}),
                gaps: vec![],
                refused_reads: std::collections::BTreeSet::default(),
            },
        ))
    }
}

#[derive(Clone, Default)]
struct Recorder(Arc<Mutex<Vec<SessionEvent>>>);

impl Sink for Recorder {
    async fn emit(&self, event: SessionEvent) {
        self.0.lock().unwrap().push(event);
    }
}

impl Recorder {
    /// Online and offline events, in order.
    fn availability(&self) -> Vec<SessionEvent> {
        let events = self.0.lock().unwrap();
        events
            .iter()
            .filter(|e| matches!(e, SessionEvent::Online | SessionEvent::Offline))
            .cloned()
            .collect()
    }

    /// Failed connection attempts, in order.
    fn connection(&self) -> Vec<SessionEvent> {
        let events = self.0.lock().unwrap();
        events
            .iter()
            .filter(|e| matches!(e, SessionEvent::ConnectFailed { .. }))
            .cloned()
            .collect()
    }

    fn refusals(&self) -> Vec<wism_bridge::serve::Refused> {
        let events = self.0.lock().unwrap();
        events
            .iter()
            .filter_map(|e| match e {
                SessionEvent::Refused(r) => Some(r.clone()),
                _ => None,
            })
            .collect()
    }
}

struct Harness {
    commands: mpsc::Sender<Input>,
    shutdown: watch::Sender<bool>,
    sink: Recorder,
    attempts: Arc<Mutex<Vec<Instant>>>,
    writes: Arc<Mutex<usize>>,
    closes: Arc<Mutex<usize>>,
    task: tokio::task::JoinHandle<()>,
    started: Instant,
}

fn start(script: Vec<Attempt>) -> Harness {
    start_with(
        Box::leak(Box::new(HostGuard::new(Backoff::default()))),
        script,
    )
}

/// Supervises the gateway `gateway.local:9092` of `guard`.
fn start_with(guard: &'static HostGuard, script: Vec<Attempt>) -> Harness {
    let (commands, commands_rx) = mpsc::channel(8);
    let (shutdown, shutdown_rx) = watch::channel(false);
    let attempts = Arc::new(Mutex::new(vec![]));
    let writes = Arc::new(Mutex::new(0));
    let closes = Arc::new(Mutex::new(0));
    let connector = FakeConnector {
        script: script.into(),
        attempts: attempts.clone(),
        writes: writes.clone(),
        closes: closes.clone(),
    };
    let sink = Recorder::default();
    let recorder = sink.clone();
    let task = tokio::spawn(async move {
        let (mut commands_rx, mut shutdown_rx) = (commands_rx, shutdown_rx);
        let lease = guard.lease("gateway.local", 9092).await;
        supervise(
            connector,
            &recorder,
            &mut commands_rx,
            &mut shutdown_rx,
            Sampling::default(),
            lease,
        )
        .await;
    });
    Harness {
        commands,
        shutdown,
        sink,
        attempts,
        writes,
        closes,
        task,
        started: Instant::now(),
    }
}

impl Harness {
    /// Seconds after start of each connection attempt.
    fn attempt_times(&self) -> Vec<u64> {
        let attempts = self.attempts.lock().unwrap();
        attempts
            .iter()
            .map(|t| (*t - self.started).as_secs())
            .collect()
    }

    async fn stop(self) {
        self.shutdown.send(true).unwrap();
        tokio::time::timeout(Duration::from_secs(1), self.task)
            .await
            .expect("supervisor stops promptly")
            .unwrap();
    }
}

fn command() -> Input {
    Input::Command(Command::new("bm_2_0", "1234", "21"))
}

#[tokio::test(start_paused = true)]
async fn retries_with_growing_delays_and_waits_longer_when_busy() {
    let h = start(vec![
        Attempt::Fail(ConnectError::Unreachable("refused".into())),
        Attempt::Fail(ConnectError::Unreachable("refused".into())),
        Attempt::Fail(ConnectError::LogonRefused(LogonState::Busy)),
    ]);
    tokio::time::sleep(Duration::from_secs(1000)).await;
    assert_eq!(h.attempt_times(), [0, 30, 90, 390]);
    h.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_healthy_session_resets_the_delay() {
    let h = start(vec![
        Attempt::Fail(ConnectError::Unreachable("refused".into())),
        Attempt::Fail(ConnectError::Unreachable("refused".into())),
        Attempt::Session(Some(Duration::from_secs(400))),
    ]);
    tokio::time::sleep(Duration::from_secs(1000)).await;
    // 0 fail, 30 fail, 90 session until 490, then the initial delay again
    assert_eq!(h.attempt_times(), [0, 30, 90, 520]);
    h.stop().await;
}

#[tokio::test(start_paused = true)]
async fn detection_failures_count_as_failed_attempts() {
    let h = start(vec![Attempt::Fail(ConnectError::Failed(
        "detection".into(),
    ))]);
    tokio::time::sleep(Duration::from_secs(100)).await;
    assert_eq!(h.attempt_times(), [0, 30]);
    h.stop().await;
}

#[tokio::test(start_paused = true)]
async fn refuses_commands_while_offline_and_never_replays_them() {
    let h = start(vec![Attempt::Fail(ConnectError::Unreachable(
        "refused".into(),
    ))]);
    tokio::time::sleep(Duration::from_secs(5)).await;
    h.commands.send(command()).await.unwrap();
    let (asked, reply) = Command::with_reply("bm_2_0", "1234", "22");
    h.commands.send(Input::Command(asked)).await.unwrap();
    h.commands.send(Input::Resync).await.unwrap();
    tokio::time::sleep(Duration::from_secs(100)).await;

    assert_eq!(h.attempt_times(), [0, 30]);
    assert_eq!(*h.writes.lock().unwrap(), 0);
    let refusals = h.sink.refusals();
    assert_eq!(refusals.len(), 2);
    assert_eq!(
        (refusals[0].key.as_str(), refusals[0].payload.as_str()),
        ("1234", "21")
    );
    assert_eq!(refusals[0].error, WriteError::Offline);
    assert_eq!(refusals[0].error.to_string(), "gateway offline");
    assert_eq!(reply.await.unwrap(), Err(WriteError::Offline));
    // the resync while offline announced nothing; the session at 30 s announced once
    assert_eq!(h.sink.availability(), [SessionEvent::Online]);
    let announced = h
        .sink
        .0
        .lock()
        .unwrap()
        .iter()
        .filter(|e| matches!(e, SessionEvent::Announce(_)))
        .count();
    assert_eq!(announced, 1);
    h.stop().await;
}

#[tokio::test(start_paused = true)]
async fn stops_during_a_wait() {
    let h = start(vec![Attempt::Fail(ConnectError::LogonRefused(
        LogonState::InvalidCredentials,
    ))]);
    tokio::time::sleep(Duration::from_secs(10)).await;
    assert_eq!(h.attempt_times(), [0]);
    h.stop().await;
}

#[tokio::test(start_paused = true)]
async fn stops_during_a_session_and_reports_offline() {
    let h = start(vec![]);
    tokio::time::sleep(Duration::from_secs(10)).await;
    assert_eq!(h.sink.availability(), [SessionEvent::Online]);
    let sink = h.sink.clone();
    h.stop().await;
    assert_eq!(
        sink.availability(),
        [SessionEvent::Online, SessionEvent::Offline]
    );
}

#[tokio::test(start_paused = true)]
async fn a_shutdown_while_connecting_lets_the_connection_finish_and_closes_it() {
    let h = start(vec![Attempt::Slow(Duration::from_secs(30))]);
    tokio::time::sleep(Duration::from_secs(10)).await;
    h.shutdown.send(true).unwrap();
    // not dropped mid-request: the connector finishes, then the session is closed cleanly
    tokio::time::sleep(Duration::from_secs(25)).await;
    assert!(h.task.is_finished());
    assert_eq!(*h.closes.lock().unwrap(), 1);
    assert!(h.sink.availability().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_connect_stopped_by_shutdown_leaves_no_reconnect_delay() {
    let guard: &'static HostGuard = Box::leak(Box::new(HostGuard::new(Backoff::default())));
    let h = start_with(
        guard,
        vec![Attempt::SlowFail(
            Duration::from_secs(30),
            ConnectError::Failed("shutting down".into()),
        )],
    );
    tokio::time::sleep(Duration::from_secs(10)).await;
    h.shutdown.send(true).unwrap();
    tokio::time::sleep(Duration::from_secs(25)).await;
    assert!(h.task.is_finished());
    // a clean stop (e.g. a config entry reload during detection) is not a failed attempt
    let lease = guard
        .try_lease("gateway.local", 9092)
        .expect("lease released");
    assert_eq!(lease.wait_time(), Duration::ZERO);
}

#[tokio::test(start_paused = true)]
async fn a_restart_keeps_the_reconnect_delay_of_the_previous_run() {
    let guard: &'static HostGuard = Box::leak(Box::new(HostGuard::new(Backoff::default())));
    let first = start_with(
        guard,
        vec![Attempt::Fail(ConnectError::Unreachable("refused".into()))],
    );
    tokio::time::sleep(Duration::from_secs(10)).await;
    first.stop().await;

    // e.g. a config entry reload: the next run waits for the rest of the delay
    let second = start_with(guard, vec![]);
    tokio::time::sleep(Duration::from_secs(5)).await;
    second.commands.send(command()).await.unwrap();
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert_eq!(second.attempt_times(), [20]);
    let refusals = second.sink.refusals();
    assert_eq!(refusals.len(), 1);
    assert_eq!(refusals[0].error, WriteError::Offline);
    second.stop().await;
}

#[tokio::test(start_paused = true)]
async fn only_one_supervisor_connects_to_a_gateway_at_a_time() {
    let guard: &'static HostGuard = Box::leak(Box::new(HostGuard::new(Backoff::default())));
    let first = start_with(guard, vec![]);
    tokio::time::sleep(Duration::from_secs(10)).await;
    let second = start_with(guard, vec![]);
    tokio::time::sleep(Duration::from_secs(100)).await;
    assert_eq!(first.attempt_times(), [0]);
    assert!(
        second.attempt_times().is_empty(),
        "waits until the first has closed its session"
    );
    first.stop().await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    // plus the pause after a release
    assert_eq!(second.attempt_times(), [102]);
    second.stop().await;
}

#[tokio::test(start_paused = true)]
async fn reports_each_failed_connect_with_the_delay_until_the_next_attempt() {
    let tls = ConnectError::Tls("handshake failure".into());
    let busy = ConnectError::LogonRefused(LogonState::Busy);
    let h = start(vec![
        Attempt::Fail(tls.clone()),
        Attempt::Fail(busy.clone()),
    ]);
    tokio::time::sleep(Duration::from_secs(100)).await;
    assert_eq!(
        h.sink.connection(),
        [
            SessionEvent::ConnectFailed {
                error: tls,
                retry_in: Duration::from_secs(30),
            },
            SessionEvent::ConnectFailed {
                error: busy,
                retry_in: Duration::from_secs(300),
            },
        ]
    );
    h.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_connect_stopped_by_shutdown_reports_no_failure() {
    let h = start(vec![Attempt::SlowFail(
        Duration::from_secs(30),
        ConnectError::Failed("shutting down".into()),
    )]);
    tokio::time::sleep(Duration::from_secs(10)).await;
    let sink = h.sink.clone();
    h.shutdown.send(true).unwrap();
    tokio::time::sleep(Duration::from_secs(25)).await;
    assert!(sink.connection().is_empty());
}
