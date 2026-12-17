//! The session engine as any sink sees it: neutral events, and writes answered with the value
//! read back or the reason they were refused.

#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rust_decimal::Decimal;
use tokio::sync::{mpsc, oneshot, watch};
use wism_bridge::command::{Rule, Target};
use wism_bridge::sampling::{Overrides, Sampling, SamplingClass};
use wism_bridge::serve::{
    Command, End, Gateway, GatewayError, Input, Reply, Served, SessionEvent, Sink, WriteError,
    serve,
};
use wism_bridge::values::{Change, Point, State, StateKind};
use wism_gateway::session::Event;
use wism_model::convert::{Converter, Numeric16Kind};
use wism_proto::bundle::{EntryKind, EntryState, RequestEntry, ResponseEntry};

/// How the fake gateway answers writes.
#[derive(Clone, Copy)]
enum Writes {
    Accept,
    Reject,
    /// The connection breaks during the write.
    Break,
}

struct FakeGateway {
    values: HashMap<u16, u16>,
    writes: Writes,
    events: mpsc::Receiver<Event>,
    /// Requests, gateway close and the sink's events in the order they happened.
    log: Arc<Mutex<Vec<String>>>,
    /// Pulls see a shutdown being requested and stop, as a stopped session does.
    stop_during_pulls: Arc<AtomicBool>,
    shutdown: Arc<watch::Sender<bool>>,
    requests: Requests,
}

