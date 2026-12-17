//! Session events as MQTT messages: discovery, availability, retained states and
//! `bridge/error`; removal of entities that are no longer served.

use std::future::Future;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;
use tokio::sync::Mutex;
use tracing::{info, warn};
use wism_bridge::serve::{Served, SessionEvent, Sink};

use crate::discovery::mark_removed;
use crate::inventory::{Inventory, NotCounted, Rules};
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
    On(Rules),
}

/// Unix time in seconds.
pub type Clock = fn() -> u64;

fn system_time() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Renders session events on the topics of `docs/mqtt.md`.
pub struct MqttSink<P> {
    publisher: P,
    topics: Topics,
    cleanup: Cleanup,
    clock: Clock,
    memory: Mutex<Memory>,
}

impl<P> std::fmt::Debug for MqttSink<P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MqttSink")
            .field("topics", &self.topics)
            .finish_non_exhaustive()
    }
}

#[derive(Default)]
struct Memory {
    /// The inventory as stored on the broker, once read.
    inventory: Option<Inventory>,
    /// The detection announced last, and whether the inventory recorded it.
    announced: Option<Arc<Served>>,
    recorded: bool,
}

impl<P: Publisher> MqttSink<P> {
    /// A sink that leaves the inventory alone (no cleanup).
    pub fn new(publisher: P, topics: Topics) -> Self {
        Self {
            publisher,
            topics,
            cleanup: Cleanup::Off,
            clock: system_time,
            memory: Mutex::default(),
        }
    }

    #[must_use]
    pub fn with_cleanup(mut self, cleanup: Cleanup) -> Self {
        self.cleanup = cleanup;
        self
    }

    /// Another clock than the system time, for tests.
    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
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
            Cleanup::On(rules) => self.record(&mut memory, &served, rules).await,
        };
        let version = env!("CARGO_PKG_VERSION");
        for d in &served.devices {
            let slug = &d.device.slug;
            let topic = t.discovery(slug);
            if let Some(inventory) = &memory.inventory {
                // The component of the old platform first: it has the key of the new one, so
                // both cannot be in one message.
                let replaced = inventory.replaced(slug);
                if !replaced.is_empty() {
                    let mut message = t.device_discovery(&d.device, &[], version);
                    mark_removed(&mut message, &replaced);
                    p.publish(topic.clone(), message.to_string(), true).await;
                }
            }
            let mut message = t.device_discovery(&d.device, &d.entities, version);
            if let Some(inventory) = &memory.inventory {
                mark_removed(&mut message, &inventory.tombstones(slug));
            }
            p.publish(topic, message.to_string(), true).await;
        }
        for (device, key) in removed {
            p.clear(t.state(&device, &key)).await;
        }
        // Queued after the discovery, so the broker gets a removal before the inventory that
        // records it as done. Publishing does not wait for delivery: if the connection drops
        // in between, the inventory may still say "removed" for a removal Home Assistant never
        // got; the tombstone is then announced again until the next counted detection.
        if let Some(inventory) = &memory.inventory {
            p.publish(t.bridge_inventory(), inventory.to_json(), true)
                .await;
        }
        p.publish(t.bridge_info(), served.info.to_string(), true)
            .await;
    }

    /// Records a new detection once the stored inventory is known; returns `(device, key)` of
    /// the entities it removes.
    async fn record(
        &self,
        memory: &mut Memory,
        served: &Arc<Served>,
        rules: Rules,
    ) -> Vec<(String, String)> {
        let repeated = memory
            .announced
            .as_ref()
            .is_some_and(|a| Arc::ptr_eq(a, served));
        if !repeated {
            memory.announced = Some(served.clone());
            memory.recorded = false;
        }
        if memory.recorded {
            return Vec::new();
        }
        if memory.inventory.is_none() {
            memory.inventory = self.read_inventory().await;
        }
        let Some(inventory) = &memory.inventory else {
            return Vec::new();
        };
        let reconciled = inventory.reconcile(served, (self.clock)(), rules);
        match reconciled.not_counted {
            None => {}
            // Expected whenever a device starts or stops refusing, and after an update.
            Some(why @ (NotCounted::RefusedReadsChanged | NotCounted::RefusedReadsUnknown)) => {
                info!(reason = %why, "this detection does not count; no entity counts as gone");
            }
            Some(why) => {
                let gaps: Vec<String> = served.gaps.iter().map(ToString::to_string).collect();
                warn!(
                    reason = %why,
                    gaps = gaps.join(", "),
                    "this detection does not count; no entity counts as gone"
                );
            }
        }
        for device in &reconciled.missing_devices {
            warn!(
                %device,
                "device not detected; its entities stay in Home Assistant (remove the device there if it is gone for good)"
            );
        }
        for (device, key, platform) in &reconciled.replaced {
            info!(%device, %key, %platform, "removing the old platform of an entity");
        }
        for (device, key) in &reconciled.removed {
            info!(%device, %key, "removing an entity that is no longer served");
        }
        memory.inventory = Some(reconciled.inventory);
        memory.recorded = true;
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
            // The bridge state stays offline; the supervisor logs why.
            SessionEvent::ConnectFailed { .. } => {}
            // Availability already went online; MQTT has nothing to add.
            SessionEvent::Ready => {}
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
