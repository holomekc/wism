//! One gateway session: request/response correlation, keep-alive, pushes, shutdown.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU16, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;
use tokio_util::codec::Framed;
use tracing::{debug, warn};
use wism_proto::ProtoError;
use wism_proto::bundle::{BundleKind, BundleRequest, BundleResponse, RequestEntry, ResponseEntry};
use wism_proto::ism_config::{self, IsmConfig};
use wism_proto::keep_alive;
use wism_proto::logon::{self, LogonResponse, LogonState};
use wism_proto::message_type::MessageType;
use wism_proto::system_config::{self, SystemConfig};

use crate::codec::{Frame, FrameCodec};

#[derive(Debug, Clone)]
pub struct SessionConfig {
    /// Session / gateway id echoed by the gateway (`sid`, `gw`).
    pub gateway_id: u32,
    /// Send a keep-alive when the gateway has been silent this long.
    pub keep_alive_after: Duration,
    /// Consider the connection dead after this much silence.
    pub silent_limit: Duration,
    /// Maximum time to wait for the answer to a request.
    pub response_timeout: Duration,
    /// Entries per telegram bundle, as in the official client.
    pub max_entries_per_bundle: usize,
    /// How long `close` waits for the gateway to confirm each removal, and then for it to close
    /// its side of the connection (gateways were seen to take almost 5 s for that).
    pub close_timeout: Duration,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            gateway_id: 1,
            keep_alive_after: Duration::from_secs(30),
            silent_limit: Duration::from_secs(240),
            response_timeout: Duration::from_secs(240),
            max_entries_per_bundle: 20,
            close_timeout: Duration::from_secs(10),
        }
    }
}

/// Unsolicited events of a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Values of a push subscription changed.
    Push(Vec<ResponseEntry>),
    /// Pushes were dropped because the event channel was full: pushed values may be stale
    /// until they are read again. Follows every dropped push.
    Overflow,
    /// The session ended; no further events follow.
    Closed(CloseReason),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloseReason {
    ClosedByClient,
    GatewaySilent,
    ResponseTimeout,
    ConnectionLost(String),
    ProtocolError(String),
    /// The session was dropped without [`Session::close`].
    Dropped,
}

#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("session closed: {0:?}")]
    Closed(CloseReason),
    #[error("no answer from the gateway in time")]
    Timeout,
    /// Shutdown was requested; the request stopped before its next bundle.
    #[error("stopped for shutdown")]
    Stopped,
    #[error("gateway refused logon: {0:?}")]
    LogonRefused(LogonState),
    #[error(transparent)]
    Proto(#[from] ProtoError),
}

/// What the reader hands to the waiting request.
enum Expect {
    Type(MessageType),
    Bundle(u32),
}

struct Pending {
    expect: Expect,
    reply: oneshot::Sender<Frame>,
}

/// A request sent to the gateway whose answer nobody has taken yet. It outlives a cancelled
/// caller, so the next request waits for the gateway to finish this one first.
struct InFlight {
    answer: oneshot::Receiver<Frame>,
    deadline: Instant,
}

enum Outgoing {
    Frame(Frame),
    /// Flush, shut down the write side (TLS `close_notify`) and confirm.
    Shutdown(oneshot::Sender<()>),
}

struct Shared {
    pending: Mutex<Option<Pending>>,
    push_bundles: Mutex<BTreeSet<u32>>,
    last_rx: Mutex<Instant>,
    closed: watch::Sender<Option<CloseReason>>,
    events: mpsc::Sender<Event>,
    /// Set once `close()` has sent our shutdown: the gateway closing its side is then the
    /// expected end, not a lost connection.
    closing: std::sync::atomic::AtomicBool,
}

impl Shared {
    fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        m.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Marks the session closed once; drops a waiting request and reports the reason.
    fn close(&self, reason: CloseReason) {
        let first = self.closed.send_if_modified(|state| {
            if state.is_none() {
                *state = Some(reason.clone());
                true
            } else {
                false
            }
        });
        if first {
            debug!(?reason, "gateway session closed");
            Self::lock(&self.pending).take();
            let _ = self.events.try_send(Event::Closed(reason));
        }
    }

    fn close_reason(&self) -> Option<CloseReason> {
        self.closed.borrow().clone()
    }
}

