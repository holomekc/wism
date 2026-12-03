//! MQTT connection: last will, retained state, command subscription.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rumqttc::{AsyncClient, Event, EventLoop, LastWill, MqttOptions, Packet, QoS};
use tokio::sync::mpsc;
use tracing::{debug, info, warn};

use crate::topics::Topics;

/// Longest wait for room in the outgoing queue before a message is dropped.
const PUBLISH_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub struct MqttConfig {
    pub host: String,
    pub port: u16,
    pub client_id: String,
    pub username: Option<String>,
    pub password: Option<String>,
}

/// Something the broker sent that the bridge must react to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Incoming {
    /// (Re)connected: publish state and discovery again, subscriptions are renewed already.
    Connected,
    Command {
        device: String,
        key: String,
        payload: String,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum MqttError {
    /// Not connected to the broker; the message was dropped. Everything retained is published
    /// again after the next [`Incoming::Connected`].
    #[error("not connected to the MQTT broker")]
    Offline,
    #[error("MQTT: {0}")]
    Client(#[from] rumqttc::ClientError),
}

#[derive(Clone)]
pub struct Client {
    inner: AsyncClient,
    connected: Arc<AtomicBool>,
}

impl Client {
    /// Connects in the background (reconnecting on its own) and returns the client and the
    /// stream of incoming events.
    pub fn connect(config: &MqttConfig, topics: Topics) -> (Self, mpsc::Receiver<Incoming>) {
        let mut options = MqttOptions::new(&config.client_id, &config.host, config.port);
        options.set_keep_alive(Duration::from_secs(30));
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
        tokio::spawn(run(
            event_loop,
            inner.clone(),
            topics,
            tx,
            connected.clone(),
        ));
        (Self { inner, connected }, rx)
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
    tx: mpsc::Sender<Incoming>,
    connected: Arc<AtomicBool>,
) {
    // Report the first failure of every outage, not each retry.
    let mut failing = false;
    loop {
        match event_loop.poll().await {
            Ok(Event::Incoming(Packet::ConnAck(_))) => {
                info!("connected to MQTT broker");
                connected.store(true, Ordering::Relaxed);
                failing = false;
                let client = client.clone();
                let filter = topics.command_subscription();
                tokio::spawn(async move {
                    if let Err(e) = client.subscribe(filter, QoS::AtLeastOnce).await {
                        warn!(error = %e, "subscribing to commands failed");
                    }
                });
                deliver(&tx, Incoming::Connected);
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
                deliver(
                    &tx,
                    Incoming::Command {
                        device: device.to_owned(),
                        key: key.to_owned(),
                        payload: String::from_utf8_lossy(&p.payload).into_owned(),
                    },
                );
            }
            Ok(Event::Outgoing(rumqttc::Outgoing::Disconnect)) => return,
            Ok(other) => debug!(event = ?other, "mqtt"),
            Err(e) => {
                connected.store(false, Ordering::Relaxed);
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

fn deliver(tx: &mpsc::Sender<Incoming>, incoming: Incoming) {
    if let Err(e) = tx.try_send(incoming) {
        warn!(error = %e, "bridge is not keeping up; dropping an MQTT event");
    }
}
