//! Binds the bridge's ports to the real gateway session and MQTT client.

use tokio::sync::{mpsc, watch};
use tracing::warn;
use wism_bridge::serve::{Gateway, GatewayError};
use wism_gateway::session::{CloseReason, Event, Session, SessionError};
use wism_mqtt::client::{Client, MqttError};
use wism_mqtt::sink::Publisher;
use wism_proto::bundle::{RequestEntry, ResponseEntry};

pub struct SessionGateway {
    pub session: Session,
    pub events: mpsc::Receiver<Event>,
    /// Backs up [`Event::Closed`], which a full event channel can drop.
    pub closed: watch::Receiver<Option<CloseReason>>,
}

impl SessionGateway {
    pub fn new(session: Session, events: mpsc::Receiver<Event>) -> Self {
        let closed = session.closed();
        Self {
            session,
            events,
            closed,
        }
    }
}

fn failed(e: SessionError) -> GatewayError {
    GatewayError(e.to_string())
}

impl Gateway for SessionGateway {
    async fn pull(
        &mut self,
        entries: Vec<RequestEntry>,
    ) -> Result<Vec<ResponseEntry>, GatewayError> {
        self.session.pull(entries).await.map_err(failed)
    }

    async fn subscribe(
        &mut self,
        entries: Vec<RequestEntry>,
    ) -> Result<Vec<ResponseEntry>, GatewayError> {
        self.session.subscribe(entries).await.map_err(failed)
    }

    async fn write(
        &mut self,
        entries: Vec<RequestEntry>,
    ) -> Result<Vec<ResponseEntry>, GatewayError> {
        self.session.write(entries).await.map_err(failed)
    }

    async fn next_event(&mut self) -> Option<Event> {
        let closed = &mut self.closed;
        tokio::select! {
            biased;
            event = self.events.recv() => event,
            reason = closed.wait_for(Option::is_some) => {
                reason.ok().and_then(|r| r.clone()).map(Event::Closed)
            }
        }
    }

    async fn close(self) {
        if let Err(e) = self.session.close().await {
            warn!(error = %e, "closing the gateway session failed");
        }
    }
}

/// Publishes through the MQTT client, which queues while the broker is away.
pub struct MqttPublisher(pub Client);

impl Publisher for MqttPublisher {
    async fn publish(&self, topic: String, payload: String, retain: bool) {
        report(&topic, self.0.publish(topic.clone(), payload, retain).await);
    }

    async fn clear(&self, topic: String) {
        report(&topic, self.0.clear(topic.clone()).await);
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
