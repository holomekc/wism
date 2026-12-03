//! MQTT connection: last will, retained state, command subscription.

use std::time::Duration;

use rumqttc::{AsyncClient, Event, EventLoop, LastWill, MqttOptions, Packet, QoS};
use tokio::sync::mpsc;
use tracing::{debug, info, warn};

use crate::topics::Topics;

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
#[error("MQTT: {0}")]
pub struct MqttError(#[from] rumqttc::ClientError);

#[derive(Clone)]
pub struct Client {
    inner: AsyncClient,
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
        tokio::spawn(run(event_loop, inner.clone(), topics, tx));
        (Self { inner }, rx)
    }

    pub async fn publish(
        &self,
        topic: String,
        payload: String,
        retain: bool,
    ) -> Result<(), MqttError> {
        self.inner
            .publish(topic, QoS::AtLeastOnce, retain, payload)
            .await?;
        Ok(())
    }

    /// Removes a retained message.
    pub async fn clear(&self, topic: String) -> Result<(), MqttError> {
        self.inner
            .publish(topic, QoS::AtLeastOnce, true, Vec::<u8>::new())
            .await?;
        Ok(())
    }

    pub async fn disconnect(&self) -> Result<(), MqttError> {
        self.inner.disconnect().await?;
        Ok(())
    }
}

async fn run(
    mut event_loop: EventLoop,
    client: AsyncClient,
    topics: Topics,
    tx: mpsc::Sender<Incoming>,
) {
    loop {
        match event_loop.poll().await {
            Ok(Event::Incoming(Packet::ConnAck(_))) => {
                info!("connected to MQTT broker");
                if let Err(e) = client
                    .subscribe(topics.command_subscription(), QoS::AtLeastOnce)
                    .await
                {
                    warn!(error = %e, "subscribing to commands failed");
                }
                if tx.send(Incoming::Connected).await.is_err() {
                    return;
                }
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
                let incoming = Incoming::Command {
                    device: device.to_owned(),
                    key: key.to_owned(),
                    payload: String::from_utf8_lossy(&p.payload).into_owned(),
                };
                if tx.send(incoming).await.is_err() {
                    return;
                }
            }
            Ok(Event::Outgoing(rumqttc::Outgoing::Disconnect)) => return,
            Ok(other) => debug!(event = ?other, "mqtt"),
            Err(e) => {
                warn!(error = %e, "MQTT connection lost, retrying in 5 s");
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        }
    }
}
