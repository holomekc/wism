//! MQTT connection: last will, retained state, command subscription.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rumqttc::{
    AsyncClient, Event, EventLoop, LastWill, MqttOptions, Packet, QoS, SubscribeFilter,
    SubscribeReasonCode,
};
use tokio::sync::{mpsc, watch};
use tracing::{debug, info, warn};

use wism_bridge::serve::{Command, Input};

use crate::topics::Topics;

/// Longest wait for room in the outgoing queue before a message is dropped.
const PUBLISH_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the broker gets to send the retained inventory after confirming the subscription;
/// brokers send retained messages right after the confirmation.
const RETAINED_GRACE: Duration = Duration::from_secs(2);
/// Longest wait for the stored inventory (including connecting to the broker).
const INVENTORY_TIMEOUT: Duration = Duration::from_secs(10);
/// Largest MQTT packet sent or received. The discovery message of a device with many entities
/// and the inventory exceed the 10 KiB the MQTT library allows by default; a larger packet
/// breaks the connection.
const MAX_PACKET: usize = 1024 * 1024;

#[derive(Debug, Clone)]
pub struct MqttConfig {
    pub host: String,
    pub port: u16,
    pub client_id: String,
    pub username: Option<String>,
    pub password: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum MqttError {
    /// Not connected to the broker; the message was dropped. Everything retained is published
    /// again after the next [`Input::Resync`].
    #[error("not connected to the MQTT broker")]
    Offline,
    #[error("MQTT: {0}")]
    Client(#[from] rumqttc::ClientError),
    /// The broker did not tell within the time whether it holds a retained inventory.
    #[error("the stored inventory was not received in time")]
    InventoryUnknown,
}

#[derive(Clone)]
pub struct Client {
    inner: AsyncClient,
    connected: Arc<AtomicBool>,
    inventory: watch::Receiver<Stored>,
}

impl Client {
    /// Connects in the background (reconnecting on its own) and returns the client and the
    /// stream of inputs for the session: [`Input::Resync`] after every (re)connect, when the
    /// subscriptions are renewed already, and [`Input::Command`] for every command.
    pub fn connect(config: &MqttConfig, topics: Topics) -> (Self, mpsc::Receiver<Input>) {
        let mut options = MqttOptions::new(&config.client_id, &config.host, config.port);
        options.set_keep_alive(Duration::from_secs(30));
        options.set_max_packet_size(MAX_PACKET, MAX_PACKET);
        options.set_last_will(LastWill::new(
            topics.bridge_state(),
            "offline",
            QoS::AtLeastOnce,
            true,
        ));
        if let Some(user) = &config.username {
            options.set_credentials(user, config.password.clone().unwrap_or_default());
        }
        let (inner, event_loop) = AsyncClient::new(options, 256);
        let (tx, rx) = mpsc::channel(256);
        let connected = Arc::new(AtomicBool::new(false));
        let (inventory_tx, inventory) = watch::channel(Stored::default());
        tokio::spawn(run(
            event_loop,
            inner.clone(),
            topics,
            tx,
            connected.clone(),
            Arc::new(inventory_tx),
        ));
        (
            Self {
                inner,
                connected,
                inventory,
            },
            rx,
        )
    }

    /// Never blocks for long: while the broker is away messages are dropped.
    pub async fn publish(
        &self,
        topic: String,
        payload: String,
        retain: bool,
    ) -> Result<(), MqttError> {
        self.send(topic, payload.into_bytes(), retain).await
    }

    /// The retained message on the inventory topic: `None` when the broker holds none. Waits
    /// for the broker connection, at most [`INVENTORY_TIMEOUT`].
    pub async fn stored_inventory(&self) -> Result<Option<String>, MqttError> {
        let mut inventory = self.inventory.clone();
        let known = inventory.wait_for(|s| s.value != Retained::Unknown);
        match tokio::time::timeout(INVENTORY_TIMEOUT, known).await {
            Ok(Ok(stored)) => match &stored.value {
                Retained::Absent => Ok(None),
                Retained::Present(payload) => Ok(Some(payload.clone())),
                Retained::Unknown => Err(MqttError::InventoryUnknown),
            },
            _ => Err(MqttError::InventoryUnknown),
        }
    }

    /// Removes a retained message.
    pub async fn clear(&self, topic: String) -> Result<(), MqttError> {
        self.send(topic, Vec::new(), true).await
    }

    pub async fn disconnect(&self) -> Result<(), MqttError> {
        self.inner.disconnect().await?;
        Ok(())
    }

    async fn send(&self, topic: String, payload: Vec<u8>, retain: bool) -> Result<(), MqttError> {
        if !self.connected.load(Ordering::Relaxed) {
            return Err(MqttError::Offline);
        }
        let publish = self.inner.publish(topic, QoS::AtLeastOnce, retain, payload);
        match tokio::time::timeout(PUBLISH_TIMEOUT, publish).await {
            Ok(result) => Ok(result?),
            Err(_) => Err(MqttError::Offline),
        }
    }
}

/// Drives the connection. Never awaits the client itself: the client waits for this loop to
/// make room in its queue, so awaiting it here could stall both for good.
async fn run(
    mut event_loop: EventLoop,
    client: AsyncClient,
    topics: Topics,
    tx: mpsc::Sender<Input>,
    connected: Arc<AtomicBool>,
    inventory: Arc<watch::Sender<Stored>>,
) {
    let inventory_topic = topics.bridge_inventory();
    // Report the first failure of every outage, not each retry.
    let mut failing = false;
    loop {
        match event_loop.poll().await {
            Ok(Event::Incoming(Packet::ConnAck(_))) => {
                info!("connected to MQTT broker");
                connected.store(true, Ordering::Relaxed);
                failing = false;
                inventory.send_modify(Stored::connected);
                let client = client.clone();
                let filters = vec![
                    SubscribeFilter::new(topics.command_subscription(), QoS::AtLeastOnce),
                    SubscribeFilter::new(inventory_topic.clone(), QoS::AtLeastOnce),
                ];
                tokio::spawn(async move {
                    if let Err(e) = client.subscribe_many(filters).await {
                        warn!(error = %e, "subscribing to commands and the inventory failed");
                    }
                });
                deliver(&tx, Input::Resync);
            }
            Ok(Event::Incoming(Packet::SubAck(ack))) => {
                // The inventory is the second filter; refused, it stays unknown.
                if !matches!(
                    ack.return_codes.get(1),
                    Some(SubscribeReasonCode::Success(_))
                ) {
                    warn!("the broker refused the subscription to the inventory");
                    continue;
                }
                let generation = inventory.borrow().generation;
                let inventory = inventory.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(RETAINED_GRACE).await;
                    inventory.send_if_modified(|s| s.nothing_retained(generation));
                });
            }
            Ok(Event::Incoming(Packet::Publish(p))) if p.topic == inventory_topic => {
                let payload = String::from_utf8_lossy(&p.payload).into_owned();
                inventory.send_modify(|s| s.received(payload));
            }
            Ok(Event::Incoming(Packet::Publish(p))) => {
                // Retained commands would be replayed on every reconnect; never act on them.
                if p.retain {
                    warn!(topic = %p.topic, "ignoring retained command");
                    continue;
                }
                let Some((device, key)) = topics.parse_command(&p.topic) else {
                    continue;
                };
                let payload = String::from_utf8_lossy(&p.payload);
                deliver(&tx, Input::Command(Command::new(device, key, payload)));
            }
            Ok(Event::Outgoing(rumqttc::Outgoing::Disconnect)) => return,
            Ok(other) => debug!(event = ?other, "mqtt"),
            Err(e) => {
                connected.store(false, Ordering::Relaxed);
                inventory.send_if_modified(Stored::disconnected);
                if failing {
                    debug!(error = %e, "MQTT connection failed");
                } else {
                    warn!(error = %e, "no MQTT connection, retrying every 5 s");
                    failing = true;
                }
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        }
    }
}

fn deliver(tx: &mpsc::Sender<Input>, input: Input) {
    if let Err(e) = tx.try_send(input) {
        warn!(error = %e, "bridge is not keeping up; dropping an MQTT event");
    }
}

/// What the broker holds on the inventory topic, as far as this connection knows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum Retained {
    /// Not connected, or the broker may still send it.
    #[default]
    Unknown,
    Absent,
    Present(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Stored {
    value: Retained,
    /// Counts connections, so a late timer of an old connection changes nothing.
    generation: u64,
}

impl Stored {
    fn connected(&mut self) {
        self.generation += 1;
        self.value = Retained::Unknown;
    }

    fn disconnected(&mut self) -> bool {
        self.generation += 1;
        std::mem::replace(&mut self.value, Retained::Unknown) != Retained::Unknown
    }

    /// The broker confirmed the subscription of connection `generation` and sent nothing
    /// since: it holds no inventory.
    fn nothing_retained(&mut self, generation: u64) -> bool {
        if generation != self.generation || self.value != Retained::Unknown {
            return false;
        }
        self.value = Retained::Absent;
        true
    }

    /// An empty message removes the retained one.
    fn received(&mut self, payload: String) {
        self.value = if payload.is_empty() {
            Retained::Absent
        } else {
            Retained::Present(payload)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connected() -> Stored {
        let mut s = Stored::default();
        s.connected();
        s
    }

    #[test]
    fn nothing_sent_after_the_subscription_means_absent() {
        let mut s = connected();
        let generation = s.generation;
        assert!(s.nothing_retained(generation));
        assert_eq!(s.value, Retained::Absent);
    }

    #[test]
    fn a_retained_message_is_kept() {
        let mut s = connected();
        let generation = s.generation;
        s.received("{}".into());
        assert!(!s.nothing_retained(generation));
        assert_eq!(s.value, Retained::Present("{}".into()));
        s.received(String::new());
        assert_eq!(s.value, Retained::Absent);
    }

    #[test]
    fn a_timer_of_an_earlier_connection_changes_nothing() {
        let mut s = connected();
        let old = s.generation;
        assert!(!s.disconnected());
        s.connected();
        assert!(!s.nothing_retained(old));
        assert_eq!(s.value, Retained::Unknown);
    }

    #[test]
    fn a_lost_connection_forgets_what_the_broker_held() {
        let mut s = connected();
        s.received("{}".into());
        assert!(s.disconnected());
        assert_eq!(s.value, Retained::Unknown);
    }
}
