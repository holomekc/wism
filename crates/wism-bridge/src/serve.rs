//! Serving one gateway session: announcement, availability, values, pushes and writes.
//!
//! The session engine ([`serve`]) knows nothing about MQTT or Home Assistant. It reports what
//! happens as [`SessionEvent`]s to a [`Sink`] and takes [`Input`]s (writes and resyncs) from a
//! channel. The MQTT bridge renders the events as topics; the Python bindings hand them to
//! Home Assistant.

use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot, watch};
use tracing::{info, warn};
use wism_gateway::plan::{ReadItem, read_entries, sampled_entries};
use wism_gateway::session::{CloseReason, Event};
use wism_proto::bundle::{EntryState, RequestEntry, ResponseEntry};

use crate::command::Target;
use crate::entities::{Device, Entity};
use crate::sampling::{HIGH_LOAD, Overrides, Sampling, SamplingClass, bus_load};
use crate::supervise::ConnectError;
use crate::values::{Change, Point, State, ValueTracker};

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

/// Where a session reports to. Failures are handled (logged, retried) by the sink; the
/// session never waits for a consumer to recover.
pub trait Sink: Send + Sync {
    fn emit(&self, event: SessionEvent) -> impl Future<Output = ()> + Send;
}

/// What a session reports, in the order it happens.
#[derive(Debug, Clone, PartialEq)]
pub enum SessionEvent {
    /// The devices and entities served (again after [`Input::Resync`]). Always followed by
    /// [`SessionEvent::Online`]. Every session announces its own `Served`; a resync announces
    /// the same `Arc` again, so `Arc::ptr_eq` tells a new detection from a repetition.
    Announce(Arc<Served>),
    /// Connected and serving.
    Online,
    /// The first values of the session are read and subscribed (each reported by
    /// [`SessionEvent::Changed`] before); once per session, after [`SessionEvent::Online`].
    Ready,
    /// Values that changed (or, after a resync, all known values).
    Changed(Vec<Change>),
    /// A write that was not done or not accepted.
    Refused(Refused),
    /// The session ended; the gateway connection is closed already.
    Offline,
    /// Connecting failed (no session); the next attempt follows after `retry_in`.
    ConnectFailed {
        error: ConnectError,
        retry_in: Duration,
    },
}

/// A write that was refused, with the payload as it was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub device: String,
    pub key: String,
    pub payload: String,
    pub error: WriteError,
}

/// Why a write failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WriteError {
    /// Not sent: the WOLF data does not allow the value (read-only, range, step, option).
    #[error("{0}")]
    Invalid(String),
    /// Not sent: no writable value of that name.
    #[error("not writable")]
    NotWritable,
    /// Not sent: asked while the session was still reading the first values.
    #[error("gateway was still starting")]
    Starting,
    /// Not sent: no session was running.
    #[error("gateway offline")]
    Offline,
    /// Sent, but the gateway did not acknowledge every telegram.
    #[error("write failed: {0}")]
    Rejected(String),
    /// The session failed while writing or reading back; whether the value was written is
    /// unknown. Only reported to the command's reply, the session ends anyway.
    #[error("gateway session failed: {0}")]
    Failed(String),
}

/// The answer to a [`Command`]: the value read back after writing (`None`: the device has no
/// value or it could not be decoded), or why it was not written.
pub type Reply = Result<Option<State>, WriteError>;

/// A write request. `payload` is a number, an option key or text, or `on`/`off`, validated
/// against the WOLF data before anything is sent.
#[derive(Debug)]
pub struct Command {
    pub device: String,
    pub key: String,
    pub payload: String,
    /// Answered once the write is done or refused. A dropped sender means the command was
    /// never handled (the session ended first); it is never written later.
    pub reply: Option<oneshot::Sender<Reply>>,
}

impl Command {
    /// A command without reply (refusals are still reported to the sink).
    pub fn new(
        device: impl Into<String>,
        key: impl Into<String>,
        payload: impl Into<String>,
    ) -> Self {
        Self {
            device: device.into(),
            key: key.into(),
            payload: payload.into(),
            reply: None,
        }
    }