/// A connected gateway session. Requests are serialized: exactly one is in flight.
pub struct Session {
    shared: Arc<Shared>,
    outgoing: mpsc::Sender<Outgoing>,
    request_lock: tokio::sync::Mutex<()>,
    /// Only locked by the holder of `request_lock`.
    in_flight: tokio::sync::Mutex<Option<InFlight>>,
    next_bundle_id: AtomicU32,
    config: SessionConfig,
    stop: Option<watch::Receiver<bool>>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

impl Session {
    /// Starts a session on an established (TLS) stream.
    pub fn start<S>(stream: S, config: SessionConfig) -> (Self, mpsc::Receiver<Event>)
    where
        S: AsyncRead + AsyncWrite + Send + 'static,
    {
        let (events_tx, events_rx) = mpsc::channel(256);
        let shared = Arc::new(Shared {
            pending: Mutex::new(None),
            push_bundles: Mutex::new(BTreeSet::new()),
            last_rx: Mutex::new(Instant::now()),
            closed: watch::Sender::new(None),
            closing: std::sync::atomic::AtomicBool::new(false),
            events: events_tx,
        });
        let (outgoing, outgoing_rx) = mpsc::channel(16);
        let (sink, stream) = Framed::new(Box::pin(stream), FrameCodec).split();

        tokio::spawn(write_loop(sink, outgoing_rx, shared.clone()));
        tokio::spawn(read_loop(stream, shared.clone()));
        tokio::spawn(keep_alive_loop(
            outgoing.clone(),
            shared.clone(),
            config.clone(),
        ));

        let session = Self {
            shared,
            outgoing,
            request_lock: tokio::sync::Mutex::new(()),
            in_flight: tokio::sync::Mutex::new(None),
            next_bundle_id: AtomicU32::new(1000),
            config,
            stop: None,
        };
        (session, events_rx)
    }

    /// Long requests (many bundles) stop before their next bundle once `stop` turns true, so a
    /// shutdown can close the session cleanly within a few seconds. A bundle already sent is
    /// still awaited.
    pub fn stop_on(&mut self, stop: watch::Receiver<bool>) {
        self.stop = Some(stop);
    }

    /// Why the session ended, once it did. Unlike [`Event::Closed`] this cannot be missed when
    /// the event channel is full.
    pub fn closed(&self) -> watch::Receiver<Option<CloseReason>> {
        self.shared.closed.subscribe()
    }

    /// Logs on with the gateway password.
    ///
    /// # Cancel safety
    ///
    /// Cancel-safe: once the request is sent, the next request waits for its answer.
    pub async fn logon(&self, password: &str) -> Result<LogonResponse, SessionError> {
        let _guard = self.request_lock.lock().await;
        let frame = self
            .request(
                MessageType::LogonRequest,
                logon::request_xml(password),
                Expect::Type(MessageType::LogonResponse),
            )
            .await?;
        let response = logon::parse_response(&text(&frame))?;
        if !response.state.is_ok() {
            return Err(SessionError::LogonRefused(response.state));
        }
        Ok(response)
    }

    /// Reads the bus configuration.
    ///
    /// # Cancel safety
    ///
    /// Cancel-safe: once the request is sent, the next request waits for its answer.
    pub async fn system_config(&self) -> Result<SystemConfig, SessionError> {
        let _guard = self.request_lock.lock().await;
        let xml = system_config::request_xml(self.config.gateway_id);
        let frame = self
            .request(
                MessageType::SystemConfigRequest,
                xml,
                Expect::Type(MessageType::SystemConfigResponse),
            )
            .await?;
        Ok(system_config::parse_response(&text(&frame))?)
    }

    /// The gateway's own network settings (LAN MAC address).
    pub async fn ism_config(&self) -> Result<IsmConfig, SessionError> {
        let _guard = self.request_lock.lock().await;
        let xml = ism_config::request_xml(self.config.gateway_id);
        let frame = self
            .request(
                MessageType::IsmConfigRequest,
                xml,
                Expect::Type(MessageType::IsmConfigResponse),
            )
            .await?;
        Ok(ism_config::parse_response(&text(&frame))?)
    }

    /// Reads values once.
    ///
    /// # Cancel safety
    ///
    /// Cancel-safe: a bundle already sent is answered before the next request goes out;
    /// the remaining bundles are not sent.
    pub async fn pull(
        &self,
        entries: Vec<RequestEntry>,
    ) -> Result<Vec<ResponseEntry>, SessionError> {
        self.bundles(BundleKind::Pull, entries).await
    }

    /// Subscribes to changes; returns the current values. Changes arrive as [`Event::Push`].
    ///
    /// # Cancel safety
    ///
    /// Cancel-safe: a bundle already sent is answered before the next request goes out and
    /// is removed by [`Session::close`]; bundles not yet sent are neither subscribed nor removed.
    pub async fn subscribe(
        &self,
        entries: Vec<RequestEntry>,
    ) -> Result<Vec<ResponseEntry>, SessionError> {
        self.bundles(BundleKind::Push, entries).await
    }