/// `(request kind, [(info number, sampling)])` of every request.
type Requests = Arc<Mutex<Vec<(&'static str, Vec<(u16, Option<u16>)>)>>>;

fn sampled(entries: &[RequestEntry]) -> Vec<(u16, Option<u16>)> {
    entries
        .iter()
        .filter_map(|e| match e {
            RequestEntry::Read {
                infonumbers,
                sampling_secs,
                ..
            } => Some((infonumbers[0], *sampling_secs)),
            RequestEntry::Write { .. } => None,
        })
        .collect()
}

fn resp(n: u16, value: Option<u16>, kind: EntryKind, state: EntryState) -> ResponseEntry {
    ResponseEntry {
        kind,
        seq: "A;0".into(),
        bus_address: 0x35,
        infonumber: n,
        value,
        state,
        service: None,
    }
}

impl FakeGateway {
    fn read(&self, entries: &[RequestEntry]) -> Vec<ResponseEntry> {
        entries
            .iter()
            .flat_map(|e| match e {
                RequestEntry::Read { infonumbers, .. } => infonumbers
                    .iter()
                    .map(|n| {
                        let value = self.values.get(n).copied();
                        resp(*n, value, EntryKind::Read, EntryState::Ok)
                    })
                    .collect(),
                RequestEntry::Write { .. } => vec![],
            })
            .collect()
    }
}

impl Gateway for FakeGateway {
    async fn pull(&mut self, e: Vec<RequestEntry>) -> Result<Vec<ResponseEntry>, GatewayError> {
        self.log.lock().unwrap().push("pull".into());
        self.requests.lock().unwrap().push(("pull", sampled(&e)));
        if self.stop_during_pulls.load(Ordering::SeqCst) {
            let _ = self.shutdown.send(true);
            return Err(GatewayError("stopped for shutdown".into()));
        }
        Ok(self.read(&e))
    }
    async fn subscribe(
        &mut self,
        e: Vec<RequestEntry>,
    ) -> Result<Vec<ResponseEntry>, GatewayError> {
        self.log.lock().unwrap().push("subscribe".into());
        self.requests
            .lock()
            .unwrap()
            .push(("subscribe", sampled(&e)));
        Ok(self.read(&e))
    }
    async fn write(&mut self, e: Vec<RequestEntry>) -> Result<Vec<ResponseEntry>, GatewayError> {
        self.log.lock().unwrap().push("write".into());
        let state = match self.writes {
            Writes::Break => return Err(GatewayError("connection lost".into())),
            Writes::Reject => EntryState::Error,
            Writes::Accept => EntryState::Ok,
        };
        let mut acks = vec![];
        for entry in &e {
            if let RequestEntry::Write {
                infonumber, value, ..
            } = entry
            {
                if state == EntryState::Ok {
                    self.values.insert(*infonumber, *value);
                }
                acks.push(resp(*infonumber, None, EntryKind::WriteAck, state.clone()));
            }
        }
        Ok(acks)
    }
    async fn next_event(&mut self) -> Option<Event> {
        self.events.recv().await
    }
    async fn close(self) {
        self.log.lock().unwrap().push("close".into());
    }
}

#[derive(Clone)]
struct Recorder {
    events: Arc<Mutex<Vec<SessionEvent>>>,
    log: Arc<Mutex<Vec<String>>>,
}

impl Sink for Recorder {
    async fn emit(&self, event: SessionEvent) {
        let name = match &event {
            SessionEvent::Announce(_) => "announce",
            SessionEvent::Online => "online",
            SessionEvent::Ready => "ready",
            SessionEvent::Changed(_) => "changed",
            SessionEvent::Refused(_) => "refused",
            SessionEvent::Offline => "offline",
            SessionEvent::ConnectFailed { .. } => "connect failed",
        };
        self.log.lock().unwrap().push(name.into());
        self.events.lock().unwrap().push(event);
    }
}

impl Recorder {
    fn events(&self) -> Vec<SessionEvent> {
        self.events.lock().unwrap().clone()
    }
    fn refusals(&self) -> Vec<WriteError> {
        self.events()
            .into_iter()
            .filter_map(|e| match e {
                SessionEvent::Refused(r) => Some(r.error),
                _ => None,
            })
            .collect()
    }
}

/// `bm_2_0`: `1` fast, `2` a writable setpoint (slow), `3` an expert value (measured).
fn served() -> Served {
    let point = |key: &str, telegram, sampling| Point {
        device: "bm_2_0".into(),
        key: key.into(),
        source: (0x35, None),
        telegrams: vec![telegram],
        converter: Converter::Numeric16(Numeric16Kind::Ss10),
        kind: StateKind::Number,
        sampling,
    };
    Served {
        devices: vec![],
        points: vec![
            point("1", 10, SamplingClass::Fast),
            point("2", 20, SamplingClass::Slow),
            point("3", 30, SamplingClass::Measured),
        ],
        targets: HashMap::from([(
            ("bm_2_0".to_owned(), "2".to_owned()),
            Target {
                bus_address: 0x35,
                service: None,
                telegrams: vec![20],
                converter: Converter::Numeric16(Numeric16Kind::Ss10),
                rule: Rule::Range {
                    min: Some(5.into()),
                    max: Some(30.into()),
                    step: None,
                },
            },
        )]),
        info: serde_json::json!({}),
        gaps: vec![],
        refused_reads: std::collections::BTreeSet::default(),
    }
}

struct Harness {
    events: mpsc::Sender<Event>,
    inputs: mpsc::Sender<Input>,
    shutdown: Arc<watch::Sender<bool>>,
    stop_during_pulls: Arc<AtomicBool>,
    sink: Recorder,
    log: Arc<Mutex<Vec<String>>>,
    requests: Requests,
    task: tokio::task::JoinHandle<End>,
}

fn start(writes: Writes) -> Harness {
    start_with(writes, Sampling::default())
}

fn start_with(writes: Writes, sampling: Sampling) -> Harness {
    let (events_tx, events) = mpsc::channel(8);
    let (inputs, mut inputs_rx) = mpsc::channel(8);
    let (shutdown, mut shutdown_rx) = watch::channel(false);
    let shutdown = Arc::new(shutdown);
    let stop_during_pulls = Arc::new(AtomicBool::new(false));
    let log = Arc::new(Mutex::new(vec![]));
    let requests = Arc::new(Mutex::new(vec![]));
    let gateway = FakeGateway {
        requests: requests.clone(),
        values: HashMap::from([(10, 215), (20, 200), (30, 7)]),
        writes,
        events,
        log: log.clone(),
        stop_during_pulls: stop_during_pulls.clone(),
        shutdown: shutdown.clone(),
    };
    let sink = Recorder {
        events: Arc::default(),
        log: log.clone(),
    };
    let recorder = sink.clone();
    let task = tokio::spawn(async move {
        serve(
            gateway,
            served(),
            &recorder,
            &mut inputs_rx,
            &mut shutdown_rx,
            &sampling,
        )
        .await
    });
    Harness {
        events: events_tx,
        inputs,
        shutdown,
        stop_during_pulls,
        sink,
        log,
        requests,
        task,
    }
}

async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    tokio::time::sleep(Duration::from_millis(20)).await;
}

impl Harness {
    async fn write(&self, key: &str, payload: &str) -> oneshot::Receiver<Reply> {
        let (command, reply) = Command::with_reply("bm_2_0", key, payload);
        self.inputs.send(Input::Command(command)).await.unwrap();
        reply
    }
}

fn number(s: &str) -> State {
    State::Number(s.parse::<Decimal>().unwrap())
}