    /// A command whose outcome arrives on the returned receiver.
    pub fn with_reply(
        device: impl Into<String>,
        key: impl Into<String>,
        payload: impl Into<String>,
    ) -> (Self, oneshot::Receiver<Reply>) {
        let (tx, rx) = oneshot::channel();
        let mut command = Self::new(device, key, payload);
        command.reply = Some(tx);
        (command, rx)
    }

    pub(crate) fn answer(&mut self, reply: Reply) {
        if let Some(tx) = self.reply.take() {
            // The asker may have stopped waiting; the write happened or not regardless.
            let _ = tx.send(reply);
        }
    }
}

/// What a session takes from outside.
#[derive(Debug)]
pub enum Input {
    Command(Command),
    /// Announce everything again (devices, availability, all known values), e.g. after the
    /// MQTT broker restarted.
    Resync,
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct GatewayError(pub String);

/// Everything served for one detected installation.
#[derive(Debug, Clone, PartialEq)]
pub struct Served {
    pub devices: Vec<ServedDevice>,
    /// Every served value, with its sampling class.
    pub points: Vec<Point>,
    /// Writable values by (device, key).
    pub targets: HashMap<(String, String), Target>,
    /// Facts about the gateway and the data (published to `bridge/info` by MQTT).
    pub info: serde_json::Value,
    /// Why the detection may have missed devices or parameters; empty when it is complete.
    /// What is missing from an incomplete detection must not be taken as gone.
    pub gaps: Vec<DetectionGap>,
    /// Detection reads the gateway refused (`ER`). Usually values a device does not have, but
    /// the official client treats `ER` like busy: a refusal that comes and goes changes what is
    /// detected, so consumers compare this set between detections.
    pub refused_reads: BTreeSet<ReadAddress>,
}

impl Served {
    /// What to read for the values of a sampling class.
    pub fn reads(&self, class: SamplingClass) -> Vec<ReadItem> {
        self.points
            .iter()
            .filter(|p| p.sampling == class)
            .map(Point::read_item)
            .collect()
    }

    /// Number of values per sampling class, fastest first.
    pub fn counts(&self) -> [usize; 3] {
        SamplingClass::ALL.map(|class| self.points.iter().filter(|p| p.sampling == class).count())
    }

    /// Moves values to the class an override names. Returns the overridden values that are
    /// not served (`device/key`).
    pub fn override_sampling(&mut self, overrides: &Overrides) -> Vec<String> {
        let mut unknown = vec![];
        for ((device, key), class) in &overrides.0 {
            let mut found = false;
            for p in self
                .points
                .iter_mut()
                .filter(|p| p.device == *device && p.key == *key)
            {
                p.sampling = *class;
                found = true;
            }
            if !found {
                unknown.push(format!("{device}/{key}"));
            }
        }
        unknown
    }
}

/// A telegram read from a bus device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReadAddress {
    pub bus_address: u8,
    pub service: Option<u16>,
    pub infonumber: u16,
}

/// Something that makes a detection incomplete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectionGap {
    /// Bus or Modbus devices that were not recognised.
    SkippedDevices(usize),
    /// Reads the gateway answered without data (timeout, busy, an unknown state, OK without a
    /// value) or not at all; what they decide is unknown.
    UnansweredReads(usize),
    /// Neither the system configuration nor the logon tell the gateway firmware, which
    /// decides parameters.
    UnknownFirmware,
}

