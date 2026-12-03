//! The serving loop: discovery, availability, values, pushes, polls and writes, with a fake
//! gateway and a fake MQTT publisher.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::{mpsc, watch};
use wism_bridge::command::{Rule, Target};
use wism_bridge::serve::{End, Gateway, GatewayError, Publisher, Served, ServedDevice, serve};
use wism_bridge::values::{Point, StateKind};
use wism_gateway::plan::ReadItem;
use wism_gateway::session::{CloseReason, Event};
use wism_model::convert::{Converter, Numeric16Kind};
use wism_mqtt::client::Incoming;
use wism_mqtt::discovery::{Device, Entity, EntityKind};
use wism_mqtt::topics::Topics;
use wism_proto::bundle::{EntryKind, EntryState, RequestEntry, ResponseEntry};

#[derive(Default)]
struct Log {
    requests: Vec<(&'static str, Vec<RequestEntry>)>,
    closed: bool,
    /// Gateway close and MQTT offline, in the order they happened.
    order: Vec<&'static str>,
}

/// Gateway that answers reads from a value table and applies writes to it.
struct FakeGateway {
    values: HashMap<(u8, u16), u16>,
    /// How writes are answered: `Ok` applies and acknowledges them, another state rejects
    /// them, `None` leaves them unanswered.
    write_state: Option<EntryState>,
    events: mpsc::Receiver<Event>,
    log: Arc<Mutex<Log>>,
}

impl FakeGateway {
    fn answer(&self, entries: &[RequestEntry]) -> Vec<ResponseEntry> {
        entries
            .iter()
            .flat_map(|e| match e {
                RequestEntry::Read {
                    bus_address,
                    infonumbers,
                    ..
                } => infonumbers
                    .iter()
                    .map(|&n| {
                        let ba = if *bus_address == 0x30 {
                            0x35
                        } else {
                            *bus_address
                        };
                        resp(ba, n, self.values.get(&(ba, n)).copied())
                    })
                    .collect::<Vec<_>>(),
                RequestEntry::Write { .. } => vec![],
            })
            .collect()
    }
}

fn resp(ba: u8, n: u16, value: Option<u16>) -> ResponseEntry {
    ResponseEntry {
        kind: EntryKind::Read,
        seq: "A;0".into(),
        bus_address: ba,
        infonumber: n,
        value,
        state: EntryState::Ok,
        service: None,
    }
}

impl Gateway for FakeGateway {
    async fn pull(
        &mut self,
        entries: Vec<RequestEntry>,
    ) -> Result<Vec<ResponseEntry>, GatewayError> {
        self.log
            .lock()
            .unwrap()
            .requests
            .push(("pull", entries.clone()));
        Ok(self.answer(&entries))
    }
    async fn subscribe(
        &mut self,
        entries: Vec<RequestEntry>,
    ) -> Result<Vec<ResponseEntry>, GatewayError> {
        self.log
            .lock()
            .unwrap()
            .requests
            .push(("subscribe", entries.clone()));
        Ok(self.answer(&entries))
    }
    async fn write(
        &mut self,
        entries: Vec<RequestEntry>,
    ) -> Result<Vec<ResponseEntry>, GatewayError> {
        self.log
            .lock()
            .unwrap()
            .requests
            .push(("write", entries.clone()));
        let Some(state) = &self.write_state else {
            return Ok(vec![]);
        };
        let acks: Vec<ResponseEntry> = entries
            .iter()
            .filter_map(|e| match e {
                RequestEntry::Write {
                    bus_address,
                    infonumber,
                    ..
                } => Some(ResponseEntry {
                    kind: EntryKind::WriteAck,
                    state: state.clone(),
                    ..resp(*bus_address, *infonumber, None)
                }),
                RequestEntry::Read { .. } => None,
            })
            .collect();
        if *state != EntryState::Ok {
            return Ok(acks);
        }
        for e in &entries {
            if let RequestEntry::Write {
                infonumber, value, ..
            } = e
            {
                // writes go to 0x30, the device answers reads on 0x35
                self.values.insert((0x35, *infonumber), *value);
            }
        }
        Ok(acks)
    }
    async fn next_event(&mut self) -> Option<Event> {
        self.events.recv().await
    }
    async fn close(self) {
        let mut log = self.log.lock().unwrap();
        log.closed = true;
        log.order.push("close");
    }
}

/// Topic, payload (None = cleared), retain.
type Published = Arc<Mutex<Vec<(String, Option<String>, bool)>>>;

#[derive(Clone, Default)]
struct FakeMqtt(Published, Option<Arc<Mutex<Log>>>);

impl Publisher for FakeMqtt {
    async fn publish(&self, topic: String, payload: String, retain: bool) {
        if let Some(log) = &self.1
            && topic.ends_with("bridge/state")
            && payload == "offline"
        {
            log.lock().unwrap().order.push("offline");
        }
        self.0.lock().unwrap().push((topic, Some(payload), retain));
    }
    async fn clear(&self, topic: String) {
        self.0.lock().unwrap().push((topic, None, true));
    }
}

impl FakeMqtt {
    fn last(&self, topic: &str) -> Option<Option<String>> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(t, ..)| t == topic)
            .map(|(_, p, _)| p.clone())
    }
    fn all(&self, topic: &str) -> Vec<Option<String>> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|(t, ..)| t == topic)
            .map(|(_, p, _)| p.clone())
            .collect()
    }
    fn count(&self, topic: &str) -> usize {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|(t, ..)| t == topic)
            .count()
    }
}

