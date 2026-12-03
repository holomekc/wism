//! The supervisor: reconnecting with backoff and refusing commands while no gateway session runs.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use wism_bridge::serve::{Gateway, GatewayError, Publisher, Served};
use wism_bridge::supervise::{ConnectError, Connector, supervise};
use wism_gateway::backoff::Backoff;
use wism_gateway::session::{CloseReason, Event};
use wism_mqtt::client::Incoming;
use wism_mqtt::topics::Topics;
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
                push: vec![],
                poll: vec![],
                targets: HashMap::new(),
                info: serde_json::json!({}),
            },
        ))
    }
}

#[derive(Clone, Default)]
struct FakeMqtt(Arc<Mutex<Vec<(String, String)>>>);

impl Publisher for FakeMqtt {
    async fn publish(&self, topic: String, payload: String, _retain: bool) {
        self.0.lock().unwrap().push((topic, payload));
    }
    async fn clear(&self, topic: String) {
        self.0.lock().unwrap().push((topic, String::new()));
    }
}

impl FakeMqtt {
    fn on(&self, topic: &str) -> Vec<String> {
        let published = self.0.lock().unwrap();
        published
            .iter()
            .filter(|(t, _)| t == topic)
            .map(|(_, p)| p.clone())
            .collect()
    }
}

struct Harness {
    commands: mpsc::Sender<Incoming>,
    shutdown: watch::Sender<bool>,
    mqtt: FakeMqtt,
    attempts: Arc<Mutex<Vec<Instant>>>,
    writes: Arc<Mutex<usize>>,
    closes: Arc<Mutex<usize>>,
    task: tokio::task::JoinHandle<()>,
    started: Instant,
}

fn start(script: Vec<Attempt>) -> Harness {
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
    let mqtt = FakeMqtt::default();
    let publisher = mqtt.clone();
    let task = tokio::spawn(async move {
        let (mut commands_rx, mut shutdown_rx) = (commands_rx, shutdown_rx);
        supervise(
            connector,
            &publisher,
            &Topics::new("wism", "homeassistant", "ism7"),
            &mut commands_rx,
            &mut shutdown_rx,
            Duration::from_secs(600),
            Backoff::default(),
        )
        .await;
    });
    Harness {
        commands,
        shutdown,
        mqtt,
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

fn command() -> Incoming {
    Incoming::Command {
        device: "bm_2_0".into(),
        key: "1234".into(),
        payload: "21".into(),
    }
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
    h.commands.send(Incoming::Connected).await.unwrap();
    tokio::time::sleep(Duration::from_secs(100)).await;

    assert_eq!(h.attempt_times(), [0, 30]);
    assert_eq!(*h.writes.lock().unwrap(), 0);
    let errors = h.mqtt.on("wism/bridge/error");
    assert_eq!(errors.len(), 1);
    let error: serde_json::Value = serde_json::from_str(&errors[0]).unwrap();
    assert_eq!(error["key"], "1234");
    assert_eq!(error["error"], "gateway offline");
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
    assert_eq!(h.mqtt.on("wism/bridge/state"), ["online"]);
    let mqtt = h.mqtt.clone();
    h.stop().await;
    assert_eq!(mqtt.on("wism/bridge/state"), ["online", "offline"]);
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
    assert!(h.mqtt.on("wism/bridge/state").is_empty());
}
