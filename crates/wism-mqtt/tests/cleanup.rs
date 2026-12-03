//! Removing entities that are no longer served: the MQTT sink with a fake broker that holds
//! the stored inventory.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use wism_bridge::entities::{Device, Entity, EntityKind};
use wism_bridge::serve::{DetectionGap, Served, ServedDevice, SessionEvent, Sink};
use wism_mqtt::inventory::Inventory;
use wism_mqtt::sink::{Cleanup, MqttSink, Publisher, Unreadable};
use wism_mqtt::topics::Topics;

const INVENTORY: &str = "wism/bridge/inventory";
const BM: &str = "homeassistant/device/wism_ism7_bm_2_0/config";
const MM: &str = "homeassistant/device/wism_ism7_mm_1/config";

/// Topic, payload (None = cleared), retain.
type Published = Arc<Mutex<Vec<(String, Option<String>, bool)>>>;
type Reading = Result<Option<String>, Unreadable>;

#[derive(Clone, Default)]
struct Broker {
    published: Published,
    /// What reading the inventory yields.
    stored: Arc<Mutex<Option<Reading>>>,
    reads: Arc<Mutex<usize>>,
}

impl Publisher for Broker {
    async fn publish(&self, topic: String, payload: String, retain: bool) {
        self.published
            .lock()
            .unwrap()
            .push((topic, Some(payload), retain));
    }
    async fn clear(&self, topic: String) {
        self.published.lock().unwrap().push((topic, None, true));
    }
    async fn stored_inventory(&self) -> Result<Option<String>, Unreadable> {
        *self.reads.lock().unwrap() += 1;
        self.stored.lock().unwrap().clone().unwrap_or(Ok(None))
    }
}

impl Broker {
    fn storing(stored: Reading) -> Self {
        let broker = Self::default();
        *broker.stored.lock().unwrap() = Some(stored);
        broker
    }

    fn last(&self, topic: &str) -> Option<Option<String>> {
        self.published
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(t, ..)| t == topic)
            .map(|(_, p, _)| p.clone())
    }

    fn json(&self, topic: &str) -> Value {
        let payload = self.last(topic).flatten().expect("published");
        serde_json::from_str(&payload).unwrap()
    }

    fn inventory(&self) -> Inventory {
        Inventory::parse(&self.last(INVENTORY).flatten().expect("inventory")).unwrap()
    }

    fn topics(&self) -> Vec<String> {
        self.published
            .lock()
            .unwrap()
            .iter()
            .map(|(t, ..)| t.clone())
            .collect()
    }

    fn reset(&self) {
        self.published.lock().unwrap().clear();
    }
}

fn device(slug: &str, keys: &[&str]) -> ServedDevice {
    ServedDevice {
        device: Device {
            slug: slug.into(),
            name: slug.into(),
            model: "BM-2".into(),
            sw_version: None,
            via: None,
        },
        entities: keys
            .iter()
            .map(|key| Entity {
                key: (*key).into(),
                unique_id: format!("u_{slug}_{key}"),
                name: (*key).into(),
                kind: EntityKind::BinarySensor,
                category: None,
                enabled_by_default: true,
            })
            .collect(),
    }
}

fn served(devices: Vec<ServedDevice>, gaps: Vec<DetectionGap>) -> Arc<Served> {
    Arc::new(Served {
        devices,
        points: vec![],
        push: vec![],
        poll: vec![],
        targets: HashMap::new(),
        info: json!({}),
        gaps,
        refused_reads: Default::default(),
    })
}

/// `bm_2_0` with `1` and `2`, `mm_1` with `3`.
fn all() -> Arc<Served> {
    served(
        vec![device("bm_2_0", &["1", "2"]), device("mm_1", &["3"])],
        vec![],
    )
}

fn without_2() -> Arc<Served> {
    served(
        vec![device("bm_2_0", &["1"]), device("mm_1", &["3"])],
        vec![],
    )
}

/// The inventory after `all()` and then `missed` complete detections without `2`.
fn stored(missed: usize) -> String {
    let mut r = Inventory::default().reconcile(&all().devices, true, 3);
    for _ in 0..missed {
        r = r.inventory.reconcile(&without_2().devices, true, 3);
    }
    r.inventory.to_json()
}

fn sink(broker: &Broker) -> MqttSink<Broker> {
    MqttSink::new(broker.clone(), Topics::new("wism", "homeassistant", "ism7"))
        .with_cleanup(Cleanup::AfterMisses(3))
}

async fn announce(sink: &MqttSink<Broker>, served: &Arc<Served>) {
    sink.emit(SessionEvent::Announce(served.clone())).await;
}

#[tokio::test]
async fn the_first_detection_starts_the_inventory() {
    let broker = Broker::default();
    announce(&sink(&broker), &all()).await;
    assert_eq!(
        broker.inventory(),
        Inventory::default()
            .reconcile(&all().devices, true, 3)
            .inventory
    );
    let retained = broker
        .published
        .lock()
        .unwrap()
        .iter()
        .all(|(t, _, retain)| t != INVENTORY || *retain);
    assert!(retained);
    // discovery first: a removal must reach Home Assistant before it is recorded as done
    let topics = broker.topics();
    let pos = |t: &str| topics.iter().position(|x| x == t).unwrap();
    assert!(pos(BM) < pos(INVENTORY) && pos(MM) < pos(INVENTORY));
}