/// Device `bm_2_0` with a measured temperature (pushed), a setpoint (writable, pushed) and an
/// expert value (polled).
fn served() -> Served {
    let point = |key: &str, telegram| Point {
        device: "bm_2_0".into(),
        key: key.into(),
        source: (0x35, None),
        telegrams: vec![telegram],
        converter: Converter::Numeric16(Numeric16Kind::Ss10),
        kind: StateKind::Number,
    };
    let item = |telegram| ReadItem {
        bus_address: 0x35,
        telegrams: vec![telegram],
        service: None,
    };
    let entity = |key: &str| Entity {
        key: key.into(),
        unique_id: format!("u_{key}"),
        name: key.into(),
        kind: EntityKind::Sensor {
            unit: None,
            device_class: None,
            state_class: None,
        },
        category: None,
        enabled_by_default: true,
    };
    Served {
        devices: vec![ServedDevice {
            device: Device {
                slug: "bm_2_0".into(),
                name: "Control module".into(),
                model: "BM-2".into(),
                sw_version: None,
                via: None,
            },
            entities: vec![entity("1"), entity("2"), entity("3")],
        }],
        points: vec![point("1", 10), point("2", 20), point("3", 30)],
        push: vec![item(10), item(20)],
        poll: vec![item(30)],
        targets: HashMap::from([(
            ("bm_2_0".to_owned(), "2".to_owned()),
            Target {
                bus_address: 0x30,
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
        info: serde_json::json!({"gateway": "test"}),
    }
}

struct Harness {
    events: mpsc::Sender<Event>,
    commands: mpsc::Sender<Incoming>,
    shutdown: watch::Sender<bool>,
    mqtt: FakeMqtt,
    log: Arc<Mutex<Log>>,
    task: tokio::task::JoinHandle<End>,
}

fn start() -> Harness {
    start_with(Some(EntryState::Ok), Duration::from_secs(600))
}

fn start_with(write_state: Option<EntryState>, poll_interval: Duration) -> Harness {
    let (events_tx, events) = mpsc::channel(8);
    let (commands, commands_rx) = mpsc::channel(8);
    let (shutdown, shutdown_rx) = watch::channel(false);
    let log = Arc::new(Mutex::new(Log::default()));
    let gateway = FakeGateway {
        values: HashMap::from([((0x35, 10), 215), ((0x35, 20), 200), ((0x35, 30), 7)]),
        write_state,
        events,
        log: log.clone(),
    };
    let mqtt = FakeMqtt(Published::default(), Some(log.clone()));
    let topics = Topics::new("wism", "homeassistant", "ism7");
    let publisher = mqtt.clone();
    let task = tokio::spawn(async move {
        let (mut commands_rx, mut shutdown_rx) = (commands_rx, shutdown_rx);
        serve(
            gateway,
            served(),
            &publisher,
            &topics,
            &mut commands_rx,
            &mut shutdown_rx,
            poll_interval,
        )
        .await
    });
    Harness {
        events: events_tx,
        commands,
        shutdown,
        mqtt,
        log,
        task,
    }
}

async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    tokio::time::sleep(Duration::from_millis(20)).await;
}

#[tokio::test]
async fn publishes_discovery_availability_and_initial_values() {
    let h = start();
    settle().await;
    assert!(
        h.mqtt
            .last("homeassistant/device/wism_ism7_bm_2_0/config")
            .is_some()
    );
    assert_eq!(
        h.mqtt.last("wism/bridge/state"),
        Some(Some("online".into()))
    );
    assert!(h.mqtt.last("wism/bridge/info").is_some());
    assert_eq!(h.mqtt.last("wism/bm_2_0/1"), Some(Some("21.5".into())));
    assert_eq!(h.mqtt.last("wism/bm_2_0/3"), Some(Some("0.7".into())));
    let log = h.log.lock().unwrap();
    let kinds: Vec<_> = log.requests.iter().map(|(k, _)| *k).collect();
    assert_eq!(
        kinds,
        vec!["pull", "subscribe"],
        "initial pull of the polled values, then the push subscription"
    );
    // the subscription answers with the current values, so pushed values are not read twice
    let infonumbers = |i: usize| -> Vec<u16> {
        log.requests[i]
            .1
            .iter()
            .flat_map(|e| match e {
                RequestEntry::Read { infonumbers, .. } => infonumbers.clone(),
                RequestEntry::Write { .. } => vec![],
            })
            .collect()
    };
    assert_eq!(infonumbers(0), [30]);
    assert_eq!(infonumbers(1), [10, 20]);
}

#[tokio::test]
async fn pushes_update_values() {
    let h = start();
    settle().await;
    h.events
        .send(Event::Push(vec![resp(0x35, 10, Some(220))]))
        .await
        .unwrap();
    settle().await;
    assert_eq!(h.mqtt.last("wism/bm_2_0/1"), Some(Some("22".into())));
    assert_eq!(h.mqtt.count("wism/bm_2_0/1"), 1 + 1);
}

#[tokio::test]
async fn writes_valid_commands_and_publishes_the_value_read_back() {
    let h = start();
    settle().await;
    h.commands
        .send(Incoming::Command {
            device: "bm_2_0".into(),
            key: "2".into(),
            payload: "22.5".into(),
        })
        .await
        .unwrap();
    settle().await;
    let log = h.log.lock().unwrap();
    let write = log
        .requests
        .iter()
        .find(|(k, _)| *k == "write")
        .expect("written");
    assert!(matches!(
        &write.1[0],
        RequestEntry::Write {
            bus_address: 0x30,
            infonumber: 20,
            value: 225,
            ..
        }
    ));
    assert_eq!(h.mqtt.last("wism/bm_2_0/2"), Some(Some("22.5".into())));
}

#[tokio::test]
async fn refuses_invalid_and_unknown_commands() {
    let h = start();
    settle().await;
    for (device, key, payload) in [
        ("bm_2_0", "2", "99"),
        ("bm_2_0", "1", "20"),
        ("nope", "2", "20"),
    ] {
        h.commands
            .send(Incoming::Command {
                device: device.into(),
                key: key.into(),
                payload: payload.into(),
            })
            .await
            .unwrap();
    }
    settle().await;
    assert!(
        h.log
            .lock()
            .unwrap()
            .requests
            .iter()
            .all(|(k, _)| *k != "write")
    );
    assert!(
        h.mqtt.last("wism/bridge/error").is_some(),
        "the refusal is reported"
    );
}

#[tokio::test]
async fn republishes_everything_after_an_mqtt_reconnect() {
    let h = start();
    settle().await;
    h.commands.send(Incoming::Connected).await.unwrap();
    settle().await;
    assert_eq!(
        h.mqtt.count("homeassistant/device/wism_ism7_bm_2_0/config"),
        2
    );
    assert_eq!(h.mqtt.count("wism/bm_2_0/1"), 2);
    assert_eq!(h.mqtt.count("wism/bridge/state"), 2);
}

#[tokio::test]
async fn shutdown_goes_offline_and_closes_the_gateway() {
    let h = start();
    settle().await;
    h.shutdown.send(true).unwrap();
    assert_eq!(h.task.await.unwrap(), End::Shutdown);
    assert_eq!(
        h.mqtt.last("wism/bridge/state"),
        Some(Some("offline".into()))
    );
    assert!(h.log.lock().unwrap().closed);
}

#[tokio::test]
async fn a_lost_gateway_ends_the_session() {
    let h = start();
    settle().await;
    h.events
        .send(Event::Closed(CloseReason::GatewaySilent))
        .await
        .unwrap();
    assert_eq!(
        h.task.await.unwrap(),
        End::Gateway(CloseReason::GatewaySilent)
    );
    assert_eq!(
        h.mqtt.last("wism/bridge/state"),
        Some(Some("offline".into()))
    );
}

#[tokio::test(start_paused = true)]
async fn expert_values_are_polled_periodically() {
    let h = start();
    settle().await;
    let pulls = || {
        h.log
            .lock()
            .unwrap()
            .requests
            .iter()
            .filter(|(k, _)| *k == "pull")
            .count()
    };
    assert_eq!(pulls(), 1);
    tokio::time::sleep(Duration::from_secs(601)).await;
    settle().await;
    assert_eq!(pulls(), 2);
}

#[tokio::test]
async fn reports_writes_the_gateway_rejects() {
    let h = start_with(Some(EntryState::Error), Duration::from_secs(600));
    settle().await;
    h.commands
        .send(Incoming::Command {
            device: "bm_2_0".into(),
            key: "2".into(),
            payload: "22.5".into(),
        })
        .await
        .unwrap();
    settle().await;
    let errors = h.mqtt.all("wism/bridge/error");
    assert_eq!(errors.len(), 1, "{errors:?}");
    let error: serde_json::Value = serde_json::from_str(errors[0].as_deref().unwrap()).unwrap();
    assert_eq!(error["key"], "2");
    assert!(error["error"].as_str().unwrap().contains("rejected"));
    // the old value stays
    assert_eq!(h.mqtt.last("wism/bm_2_0/2"), Some(Some("20".into())));
}

#[tokio::test]
async fn commands_sent_while_starting_are_refused_not_written_late() {
    let h = start();
    h.commands
        .send(Incoming::Command {
            device: "bm_2_0".into(),
            key: "2".into(),
            payload: "22.5".into(),
        })
        .await
        .unwrap();
    settle().await;
    assert!(
        !h.log
            .lock()
            .unwrap()
            .requests
            .iter()
            .any(|(k, _)| *k == "write")
    );
    assert_eq!(h.mqtt.all("wism/bridge/error").len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_zero_poll_interval_disables_polling() {
    let h = start_with(Some(EntryState::Ok), Duration::ZERO);
    tokio::time::sleep(Duration::from_secs(3600)).await;
    let pulls = h
        .log
        .lock()
        .unwrap()
        .requests
        .iter()
        .filter(|(k, _)| *k == "pull")
        .count();
    assert_eq!(pulls, 1);
    assert!(!h.task.is_finished());
}

#[tokio::test]
async fn reports_writes_the_gateway_does_not_acknowledge() {
    let h = start_with(None, Duration::from_secs(600));
    settle().await;
    h.commands
        .send(Incoming::Command {
            device: "bm_2_0".into(),
            key: "2".into(),
            payload: "22.5".into(),
        })
        .await
        .unwrap();
    settle().await;
    let errors = h.mqtt.all("wism/bridge/error");
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].as_deref().unwrap().contains("not acknowledged"));
}

#[tokio::test]
async fn shutdown_closes_the_gateway_before_reporting_offline() {
    let h = start();
    settle().await;
    h.shutdown.send(true).unwrap();
    settle().await;
    let order = h.log.lock().unwrap().order.clone();
    let close = order.iter().position(|e| *e == "close").expect("closed");
    let offline = order.iter().position(|e| *e == "offline").expect("offline");
    assert!(close < offline, "{order:?}");
}
