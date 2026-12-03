//! Serving one gateway session: discovery, availability, values, pushes, polls and writes.

use std::collections::HashMap;
use std::future::Future;
use std::time::Duration;

use serde_json::json;
use tokio::sync::{mpsc, watch};
use tracing::{info, warn};
use wism_gateway::plan::{ReadItem, read_entries};
use wism_gateway::session::{CloseReason, Event};
use wism_mqtt::client::Incoming;
use wism_mqtt::discovery::{Device, Entity};
use wism_mqtt::topics::Topics;
use wism_proto::bundle::{RequestEntry, ResponseEntry};

use crate::command::Target;
use crate::values::{Change, Point, ValueTracker};

/// Sampling interval requested for push subscriptions, as the official client does.
const PUSH_SAMPLING_SECS: u16 = 60;

/// The gateway as the serving loop needs it.
pub trait Gateway: Send {
    fn pull(
        &mut self,
        entries: Vec<RequestEntry>,
    ) -> impl Future<Output = Result<Vec<ResponseEntry>, GatewayError>> + Send;
    fn subscribe(
        &mut self,
        entries: Vec<RequestEntry>,
    ) -> impl Future<Output = Result<Vec<ResponseEntry>, GatewayError>> + Send;
    fn write(
        &mut self,
        entries: Vec<RequestEntry>,
    ) -> impl Future<Output = Result<Vec<ResponseEntry>, GatewayError>> + Send;
    fn next_event(&mut self) -> impl Future<Output = Option<Event>> + Send;
    /// Removes subscriptions and closes the connection cleanly.
    fn close(self) -> impl Future<Output = ()> + Send;
}

/// MQTT as the serving loop needs it. Failures are handled (logged, retried) by the adapter.
pub trait Publisher: Send + Sync {
    fn publish(
        &self,
        topic: String,
        payload: String,
        retain: bool,
    ) -> impl Future<Output = ()> + Send;
    fn clear(&self, topic: String) -> impl Future<Output = ()> + Send;
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct GatewayError(pub String);

/// Everything served for one detected installation.
#[derive(Debug, Clone)]
pub struct Served {
    pub devices: Vec<ServedDevice>,
    pub points: Vec<Point>,
    /// Read once, then subscribed.
    pub push: Vec<ReadItem>,
    /// Read once, then polled.
    pub poll: Vec<ReadItem>,
    /// Writable values by (device, key).
    pub targets: HashMap<(String, String), Target>,
    /// Published to `bridge/info`.
    pub info: serde_json::Value,
}

#[derive(Debug, Clone)]
pub struct ServedDevice {
    pub device: Device,
    pub entities: Vec<Entity>,
}

/// Why serving ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    Shutdown,
    Gateway(CloseReason),
    Failed(String),
}

pub async fn serve<G: Gateway, P: Publisher>(
    mut gateway: G,
    served: Served,
    mqtt: P,
    topics: Topics,
    mut commands: mpsc::Receiver<Incoming>,
    mut shutdown: watch::Receiver<bool>,
    poll_interval: Duration,
) -> End {
    let mut session = Serving {
        served,
        mqtt: &mqtt,
        topics: &topics,
        tracker: None,
    };
    session.tracker = Some(ValueTracker::new(session.served.points.clone()));
    let end = session
        .run(&mut gateway, &mut commands, &mut shutdown, poll_interval)
        .await;
    mqtt.publish(topics.bridge_state(), "offline".into(), true)
        .await;
    gateway.close().await;
    info!(?end, "session ended");
    end
}

struct Serving<'a, P> {
    served: Served,
    mqtt: &'a P,
    topics: &'a Topics,
    tracker: Option<ValueTracker>,
}