    /// Writes values; returns the gateway's acknowledgements.
    ///
    /// # Cancel safety
    ///
    /// Cancel-safe for the session: a bundle already sent is answered before the next request
    /// goes out; the remaining bundles are not sent. Whether the values were written is then
    /// unknown until they are read back.
    pub async fn write(
        &self,
        entries: Vec<RequestEntry>,
    ) -> Result<Vec<ResponseEntry>, SessionError> {
        self.bundles(BundleKind::Write, entries).await
    }

    /// Removes all push subscriptions, then closes the connection cleanly.
    /// Subscriptions are kept if the gateway does not answer a cancelled earlier request within
    /// the close timeout.
    ///
    /// # Cancel safety
    ///
    /// Not cancel-safe: cancelled, the session stays open with some subscriptions possibly
    /// left. Call `close` again, or drop the session, which closes the connection without
    /// removing subscriptions.
    pub async fn close(&self) -> Result<(), SessionError> {
        let _guard = self.request_lock.lock().await;
        let mut in_flight = self.in_flight.lock().await;
        // No removal may be sent while the gateway still works on a cancelled request.
        let settled = in_flight.is_none()
            || matches!(
                tokio::time::timeout(self.config.close_timeout, self.await_answer(&mut in_flight))
                    .await,
                Ok(Ok(_))
            );
        let bundles: Vec<u32> = if settled {
            Shared::lock(&self.shared.push_bundles)
                .iter()
                .copied()
                .collect()
        } else if self.shared.close_reason().is_some() {
            Vec::new()
        } else {
            warn!("gateway still busy with a cancelled request; push subscriptions not removed");
            Vec::new()
        };
        for id in bundles {
            let req = BundleRequest {
                id,
                gateway: self.config.gateway_id.to_string(),
                abort_on_error: false,
                kind: BundleKind::Remove,
                entries: Vec::new(),
            };
            let removal = self.send_and_await(
                &mut in_flight,
                MessageType::BundleRequest,
                req.to_xml()?,
                Expect::Bundle(id),
                self.config.close_timeout,
                || {},
            );
            if let Err(e) = removal.await {
                warn!(bundle = id, error = %e, "push subscription not confirmed as removed");
            }
            Shared::lock(&self.shared.push_bundles).remove(&id);
        }
        // Send close_notify and FIN, then wait (bounded) until the gateway has closed its side
        // too. Dropping the socket earlier would answer the gateway's close_notify with a
        // reset, and a reconnect right after close() could reach a gateway that is still
        // tearing down this connection.
        let deadline = tokio::time::Instant::now() + self.config.close_timeout;
        self.shared
            .closing
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let mut closed = self.shared.closed.subscribe();
        let (ack, done) = oneshot::channel();
        if self.outgoing.send(Outgoing::Shutdown(ack)).await.is_ok() {
            let _ = tokio::time::timeout_at(deadline, done).await;
            let _ = tokio::time::timeout_at(deadline, closed.wait_for(Option::is_some)).await;
        }
        self.shared.close(CloseReason::ClosedByClient);
        Ok(())
    }

    async fn bundles(
        &self,
        kind: BundleKind,
        entries: Vec<RequestEntry>,
    ) -> Result<Vec<ResponseEntry>, SessionError> {
        let _guard = self.request_lock.lock().await;
        let mut results = Vec::with_capacity(entries.len());
        for chunk in entries.chunks(self.config.max_entries_per_bundle.max(1)) {
            if self.stop.as_ref().is_some_and(|s| *s.borrow()) {
                return Err(SessionError::Stopped);
            }
            let id = self.next_bundle_id.fetch_add(1, Ordering::Relaxed);
            let req = BundleRequest {
                id,
                gateway: self.config.gateway_id.to_string(),
                abort_on_error: false,
                kind,
                entries: chunk.to_vec(),
            };
            let xml = req.to_xml()?;
            let mut in_flight = self.in_flight.lock().await;
            // Only a subscription actually sent is removed by `close`.
            let subscribed = || {
                if kind == BundleKind::Push {
                    Shared::lock(&self.shared.push_bundles).insert(id);
                }
            };
            let frame = self
                .send_and_await(
                    &mut in_flight,
                    MessageType::BundleRequest,
                    xml,
                    Expect::Bundle(id),
                    self.config.response_timeout,
                    subscribed,
                )
                .await?;
            results.extend(BundleResponse::parse(&text(&frame))?.entries);
        }
        Ok(results)
    }

