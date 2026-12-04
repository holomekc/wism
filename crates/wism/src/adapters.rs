//! Binds the bridge's MQTT sink to the real MQTT client.

use tracing::warn;
use wism_mqtt::client::{Client, MqttError};
use wism_mqtt::sink::{Publisher, Unreadable};

/// Publishes through the MQTT client, which queues while the broker is away.
pub(crate) struct MqttPublisher(pub Client);

impl Publisher for MqttPublisher {
    async fn publish(&self, topic: String, payload: String, retain: bool) {
        report(&topic, self.0.publish(topic.clone(), payload, retain).await);
    }

    async fn clear(&self, topic: String) {
        report(&topic, self.0.clear(topic.clone()).await);
    }

    async fn stored_inventory(&self) -> Result<Option<String>, Unreadable> {
        self.0
            .stored_inventory()
            .await
            .map_err(|e| Unreadable(e.to_string()))
    }
}

fn report(topic: &str, result: Result<(), MqttError>) {
    match result {
        Ok(()) => {}
        // Published again after the reconnect.
        Err(MqttError::Offline) => tracing::debug!(%topic, "dropped while offline"),
        Err(e) => warn!(%topic, error = %e, "publishing failed"),
    }
}