impl std::fmt::Display for DetectionGap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SkippedDevices(n) => write!(f, "{n} devices not recognised"),
            Self::UnansweredReads(n) => write!(f, "{n} reads not answered"),
            Self::UnknownFirmware => write!(f, "gateway firmware unknown"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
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

/// Serves one session until shutdown or until the gateway is lost; then closes the gateway
/// and reports [`SessionEvent::Offline`].
///
/// Safety rules: one gateway request at a time; writes asked while the first values are read
/// are refused, not written late; a write is acknowledged telegram by telegram and read back.
pub async fn serve<G: Gateway, S: Sink>(
    mut gateway: G,
    served: Served,
    sink: &S,
    inputs: &mut mpsc::Receiver<Input>,
    shutdown: &mut watch::Receiver<bool>,
    sampling: &Sampling,
) -> End {
    let mut served = served;
    for value in served.override_sampling(&sampling.overrides) {
        warn!(%value, "sampling override for a value that is not served; ignored");
    }
    let mut session = Serving {
        tracker: ValueTracker::new(served.points.clone()),
        served: Arc::new(served),
        sink,
    };
    let end = session.run(&mut gateway, inputs, shutdown, sampling).await;
    // Close first: a slow consumer must not eat the time the gateway needs for a clean close.
    gateway.close().await;
    sink.emit(SessionEvent::Offline).await;
    info!(?end, "session ended");
    end
}

struct Serving<'a, S> {
    served: Arc<Served>,
    sink: &'a S,
    tracker: ValueTracker,
}

impl<S: Sink> Serving<'_, S> {
    async fn run<G: Gateway>(
        &mut self,
        gateway: &mut G,
        inputs: &mut mpsc::Receiver<Input>,
        shutdown: &mut watch::Receiver<bool>,
        sampling: &Sampling,
    ) -> End {
        self.announce().await;
        let failed = |e: GatewayError, shutdown: &watch::Receiver<bool>| {
            if *shutdown.borrow() {
                End::Shutdown
            } else {
                End::Failed(e.to_string())
            }
        };
        // Everything is subscribed; the subscription answers with the current values. A
        // telegram that several classes need is sampled with the fastest.
        let reads =
            SamplingClass::ALL.map(|class| (self.served.reads(class), sampling.secs(class)));
        let classes: Vec<(&[ReadItem], u16)> = reads
            .iter()
            .map(|(items, secs)| (items.as_slice(), *secs))
            .collect();
        let subscription = sampled_entries(&classes);
        log_load(&self.served, sampling, &subscription);
        if !subscription.is_empty() {
            match gateway.subscribe(subscription).await {
                Ok(values) => self.apply(&values).await,
                Err(e) => return failed(e, shutdown),
            }
        }

        self.sink.emit(SessionEvent::Ready).await;

        // The first reads can take a minute; what was asked meanwhile is not written late.
        while let Ok(input) = inputs.try_recv() {
            match input {
                Input::Resync => self.resync().await,
                Input::Command(mut command) => {
                    self.refuse(&mut command, WriteError::Starting).await;
                }
            }
        }

        loop {
            tokio::select! {
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() {
                        return End::Shutdown;
                    }
                }
                event = gateway.next_event() => match event {
                    Some(Event::Push(values)) => self.apply(&values).await,
                    // Pushes were dropped: read the subscribed values again.
                    Some(Event::Overflow) => {
                        let all: Vec<ReadItem> =
                            self.served.points.iter().map(Point::read_item).collect();
                        match gateway.pull(read_entries(&all, None)).await {
                            Ok(values) => self.apply(&values).await,
                            Err(e) => return failed(e, shutdown),
                        }
                    }
                    Some(Event::Closed(reason)) => return End::Gateway(reason),
                    None => return End::Failed("gateway events ended".into()),
                },
                input = inputs.recv() => match input {
                    Some(Input::Resync) => self.resync().await,
                    Some(Input::Command(mut command)) => {
                        if let Err(end) = self.command(gateway, &mut command).await {
                            return end;
                        }
                    }
                    None => return End::Shutdown,
                },
            }
        }
    }

    /// Devices and availability.
    async fn announce(&self) {
        self.sink
            .emit(SessionEvent::Announce(self.served.clone()))
            .await;
        self.sink.emit(SessionEvent::Online).await;
    }

    async fn resync(&self) {
        self.announce().await;
        let current: Vec<Change> = self.tracker.current().collect();
        if !current.is_empty() {
            self.sink.emit(SessionEvent::Changed(current)).await;
        }
    }

    async fn apply(&mut self, values: &[ResponseEntry]) {
        let changes = self.tracker.apply(values);
        if !changes.is_empty() {
            self.sink.emit(SessionEvent::Changed(changes)).await;
        }
    }

    /// Validates, writes and reads back. Only gateway failures end the session.
    async fn command<G: Gateway>(
        &mut self,
        gateway: &mut G,
        command: &mut Command,
    ) -> Result<(), End> {
        let target = self
            .served
            .targets
            .get(&(command.device.clone(), command.key.clone()));
        let entries = match target.map(|t| t.encode(&command.payload)) {
            Some(Ok(entries)) => entries,
            Some(Err(e)) => {
                self.refuse(command, WriteError::Invalid(e.to_string()))
                    .await;
                return Ok(());
            }
            None => {
                self.refuse(command, WriteError::NotWritable).await;
                return Ok(());
            }
        };
        let (device, key) = (command.device.clone(), command.key.clone());
        info!(%device, %key, payload = %command.payload, "writing");
        let written: Vec<u16> = entries
            .iter()
            .filter_map(|e| match e {
                RequestEntry::Write { infonumber, .. } => Some(*infonumber),
                RequestEntry::Read { .. } => None,
            })
            .collect();
        let acks = match gateway.write(entries).await {
            Ok(acks) => acks,
            Err(e) => return Err(fail(command, &e)),
        };
        // Every written telegram needs an OK acknowledgement, as in the official client.
        let problems: Vec<String> = written
            .iter()
            .filter_map(|n| match acks.iter().find(|a| a.infonumber == *n) {
                Some(a) if a.state == EntryState::Ok => None,
                Some(a) => Some(format!("{n}: rejected ({:?})", a.state)),
                None => Some(format!("{n}: not acknowledged")),
            })
            .collect();
        let rejected = (!problems.is_empty()).then(|| WriteError::Rejected(problems.join(", ")));
        if let Some(error) = &rejected {
            self.report(command, error.clone()).await;
        }
        let read_back: Vec<ReadItem> = self
            .served
            .points
            .iter()
            .filter(|p| p.device == device && p.key == key)
            .map(Point::read_item)
            .collect();
        let values = match gateway.pull(read_entries(&read_back, None)).await {
            Ok(values) => values,
            Err(e) => return Err(fail(command, &e)),
        };
        self.apply(&values).await;
        command.answer(match rejected {
            Some(error) => Err(error),
            None => Ok(self.tracker.state(&device, &key).flatten()),
        });
        Ok(())
    }

    /// Reports a command that was not written and answers it.
    async fn refuse(&self, command: &mut Command, error: WriteError) {
        self.report(command, error.clone()).await;
        command.answer(Err(error));
    }

    async fn report(&self, command: &Command, error: WriteError) {
        report(self.sink, command, error).await;
    }
}