    async fn request(
        &self,
        ty: MessageType,
        xml: String,
        expect: Expect,
    ) -> Result<Frame, SessionError> {
        let mut in_flight = self.in_flight.lock().await;
        self.send_and_await(
            &mut in_flight,
            ty,
            xml,
            expect,
            self.config.response_timeout,
            || {},
        )
        .await
    }

    /// Sends one request once the gateway has answered the previous one, and awaits its
    /// answer. Cancelled after sending, the request stays in `in_flight` for the next caller.
    /// `on_sent` runs once the request is queued for sending.
    async fn send_and_await(
        &self,
        in_flight: &mut Option<InFlight>,
        ty: MessageType,
        xml: String,
        expect: Expect,
        timeout: Duration,
        on_sent: impl FnOnce(),
    ) -> Result<Frame, SessionError> {
        if in_flight.is_some() {
            debug!("waiting for the answer to a cancelled request");
            self.await_answer(in_flight).await?;
        }
        let permit = self
            .outgoing
            .reserve()
            .await
            .map_err(|_| self.closed_error())?;
        let (reply, answer) = oneshot::channel();
        *Shared::lock(&self.shared.pending) = Some(Pending { expect, reply });
        // Checked after setting `pending`: a close either sees and drops it, or is seen here.
        if let Some(reason) = self.shared.close_reason() {
            Shared::lock(&self.shared.pending).take();
            return Err(SessionError::Closed(reason));
        }
        on_sent();
        permit.send(Outgoing::Frame(Frame {
            msg_type: ty.into(),
            payload: xml.into_bytes(),
        }));
        *in_flight = Some(InFlight {
            answer,
            deadline: Instant::now() + timeout,
        });
        self.await_answer(in_flight).await
    }

    /// Awaits the answer to the request in flight until its deadline; a missing answer ends
    /// the session. Cancelled, the request stays in flight.
    async fn await_answer(&self, in_flight: &mut Option<InFlight>) -> Result<Frame, SessionError> {
        let Some(request) = in_flight.as_mut() else {
            return Err(self.closed_error());
        };
        let answer = tokio::time::timeout_at(request.deadline, &mut request.answer).await;
        *in_flight = None;
        match answer {
            Ok(Ok(frame)) => Ok(frame),
            Ok(Err(_)) => Err(self.closed_error()),
            Err(_) => {
                self.shared.close(CloseReason::ResponseTimeout);
                Err(SessionError::Timeout)
            }
        }
    }