impl<P: Publisher> Serving<'_, P> {
    async fn run<G: Gateway>(
        &mut self,
        gateway: &mut G,
        commands: &mut mpsc::Receiver<Incoming>,
        shutdown: &mut watch::Receiver<bool>,
        poll_interval: Duration,
    ) -> End {
        self.announce().await;
        let all: Vec<ReadItem> = self
            .served
            .push
            .iter()
            .chain(&self.served.poll)
            .cloned()
            .collect();
        match gateway.pull(read_entries(&all, None)).await {
            Ok(values) => self.apply(&values).await,
            Err(e) => return End::Failed(e.to_string()),
        }
        let push = read_entries(&self.served.push, Some(PUSH_SAMPLING_SECS));
        if !push.is_empty() {
            match gateway.subscribe(push).await {
                Ok(values) => self.apply(&values).await,
                Err(e) => return End::Failed(e.to_string()),
            }
        }

        let poll = read_entries(&self.served.poll, None);
        let mut ticker =
            tokio::time::interval_at(tokio::time::Instant::now() + poll_interval, poll_interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() {
                        return End::Shutdown;
                    }
                }
                event = gateway.next_event() => match event {
                    Some(Event::Push(values)) => self.apply(&values).await,
                    Some(Event::Closed(reason)) => return End::Gateway(reason),
                    None => return End::Failed("gateway events ended".into()),
                },
                _ = ticker.tick(), if !poll.is_empty() => match gateway.pull(poll.clone()).await {
                    Ok(values) => self.apply(&values).await,
                    Err(e) => return End::Failed(e.to_string()),
                },
                incoming = commands.recv() => match incoming {
                    Some(Incoming::Connected) => self.republish().await,
                    Some(Incoming::Command { device, key, payload }) => {
                        if let Err(end) = self.command(gateway, &device, &key, &payload).await {
                            return end;
                        }
                    }
                    None => return End::Shutdown,
                },
            }
        }
    }

    /// Discovery, info and availability.
    async fn announce(&self) {
        let version = env!("CARGO_PKG_VERSION");
        for d in &self.served.devices {
            let message = self
                .topics
                .device_discovery(&d.device, &d.entities, version);
            self.mqtt
                .publish(
                    self.topics.discovery(&d.device.slug),
                    message.to_string(),
                    true,
                )
                .await;
        }
        self.mqtt
            .publish(
                self.topics.bridge_info(),
                self.served.info.to_string(),
                true,
            )
            .await;
        self.mqtt
            .publish(self.topics.bridge_state(), "online".into(), true)
            .await;
    }

    async fn republish(&self) {
        self.announce().await;
        if let Some(tracker) = &self.tracker {
            for change in tracker.current() {
                self.publish_change(change).await;
            }
        }
    }

    async fn apply(&mut self, values: &[ResponseEntry]) {
        let changes = self
            .tracker
            .as_mut()
            .map(|t| t.apply(values))
            .unwrap_or_default();
        for change in changes {
            self.publish_change(change).await;
        }
    }

    async fn publish_change(&self, change: Change) {
        let topic = self.topics.state(&change.device, &change.key);
        match change.payload {
            Some(payload) => self.mqtt.publish(topic, payload, true).await,
            None => self.mqtt.clear(topic).await,
        }
    }

    /// Validates, writes and reads back. Only gateway failures end the session.
    async fn command<G: Gateway>(
        &mut self,
        gateway: &mut G,
        device: &str,
        key: &str,
        payload: &str,
    ) -> Result<(), End> {
        let target = self
            .served
            .targets
            .get(&(device.to_owned(), key.to_owned()));
        let entries = match target.map(|t| t.encode(payload)) {
            Some(Ok(entries)) => entries,
            Some(Err(e)) => {
                self.refuse(device, key, payload, &e.to_string()).await;
                return Ok(());
            }
            None => {
                self.refuse(device, key, payload, "not writable").await;
                return Ok(());
            }
        };
        info!(device, key, payload, "writing");
        gateway
            .write(entries)
            .await
            .map_err(|e| End::Failed(e.to_string()))?;
        let read_back: Vec<ReadItem> = self
            .served
            .points
            .iter()
            .filter(|p| p.device == device && p.key == key)
            .map(|p| ReadItem {
                bus_address: p.source.0,
                telegrams: p.telegrams.clone(),
                service: p.source.1,
            })
            .collect();
        let values = gateway
            .pull(read_entries(&read_back, None))
            .await
            .map_err(|e| End::Failed(e.to_string()))?;
        self.apply(&values).await;
        Ok(())
    }

    async fn refuse(&self, device: &str, key: &str, payload: &str, error: &str) {
        warn!(device, key, payload, error, "write refused");
        let message = json!({ "device": device, "key": key, "payload": payload, "error": error });
        self.mqtt
            .publish(
                format!("{}/bridge/error", self.topics.prefix()),
                message.to_string(),
                false,
            )
            .await;
    }
}