fn change(key: &str, value: &str) -> Change {
    Change {
        device: "bm_2_0".into(),
        key: key.into(),
        state: Some(number(value)),
    }
}

#[tokio::test]
async fn announces_goes_online_then_reports_the_first_values_then_ready() {
    let h = start(Writes::Accept);
    settle().await;
    let events = h.sink.events();
    assert!(matches!(&events[0], SessionEvent::Announce(s) if s.points.len() == 3));
    assert_eq!(
        events[1..],
        [
            SessionEvent::Online,
            SessionEvent::Changed(vec![
                change("1", "21.5"),
                change("2", "20"),
                change("3", "0.7")
            ]),
            SessionEvent::Ready,
        ]
    );
}

/// Everything is subscribed, which also reads the first values: by default live values are
/// sampled every minute, settings, counters and static values every five minutes.
#[tokio::test]
async fn subscribes_everything_with_a_sampling_per_class() {
    let h = start(Writes::Accept);
    settle().await;
    assert_eq!(
        *h.requests.lock().unwrap(),
        [(
            "subscribe",
            vec![(10, Some(60)), (30, Some(60)), (20, Some(300))]
        )]
    );
    let h = start_with(
        Writes::Accept,
        Sampling {
            fast_secs: 10,
            measured_secs: 30,
            slow_secs: 900,
            overrides: Overrides::default(),
        },
    );
    settle().await;
    assert_eq!(
        h.requests.lock().unwrap()[0].1,
        [(10, Some(10)), (30, Some(30)), (20, Some(900))]
    );
}

/// An override moves a value to another class; one for a value that is not served is
/// ignored.
#[tokio::test]
async fn overrides_move_values_between_classes() {
    let h = start_with(
        Writes::Accept,
        Sampling {
            fast_secs: 10,
            measured_secs: 30,
            slow_secs: 900,
            overrides: "bm_2_0/3=fast,bm_2_0/1=slow,bm_2_0/99=fast,mm_1/3=slow"
                .parse()
                .unwrap(),
        },
    );
    settle().await;
    assert_eq!(
        h.requests.lock().unwrap()[0].1,
        [(30, Some(10)), (10, Some(900)), (20, Some(900))]
    );
    assert!(!h.task.is_finished());
    let events = h.sink.events();
    let SessionEvent::Announce(served) = &events[0] else {
        panic!("{events:?}");
    };
    assert_eq!(served.counts(), [1, 0, 2]);
}

#[tokio::test(start_paused = true)]
async fn nothing_is_polled() {
    let h = start(Writes::Accept);
    settle().await;
    tokio::time::sleep(Duration::from_secs(24 * 3600)).await;
    assert_eq!(h.requests.lock().unwrap().len(), 1);
    assert!(!h.task.is_finished());
}

/// A setting changes seldom and is sampled slowly, so it is read again right after writing.
#[tokio::test]
async fn a_written_value_is_read_again_at_once() {
    let h = start(Writes::Accept);
    settle().await;
    h.write("2", "22.5").await.await.unwrap().unwrap();
    assert_eq!(
        h.requests.lock().unwrap().last(),
        Some(&("pull", vec![(20, None)]))
    );
}

#[tokio::test]
async fn a_write_is_answered_with_the_value_read_back() {
    let h = start(Writes::Accept);
    settle().await;
    let reply = h.write("2", "22.5").await;
    assert_eq!(reply.await.unwrap(), Ok(Some(number("22.5"))));
    assert_eq!(
        h.sink.events().last(),
        Some(&SessionEvent::Changed(vec![change("2", "22.5")]))
    );
    // writing the current value changes nothing, but still answers with it
    let reply = h.write("2", "22.5").await;
    assert_eq!(reply.await.unwrap(), Ok(Some(number("22.5"))));
}

#[tokio::test]
async fn invalid_and_unknown_writes_are_refused_before_anything_is_sent() {
    let h = start(Writes::Accept);
    settle().await;
    let out_of_range = h.write("2", "99").await;
    let read_only = h.write("1", "20").await;
    assert_eq!(
        out_of_range.await.unwrap(),
        Err(WriteError::Invalid("99 is out of range".into()))
    );
    assert_eq!(read_only.await.unwrap(), Err(WriteError::NotWritable));
    assert_eq!(
        h.sink.refusals(),
        [
            WriteError::Invalid("99 is out of range".into()),
            WriteError::NotWritable
        ]
    );
    assert!(!h.log.lock().unwrap().iter().any(|e| e == "write"));
}