#[tokio::test]
async fn an_entity_missed_three_times_is_removed_from_home_assistant() {
    let broker = Broker::storing(Ok(Some(stored(2))));
    announce(&sink(&broker), &without_2()).await;
    let discovery = broker.json(BM);
    assert_eq!(
        discovery["components"]["2"],
        json!({"platform": "binary_sensor"})
    );
    assert_eq!(discovery["components"]["1"]["platform"], "binary_sensor");
    assert!(discovery["components"]["1"]["unique_id"].is_string());
    // its retained value is cleared
    assert_eq!(broker.last("wism/bm_2_0/2"), Some(None));
    assert_eq!(broker.inventory().tombstones("bm_2_0").len(), 1);
}

#[tokio::test]
async fn an_entity_missed_twice_stays() {
    let broker = Broker::storing(Ok(Some(stored(1))));
    announce(&sink(&broker), &without_2()).await;
    assert!(broker.json(BM)["components"].get("2").is_none());
    assert_eq!(broker.last("wism/bm_2_0/2"), None);
    assert_eq!(broker.inventory().misses("bm_2_0", "2"), Some(2));
}

#[tokio::test]
async fn the_removal_is_left_out_after_the_next_detection() {
    let broker = Broker::storing(Ok(Some(stored(3))));
    announce(&sink(&broker), &without_2()).await;
    assert!(broker.json(BM)["components"].get("2").is_none());
    assert_eq!(broker.inventory().platform("bm_2_0", "2"), None);
}

#[tokio::test]
async fn a_resync_announces_again_without_counting_again() {
    let broker = Broker::storing(Ok(Some(stored(1))));
    let sink = sink(&broker);
    let detection = without_2();
    announce(&sink, &detection).await;
    announce(&sink, &detection).await;
    assert_eq!(broker.inventory().misses("bm_2_0", "2"), Some(2));
    // read once, then kept
    assert_eq!(*broker.reads.lock().unwrap(), 1);
    // a new session is a new detection
    let next = without_2();
    announce(&sink, &next).await;
    assert_eq!(
        broker.json(BM)["components"]["2"],
        json!({"platform": "binary_sensor"})
    );
    // and a resync keeps announcing the removal
    broker.reset();
    announce(&sink, &next).await;
    assert_eq!(
        broker.json(BM)["components"]["2"],
        json!({"platform": "binary_sensor"})
    );
}

#[tokio::test]
async fn an_incomplete_detection_removes_nothing() {
    let broker = Broker::storing(Ok(Some(stored(2))));
    let partial = served(
        vec![device("bm_2_0", &["1"]), device("mm_1", &["3"])],
        vec![DetectionGap::UnansweredReads(4)],
    );
    announce(&sink(&broker), &partial).await;
    assert!(broker.json(BM)["components"].get("2").is_none());
    assert_eq!(broker.last("wism/bm_2_0/2"), None);
    assert_eq!(broker.inventory().misses("bm_2_0", "2"), Some(2));
}

#[tokio::test]
async fn a_missing_device_is_left_as_it_is() {
    let broker = Broker::storing(Ok(Some(stored(0))));
    let only_bm = served(vec![device("bm_2_0", &["1", "2"])], vec![]);
    for _ in 0..5 {
        announce(&sink(&broker), &only_bm).await;
        *broker.stored.lock().unwrap() = Some(Ok(broker.last(INVENTORY).flatten()));
    }
    // neither its discovery nor its values are touched
    assert!(
        !broker
            .topics()
            .iter()
            .any(|t| t == MM || t.starts_with("wism/mm_1"))
    );
    assert_eq!(
        broker.inventory().platform("mm_1", "3"),
        Some("binary_sensor")
    );
    assert_eq!(broker.inventory().misses("mm_1", "3"), Some(0));
}

#[tokio::test]
async fn an_unreadable_inventory_removes_nothing_and_is_not_overwritten() {
    let broker = Broker::storing(Err(Unreadable("no answer".into())));
    let sink = sink(&broker);
    let detection = without_2();
    announce(&sink, &detection).await;
    assert!(broker.last(BM).is_some());
    assert_eq!(broker.last(INVENTORY), None);
    assert_eq!(broker.last("wism/bm_2_0/2"), None);

    // readable at the resync after the broker came back: this detection counts once
    *broker.stored.lock().unwrap() = Some(Ok(Some(stored(2))));
    announce(&sink, &detection).await;
    assert_eq!(broker.last("wism/bm_2_0/2"), Some(None));
    announce(&sink, &detection).await;
    assert_eq!(*broker.reads.lock().unwrap(), 2);
}

#[tokio::test]
async fn a_garbled_inventory_starts_over() {
    let broker = Broker::storing(Ok(Some("{garbage".into())));
    announce(&sink(&broker), &without_2()).await;
    assert_eq!(broker.last("wism/bm_2_0/2"), None);
    assert_eq!(
        broker.inventory(),
        Inventory::default()
            .reconcile(&without_2().devices, true, 3)
            .inventory
    );
}

#[tokio::test]
async fn without_cleanup_there_is_no_inventory() {
    let broker = Broker::storing(Ok(Some(stored(2))));
    let sink = MqttSink::new(broker.clone(), Topics::new("wism", "homeassistant", "ism7"));
    announce(&sink, &without_2()).await;
    assert_eq!(*broker.reads.lock().unwrap(), 0);
    assert_eq!(broker.last(INVENTORY), None);
    assert!(broker.json(BM)["components"].get("2").is_none());
    assert_eq!(broker.last("wism/bm_2_0/2"), None);
}
