//! Session events as MQTT messages: discovery, availability, retained states and
//! `bridge/error`; removal of entities that are no longer served.

use std::future::Future;
use std::sync::Arc;

use serde_json::json;
use tokio::sync::Mutex;
use tracing::{info, warn};
use wism_bridge::serve::{Served, SessionEvent, Sink};

use crate::discovery::mark_removed;
use crate::inventory::Inventory;
use crate::topics::Topics;

/// MQTT as the sink needs it. Failures are handled (logged, retried) by the adapter.
pub trait Publisher: Send + Sync {
    fn publish(
        &self,
        topic: String,
        payload: String,
        retain: bool,
    ) -> impl Future<Output = ()> + Send;
    fn clear(&self, topic: String) -> impl Future<Output = ()> + Send;
    /// The retained message on [`Topics::bridge_inventory`]: `Ok(None)` when the broker has
    /// none.
    fn stored_inventory(&self) -> impl Future<Output = Result<Option<String>, Unreadable>> + Send;
}

/// The stored inventory could not be read (no broker connection, no answer in time).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("inventory not readable: {0}")]
pub struct Unreadable(pub String);

/// Whether entities that are no longer served are removed from Home Assistant, see
/// [`crate::inventory`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cleanup {
    Off,
    /// After this many complete detections in a row without the entity (at least 1).
    AfterMisses(u32),
}

/// Renders session events on the topics of `docs/mqtt.md`.
pub struct MqttSink<P> {
    publisher: P,
    topics: Topics,
    cleanup: Cleanup,
    memory: Mutex<Memory>,
}

#[derive(Default)]
struct Memory {
    /// The inventory as stored on the broker, once read.
    inventory: Option<Inventory>,
    /// The detection announced last, and whether the inventory counted it.
    announced: Option<Arc<Served>>,
    counted: bool,
}

impl<P: Publisher> MqttSink<P> {
    /// A sink that leaves the inventory alone (no cleanup).
    pub fn new(publisher: P, topics: Topics) -> Self {
        Self {
            publisher,
            topics,
            cleanup: Cleanup::Off,
            memory: Mutex::default(),
        }
    }

    pub fn with_cleanup(mut self, cleanup: Cleanup) -> Self {
        self.cleanup = cleanup;
        self
    }

    pub fn topics(&self) -> &Topics {
        &self.topics
    }

    async fn announce(&self, served: Arc<Served>) {
        let (p, t) = (&self.publisher, &self.topics);
        let mut memory = self.memory.lock().await;
        let removed = match self.cleanup {
            Cleanup::Off => Vec::new(),
            Cleanup::AfterMisses(misses) => self.count(&mut memory, &served, misses).await,
        };
        let version = env!("CARGO_PKG_VERSION");
        for d in &served.devices {
            let mut message = t.device_discovery(&d.device, &d.entities, version);
            if let Some(inventory) = &memory.inventory {
                mark_removed(&mut message, &inventory.tombstones(&d.device.slug));
            }
            p.publish(t.discovery(&d.device.slug), message.to_string(), true)
                .await;
        }
        for (device, key) in removed {
            p.clear(t.state(&device, &key)).await;
        }
        // After the discovery: a removal is recorded as done only once Home Assistant got it.
        if let Some(inventory) = &memory.inventory {
            p.publish(t.bridge_inventory(), inventory.to_json(), true)
                .await;
        }
        p.publish(t.bridge_info(), served.info.to_string(), true)
            .await;
    }

    /// Counts a new detection once the stored inventory is known; returns `(device, key)` of
    /// the entities it removes.
    async fn count(
        &self,
        memory: &mut Memory,
        served: &Arc<Served>,
        misses: u32,
    ) -> Vec<(String, String)> {
        let repeated = memory
            .announced
            .as_ref()
            .is_some_and(|a| Arc::ptr_eq(a, served));
        if !repeated {
            memory.announced = Some(served.clone());
            memory.counted = false;
        }
        if memory.counted {
            return Vec::new();
        }
        if memory.inventory.is_none() {
            memory.inventory = self.read_inventory().await;
        }
        let Some(inventory) = &memory.inventory else {
            return Vec::new();
        };
        let complete = served.gaps.is_empty();
        if !complete {
            let gaps: Vec<String> = served.gaps.iter().map(ToString::to_string).collect();
            warn!(
                gaps = gaps.join(", "),
                "detection incomplete; no entity counts as gone"
            );
        }
        let reconciled = inventory.reconcile(&served.devices, complete, misses.max(1));
        for device in &reconciled.missing_devices {
            warn!(
                %device,
                "device not detected; its entities stay in Home Assistant (remove the device there if it is gone for good)"
            );
        }
        for (device, key) in &reconciled.removed {
            info!(%device, %key, "removing an entity that is no longer served");
        }
        memory.inventory = Some(reconciled.inventory);
        memory.counted = true;
        reconciled.removed
    }

    /// `None` when it cannot be read: then nothing is removed, and the stored one is kept.
    async fn read_inventory(&self) -> Option<Inventory> {
        match self.publisher.stored_inventory().await {
            Ok(None) => {
                info!("no inventory of announced entities yet; starting one");
                Some(Inventory::default())
            }
            Ok(Some(payload)) => match Inventory::parse(&payload) {
                Ok(inventory) => Some(inventory),
                Err(e) => {
                    warn!(error = %e, "stored inventory not usable; starting a new one");
                    Some(Inventory::default())
                }
            },
            Err(e) => {
                warn!(error = %e, "nothing is removed from Home Assistant until it can be read");
                None
            }
        }
    }
}

impl<P: Publisher> Sink for MqttSink<P> {
    async fn emit(&self, event: SessionEvent) {
        let (p, t) = (&self.publisher, &self.topics);
        match event {
            SessionEvent::Announce(served) => self.announce(served).await,
            SessionEvent::Online => p.publish(t.bridge_state(), "online".into(), true).await,
            SessionEvent::Offline => p.publish(t.bridge_state(), "offline".into(), true).await,
            SessionEvent::Changed(changes) => {
                for change in changes {
                    let topic = t.state(&change.device, &change.key);
                    match change.state {
                        Some(state) => p.publish(topic, state.to_string(), true).await,
                        None => p.clear(topic).await,
                    }
                }
            }
            SessionEvent::Refused(r) => {
                let message = json!({
                    "device": r.device,
                    "key": r.key,
                    "payload": r.payload,
                    "error": r.error.to_string(),
                });
                p.publish(t.bridge_error(), message.to_string(), false)
                    .await;
            }
        }
    }
}