#[tokio::test]
async fn writes_asked_while_starting_are_refused_not_written_late() {
    let h = start(Writes::Accept);
    let reply = h.write("2", "22.5").await;
    settle().await;
    assert_eq!(reply.await.unwrap(), Err(WriteError::Starting));
    assert!(!h.log.lock().unwrap().iter().any(|e| e == "write"));
}

#[tokio::test]
async fn a_rejected_write_is_reported_after_the_read_back() {
    let h = start(Writes::Reject);
    settle().await;
    let reply = h.write("2", "22.5").await;
    let error = WriteError::Rejected("20: rejected (Error)".into());
    assert_eq!(reply.await.unwrap(), Err(error.clone()));
    assert_eq!(h.sink.refusals(), [error]);
    let log = h.log.lock().unwrap();
    assert_eq!(log[log.len() - 3..], ["write", "refused", "pull"]);
}

#[tokio::test]
async fn a_session_lost_during_a_write_answers_and_ends_without_a_refusal() {
    let h = start(Writes::Break);
    settle().await;
    let reply = h.write("2", "22.5").await;
    assert_eq!(
        reply.await.unwrap(),
        Err(WriteError::Failed("connection lost".into()))
    );
    assert_eq!(h.task.await.unwrap(), End::Failed("connection lost".into()));
    assert!(h.sink.refusals().is_empty());
    let log = h.log.lock().unwrap();
    assert_eq!(log[log.len() - 2..], ["close", "offline"]);
}

#[tokio::test]
async fn a_resync_announces_everything_again() {
    let h = start(Writes::Accept);
    settle().await;
    let before = h.sink.events().len();
    h.inputs.send(Input::Resync).await.unwrap();
    settle().await;
    let events = h.sink.events();
    assert!(matches!(events[before], SessionEvent::Announce(_)));
    assert_eq!(
        events[before + 1..],
        [
            SessionEvent::Online,
            SessionEvent::Changed(vec![
                change("1", "21.5"),
                change("2", "20"),
                change("3", "0.7")
            ]),
        ]
    );
}

#[tokio::test]
async fn pushes_are_reported_as_changes() {
    let h = start(Writes::Accept);
    settle().await;
    h.events
        .send(Event::Push(vec![resp(
            10,
            Some(220),
            EntryKind::Read,
            EntryState::Ok,
        )]))
        .await
        .unwrap();
    settle().await;
    assert_eq!(
        h.sink.events().last(),
        Some(&SessionEvent::Changed(vec![change("1", "22")]))
    );
}

#[tokio::test]
async fn shutdown_closes_the_gateway_before_going_offline() {
    let h = start(Writes::Accept);
    settle().await;
    h.shutdown.send(true).unwrap();
    assert_eq!(h.task.await.unwrap(), End::Shutdown);
    let log = h.log.lock().unwrap();
    assert_eq!(log[log.len() - 2..], ["close", "offline"]);
}

#[tokio::test]
async fn an_abandoned_reply_does_not_disturb_the_session() {
    let h = start(Writes::Accept);
    settle().await;
    drop(h.write("2", "22.5").await);
    settle().await;
    assert!(!h.task.is_finished());
    assert_eq!(
        h.sink.events().last(),
        Some(&SessionEvent::Changed(vec![change("2", "22.5")]))
    );
}

#[tokio::test]
async fn dropped_pushes_are_read_again() {
    let h = start(Writes::Accept);
    settle().await;
    // a push changed `1`; the next one, back to the gateway's value, was dropped
    h.events
        .send(Event::Push(vec![resp(
            10,
            Some(220),
            EntryKind::Read,
            EntryState::Ok,
        )]))
        .await
        .unwrap();
    h.events.send(Event::Overflow).await.unwrap();
    settle().await;
    assert_eq!(
        h.sink.events().last(),
        Some(&SessionEvent::Changed(vec![change("1", "21.5")]))
    );
    let log = h.log.lock().unwrap();
    assert_eq!(log[log.len() - 2..], ["pull", "changed"]);
    // every subscribed value, settings too
    assert_eq!(
        h.requests.lock().unwrap().last(),
        Some(&("pull", vec![(10, None), (20, None), (30, None)]))
    );
    assert!(!h.task.is_finished());
}

#[tokio::test]
async fn a_shutdown_during_the_reread_after_an_overflow_is_not_a_failure() {
    let h = start(Writes::Accept);
    settle().await;
    h.stop_during_pulls.store(true, Ordering::SeqCst);
    h.events.send(Event::Overflow).await.unwrap();
    assert_eq!(h.task.await.unwrap(), End::Shutdown);
}
