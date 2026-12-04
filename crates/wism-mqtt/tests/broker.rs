//! Against a real MQTT broker, when one is given:
//! `WISM_TEST_MQTT=127.0.0.1:1883 cargo test -p wism-mqtt --test broker`. A throwaway broker
//! will do: `docker run --rm -p 127.0.0.1:1883:1883 eclipse-mosquitto:2 mosquitto -c
//! /mosquitto-no-auth.conf`. Without it the tests are skipped.

#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use tokio::sync::mpsc;
use wism_bridge::entities::{Device, Entity, EntityKind};
use wism_bridge::sampling::SamplingClass;
use wism_bridge::serve::{Input, Served, ServedDevice, SessionEvent, Sink};
use wism_mqtt::client::{Client, MqttConfig};
use wism_mqtt::inventory::Rules;
use wism_mqtt::sink::{Cleanup, MqttSink, Publisher, Unreadable};
use wism_mqtt::topics::Topics;

fn broker() -> Option<(String, u16)> {
    let Ok(address) = std::env::var("WISM_TEST_MQTT") else {
        eprintln!("note: WISM_TEST_MQTT not set, skipping");
        return None;
    };
    let (host, port) = address.rsplit_once(':')?;
    Some((host.to_owned(), port.parse().ok()?))
}

/// A prefix of its own for every run, so runs do not see each other's retained messages.
fn topics() -> Topics {
    let run = format!("wism-test-{}-{}", std::process::id(), nanos());
    Topics::new(&run, &format!("{run}-ha"), "ism7")
}

async fn connect(topics: &Topics) -> (Client, mpsc::Receiver<Input>) {
    let (host, port) = broker().unwrap();
    let (client, mut inputs) = Client::connect(
        &MqttConfig {
            host,
            port,
            client_id: format!("{}-{}", topics.prefix(), nanos()),
            username: None,
            password: None,
        },
        topics.clone(),
    );
    // connected once the first resync arrives
    let first = tokio::time::timeout(Duration::from_secs(10), inputs.recv()).await;
    assert!(matches!(first, Ok(Some(Input::Resync))), "not connected");
    (client, inputs)
}

fn nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos())
}

struct Through(Client);

impl Publisher for Through {
    async fn publish(&self, topic: String, payload: String, retain: bool) {
        self.0.publish(topic, payload, retain).await.unwrap();
    }
    async fn clear(&self, topic: String) {
        self.0.clear(topic).await.unwrap();
    }
    async fn stored_inventory(&self) -> Result<Option<String>, Unreadable> {
        self.0
            .stored_inventory()
            .await
            .map_err(|e| Unreadable(e.to_string()))
    }
}

/// Reads the retained message of a topic with a client of its own.
async fn retained(topic: &str) -> Option<Value> {
    let (host, port) = broker().unwrap();
    let mut options = rumqttc::MqttOptions::new(format!("reader-{}", nanos()), host, port);
    options.set_max_packet_size(1 << 20, 1 << 20);
    let (client, mut events) = rumqttc::AsyncClient::new(options, 16);
    client
        .subscribe(topic, rumqttc::QoS::AtLeastOnce)
        .await
        .unwrap();
    let found = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Ok(rumqttc::Event::Incoming(rumqttc::Packet::Publish(p))) = events.poll().await
                && p.topic == topic
            {
                return p.payload;
            }
        }
    })
    .await
    .ok()?;
    let _ = client.disconnect().await;
    serde_json::from_slice(&found).ok()
}

fn served(keys: &[&str]) -> Arc<Served> {
    let entities = keys
        .iter()
        .map(|key| Entity {
            key: (*key).into(),
            unique_id: format!("u_{key}"),
            name: (*key).into(),
            kind: EntityKind::BinarySensor,
            category: None,
            enabled_by_default: true,
            sampling: SamplingClass::Measured,
        })
        .collect();
    Arc::new(Served {
        devices: vec![ServedDevice {
            device: Device {
                slug: "bm_2_0".into(),
                name: "Control module".into(),
                german_name: String::new(),
                name_index: None,
                model: "BM-2".into(),
                sw_version: None,
                via: None,
            },
            entities,
        }],
        points: vec![],
        targets: HashMap::new(),
        info: json!({}),
        gaps: vec![],
        refused_reads: std::collections::BTreeSet::default(),
    })
}

#[tokio::test]
async fn reads_whether_the_broker_holds_an_inventory() {
    if broker().is_none() {
        return;
    }
    let topics = topics();
    let (client, _inputs) = connect(&topics).await;
    assert_eq!(client.stored_inventory().await.unwrap(), None);
    client
        .publish(topics.bridge_inventory(), "{\"format\":1}".into(), true)
        .await
        .unwrap();
    let _ = client.disconnect().await;

    let (client, _inputs) = connect(&topics).await;
    assert_eq!(
        client.stored_inventory().await.unwrap().as_deref(),
        Some("{\"format\":1}")
    );
    client.clear(topics.bridge_inventory()).await.unwrap();
    let _ = client.disconnect().await;
}

/// Four "restarts" of wism, each with a new connection and a new detection: the inventory
/// lives on the broker only.
#[tokio::test]
async fn removes_an_entity_after_three_restarts_without_it() {
    if broker().is_none() {
        return;
    }
    let topics = topics();
    let discovery = topics.discovery("bm_2_0");
    for (run, keys) in [&["1", "2"][..], &["1"], &["1"], &["1"], &["1"]]
        .into_iter()
        .enumerate()
    {
        let (client, _inputs) = connect(&topics).await;
        let sink = MqttSink::new(Through(client.clone()), topics.clone()).with_cleanup(
            Cleanup::On(Rules {
                misses: 3,
                min_age_secs: 0,
            }),
        );
        if run == 0 {
            client
                .publish(topics.state("bm_2_0", "2"), "1".into(), true)
                .await
                .unwrap();
        }
        sink.emit(SessionEvent::Announce(served(keys))).await;
        // let the broker store everything before the next "restart"
        tokio::time::sleep(Duration::from_millis(300)).await;
        let _ = client.disconnect().await;

        let message = retained(&discovery).await.unwrap();
        let component = &message["components"]["2"];
        match run {
            0 => assert_eq!(component["platform"], "binary_sensor"),
            3 => assert_eq!(*component, json!({"platform": "binary_sensor"})),
            _ => assert!(component.is_null(), "run {run}: {message}"),
        }
    }
    let state = retained(&topics.state("bm_2_0", "2")).await;
    assert_eq!(state, None, "the value of the removed entity is cleared");

    // leave nothing behind
    let (client, _inputs) = connect(&topics).await;
    for topic in [discovery, topics.bridge_inventory(), topics.bridge_info()] {
        client.clear(topic).await.unwrap();
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let _ = client.disconnect().await;
}

/// The discovery message of a heat generator (80 entities and more) and the inventory exceed
/// the 10 KiB the MQTT library allows by default.
#[tokio::test]
async fn sends_and_receives_large_messages() {
    if broker().is_none() {
        return;
    }
    let topics = topics();
    let large = format!("{{\"format\":1,\"pad\":\"{}\"}}", "x".repeat(200 * 1024));
    let (client, _inputs) = connect(&topics).await;
    client
        .publish(topics.bridge_inventory(), large.clone(), true)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let _ = client.disconnect().await;

    let (client, _inputs) = connect(&topics).await;
    assert_eq!(
        client.stored_inventory().await.unwrap().map(|s| s.len()),
        Some(large.len())
    );
    client.clear(topics.bridge_inventory()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let _ = client.disconnect().await;
}