/// Logs the values per class and the bus load of the subscription.
fn log_load(served: &Served, sampling: &Sampling, subscription: &[RequestEntry]) {
    let [fast, measured, slow] = served.counts();
    let load = bus_load(subscription);
    info!(
        "sampling: {fast} fast @{} s, {measured} measured @{} s, {slow} slow @{} s ≈ {load:.1} reads/s",
        sampling.fast_secs, sampling.measured_secs, sampling.slow_secs
    );
    if load > HIGH_LOAD {
        warn!(
            "sampling loads the eBus with {load:.1} reads/s (it manages about 6): values arrive \
             late; sample less often"
        );
    }
}

/// The session failed during a write: answer the command, end the session.
fn fail(command: &mut Command, e: &GatewayError) -> End {
    command.answer(Err(WriteError::Failed(e.to_string())));
    End::Failed(e.to_string())
}

/// Reports a refused command to the sink.
pub(crate) async fn report<S: Sink>(sink: &S, command: &Command, error: WriteError) {
    warn!(
        device = %command.device,
        key = %command.key,
        payload = %command.payload,
        %error,
        "write refused"
    );
    sink.emit(SessionEvent::Refused(Refused {
        device: command.device.clone(),
        key: command.key.clone(),
        payload: command.payload.clone(),
        error,
    }))
    .await;
}