    fn closed_error(&self) -> SessionError {
        SessionError::Closed(
            self.shared
                .close_reason()
                .unwrap_or_else(|| CloseReason::ConnectionLost("writer stopped".into())),
        )
    }
}

/// A session dropped without [`Session::close`] (an aborted task, a cancelled caller, a panic)
/// still ends its connection: all session tasks stop, so the gateway's only LAN slot is not kept
/// busy by keep-alives. `close_notify` and FIN are sent only while the runtime keeps running
/// (not when the session is dropped by a runtime shutting down). Push subscriptions are not
/// removed.
impl Drop for Session {
    fn drop(&mut self) {
        if self.shared.close_reason().is_none() {
            warn!("gateway session dropped without close; closing the connection");
            self.shared.close(CloseReason::Dropped);
        }
    }
}

fn text(frame: &Frame) -> String {
    String::from_utf8_lossy(&frame.payload)
        .trim_start_matches('\u{feff}')
        .to_owned()
}

type Sink<S> = futures::stream::SplitSink<Framed<std::pin::Pin<Box<S>>, FrameCodec>, Frame>;
type Stream<S> = futures::stream::SplitStream<Framed<std::pin::Pin<Box<S>>, FrameCodec>>;

async fn write_loop<S>(
    mut sink: Sink<S>,
    mut outgoing: mpsc::Receiver<Outgoing>,
    shared: Arc<Shared>,
) where
    S: AsyncRead + AsyncWrite,
{
    let mut closed = shared.closed.subscribe();
    loop {
        let next = tokio::select! {
            next = outgoing.recv() => next,
            _ = closed.wait_for(Option::is_some) => None,
        };
        match next {
            Some(Outgoing::Frame(frame)) => {
                if let Err(e) = sink.send(frame).await {
                    shared.close(CloseReason::ConnectionLost(e.to_string()));
                    break;
                }
            }
            Some(Outgoing::Shutdown(ack)) => {
                let _ = sink.close().await;
                let _ = ack.send(());
                break;
            }
            None => {
                let _ = sink.close().await;
                break;
            }
        }
    }
}

async fn read_loop<S>(mut stream: Stream<S>, shared: Arc<Shared>)
where
    S: AsyncRead + AsyncWrite,
{
    let mut closed = shared.closed.subscribe();
    let mut dropped = DroppedPushes::default();
    loop {
        let item = tokio::select! {
            item = stream.next() => item,
            _ = closed.wait_for(Option::is_some) => return,
        };
        let frame = match item {
            Some(Ok(frame)) => frame,
            // After our shutdown, the gateway closing its side (cleanly or not) ends the
            // session as intended.
            Some(Err(_)) | None if shared.closing.load(std::sync::atomic::Ordering::SeqCst) => {
                return shared.close(CloseReason::ClosedByClient);
            }
            Some(Err(e)) => return shared.close(CloseReason::ProtocolError(e.to_string())),
            None => return shared.close(CloseReason::ConnectionLost("closed by gateway".into())),
        };
        *Shared::lock(&shared.last_rx) = Instant::now();
        route(frame, &shared, &mut dropped);
    }
}

fn route(frame: Frame, shared: &Shared, dropped: &mut DroppedPushes) {
    let Ok(ty) = MessageType::try_from(frame.msg_type) else {
        debug!(msg_type = frame.msg_type, "ignoring unknown message type");
        return;
    };
    if ty == MessageType::KeepAlive {
        return;
    }
    let bundle = (ty == MessageType::BundleResponse).then(|| BundleResponse::parse(&text(&frame)));
    let bundle_id = match &bundle {
        Some(Ok(b)) => Some(b.id),
        _ => None,
    };
    {
        let mut pending = Shared::lock(&shared.pending);
        let matches = match pending.as_ref().map(|p| &p.expect) {
            Some(Expect::Type(t)) => *t == ty,
            Some(Expect::Bundle(id)) => bundle_id == Some(*id),
            None => false,
        };
        if matches {
            if let Some(p) = pending.take() {
                let _ = p.reply.send(frame);
            }
            return;
        }
    }
    match bundle {
        Some(Ok(b)) if Shared::lock(&shared.push_bundles).contains(&b.id) => {
            deliver_push(shared, b.entries, dropped);
        }
        Some(Err(e)) => warn!(error = %e, "unreadable bundle response"),
        _ => debug!(?ty, "ignoring unexpected message"),
    }
}

/// Pushes dropped since the last warning about them.
#[derive(Default)]
struct DroppedPushes {
    count: u64,
    last_warning: Option<Instant>,
}

/// How often dropped pushes are reported in the log.
const DROPPED_PUSH_WARNING_INTERVAL: Duration = Duration::from_secs(60);

/// Hands a push to the consumer without waiting: a waiting reader would stop reading the
/// answer to the request in flight. Pushes leave the last free slot to [`Event::Overflow`], so
/// a full channel always ends with an unread `Overflow` that follows every dropped push.
fn deliver_push(shared: &Shared, entries: Vec<ResponseEntry>, dropped: &mut DroppedPushes) {
    if shared.events.is_closed()
        || shared.events.capacity() > 1 && shared.events.try_send(Event::Push(entries)).is_ok()
    {
        return;
    }
    let _ = shared.events.try_send(Event::Overflow);
    dropped.count += 1;
    if dropped
        .last_warning
        .is_none_or(|at| at.elapsed() >= DROPPED_PUSH_WARNING_INTERVAL)
    {
        warn!(
            dropped = dropped.count,
            "event channel full; pushes dropped until the consumer catches up"
        );
        dropped.count = 0;
        dropped.last_warning = Some(Instant::now());
    }
}

async fn keep_alive_loop(
    outgoing: mpsc::Sender<Outgoing>,
    shared: Arc<Shared>,
    config: SessionConfig,
) {
    let counter = AtomicU16::new(0);
    let mut closed = shared.closed.subscribe();
    let mut ticker = tokio::time::interval_at(
        Instant::now() + config.keep_alive_after,
        config.keep_alive_after,
    );
    loop {
        tokio::select! {
            _ = ticker.tick() => {}
            _ = closed.wait_for(Option::is_some) => return,
        }
        let silence = Shared::lock(&shared.last_rx).elapsed();
        if silence >= config.silent_limit {
            return shared.close(CloseReason::GatewaySilent);
        }
        if silence >= config.keep_alive_after {
            let frame = keep_alive::frame(counter.fetch_add(1, Ordering::Relaxed));
            if outgoing.send(Outgoing::Frame(frame)).await.is_err() {
                return;
            }
        }
    }
}
