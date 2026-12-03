//! Session events as MQTT messages: discovery, availability, retained states and
//! `bridge/error`.

use std::future::Future;

use serde_json::json;
use wism_bridge::serve::{SessionEvent, Sink};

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
}

/// Renders session events on the topics of `docs/mqtt.md`.
pub struct MqttSink<P> {
    publisher: P,
    topics: Topics,
}

impl<P: Publisher> MqttSink<P> {
    pub fn new(publisher: P, topics: Topics) -> Self {
        Self { publisher, topics }
    }

    pub fn topics(&self) -> &Topics {
        &self.topics
    }
}

impl<P: Publisher> Sink for MqttSink<P> {
    async fn emit(&self, event: SessionEvent) {
        let (p, t) = (&self.publisher, &self.topics);
        match event {
            SessionEvent::Announce(served) => {
                let version = env!("CARGO_PKG_VERSION");
                for d in &served.devices {
                    let message = t.device_discovery(&d.device, &d.entities, version);
                    p.publish(t.discovery(&d.device.slug), message.to_string(), true)
                        .await;
                }
                p.publish(t.bridge_info(), served.info.to_string(), true)
                    .await;
            }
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
