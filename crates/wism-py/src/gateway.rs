//! `Gateway`: one gateway session, owned by Rust and driven from asyncio.
//!
//! Cancellation rule (see `docs/ha-integration.md`): gateway work always runs in a tokio task
//! that owns the session; Python only awaits answers from it. A cancelled await stops the
//! waiting, never the session, because dropping a session mid-request can lock a gateway.
//! Closing is explicit (`close`) and bounded; a `Gateway` that is dropped closes its session
//! as well. The per-host lease is held by that task and released only after the session is
//! closed.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pyo3::exceptions::PyStopAsyncIteration;
use pyo3::prelude::*;
use pyo3_async_runtimes::tokio::{future_into_py, get_runtime};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Notify, mpsc, oneshot, watch};
use wism_bridge::connect::{LoggedOn, PlanOptions, SessionGateway, log_on, plan_detected};
use wism_bridge::guard::{HostGuard, HostLease};
use wism_bridge::sampling::{Overrides, Sampling};
use wism_bridge::serve::{Command, Gateway as _, Input, Served, SessionEvent, Sink, WriteError};
use wism_bridge::supervise::{ConnectError, Connector, supervise};
use wism_bridge::values;
use wism_gateway::backoff::Outcome;
use wism_gateway::tls::{self, ClientIdentity, SERVER_NAME, TlsConfig};
use wism_model::catalog::Catalog as CatalogData;
use wism_proto::logon::LogonState;

use crate::catalog::Catalog;
use crate::errors::Error;
use crate::installation::{Change, Installation, PyState};
use crate::testing;

/// A connected gateway session.
#[pyclass(frozen, module = "wism")]
pub struct Gateway {
    handle: Handle,
    info: GatewayInfo,
}

impl std::fmt::Debug for Gateway {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gateway")
            .field("info", &self.info)
            .finish_non_exhaustive()
    }
}

/// What the gateway reports about itself.
#[pyclass(frozen, module = "wism")]
#[derive(Debug, Clone)]
pub struct GatewayInfo {
    /// Stable per gateway, never the address: a hash of its serial number (else of its MAC
    /// address).
    #[pyo3(get)]
    identity: String,
    /// Every id the gateway can be recognized by (serial number and MAC address, hashed),
    /// `identity` first.
    #[pyo3(get)]
    identities: Vec<String>,
    /// Gateway type, e.g. `ISM7` or `Link`.
    #[pyo3(get, name = "type")]
    gateway_type: String,
    #[pyo3(get)]
    firmware: Option<String>,
}

#[pymethods]
impl GatewayInfo {
    fn __repr__(&self) -> String {
        format!(
            "GatewayInfo(type={:?}, firmware={:?})",
            self.gateway_type, self.firmware
        )
    }
}

/// The state of the gateway connection: online, or why the last attempt failed and when
/// the next one follows.
#[pyclass(frozen, module = "wism")]
#[derive(Debug, Clone)]
pub struct Connection {
    /// A session serves values (after its first read).
    #[pyo3(get)]
    online: bool,
    /// Why the last attempt failed: `unreachable`, `tls`, `logon_refused` or `failed`; None
    /// while online and until an attempt fails.
    #[pyo3(get)]
    reason: Option<String>,
    /// The error of the last failed attempt.
    #[pyo3(get)]
    error: Option<String>,
    /// When the next attempt follows, in seconds since the epoch (as `time.time()`).
    #[pyo3(get)]
    next_attempt: Option<f64>,
}

impl Connection {
    fn new(online: bool, failure: Option<&Failure>) -> Self {
        let Some(failure) = failure.filter(|_| !online) else {
            return Self {
                online,
                reason: None,
                error: None,
                next_attempt: None,
            };
        };
        let reason = match failure.error {
            ConnectError::Unreachable(_) => "unreachable",
            ConnectError::Tls(_) => "tls",
            ConnectError::LogonRefused(_) => "logon_refused",
            ConnectError::Failed(_) => "failed",
        };
        Self {
            online,
            reason: Some(reason.to_owned()),
            error: Some(failure.error.to_string()),
            next_attempt: failure
                .next_attempt
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|t| t.as_secs_f64()),
        }
    }
}

#[pymethods]
impl Connection {
    fn __repr__(&self) -> String {
        format!(
            "Connection(online={}, reason={:?})",
            if self.online { "True" } else { "False" },
            self.reason
        )
    }
}

#[pymethods]
impl Gateway {
    /// Connects (TCP, TLS with the built-in client certificate unless `cert` is given), logs
    /// on and reads the system configuration, all within `timeout` seconds. Waits for an
    /// earlier connection to the same gateway in this process to close first. The gateway
    /// certificate is verified against the WOLF root built into wism unless
    /// `verify_certificate` is false.
    #[staticmethod]
    #[pyo3(signature = (host, password, *, port = 9092, timeout = 30.0, cert = None, cert_password = None, verify_certificate = true))]
    #[expect(
        clippy::too_many_arguments,
        reason = "keyword arguments of the Python API"
    )]
    fn connect(
        py: Python<'_>,
        host: String,
        password: String,
        port: u16,
        timeout: f64,
        cert: Option<Vec<u8>>,
        cert_password: Option<String>,
        verify_certificate: bool,
    ) -> PyResult<Bound<'_, PyAny>> {
        let timeout = seconds(timeout, "timeout")?;
        let (dialer, guard) = match testing::route(&host, port) {
            Some(route) => (Dialer::Fake(route.fake), Guard::Own(route.guard)),
            None => (
                Dialer::Tls {
                    host: host.clone(),
                    port,
                    tls: tls_config(cert, cert_password, verify_certificate)?,
                },
                Guard::Global,
            ),
        };
        let target = Target {
            host,
            port,
            password,
            dialer,
            guard,
        };
        let (reply, answer) = oneshot::channel();
        // The task answers within `timeout` and finishes a late attempt on its own.
        get_runtime().spawn(connect_and_serve(target, timeout, reply));
        future_into_py(py, async move {
            match answer.await {
                Ok(Ok((handle, info))) => Ok(Gateway { handle, info }),
                Ok(Err(e)) => Err(e.into()),
                Err(_) => Err(Error::Gateway("connecting failed unexpectedly".into()).into()),
            }
        })
    }

    #[getter]
    fn info(&self) -> GatewayInfo {
        self.info.clone()
    }

    /// True while a session serves values (after the first read); false while connecting,
    /// reconnecting and after close.
    #[getter]
    fn online(&self) -> bool {
        self.handle.shared.feed().online
    }

    /// Online, or why connecting fails and when the next attempt follows.
    #[getter]
    fn connection(&self) -> Connection {
        let feed = self.handle.shared.feed();
        Connection::new(feed.online, feed.failure.as_ref())
    }

    /// Detects the devices on the open session, with names in `language`; installer
    /// parameters only if `expert`. A catalog loaded with one language serves only that one
    /// (and German).
    #[pyo3(signature = (catalog, *, language, expert))]
    #[expect(clippy::needless_pass_by_value, reason = "pyo3 extracts the argument")]
    fn detect<'py>(
        &self,
        py: Python<'py>,
        catalog: PyRef<'py, Catalog>,
        language: String,
        expert: bool,
    ) -> PyResult<Bound<'py, PyAny>> {
        let catalog = catalog.inner.clone();
        if !catalog.loaded(&language) && catalog.languages().contains(&language.as_str()) {
            return Err(Error::Value(format!(
                "the catalog was loaded without the language {language:?}"
            ))
            .into());
        }
        let requests = self.handle.requests.clone();
        let id = self.handle.shared.id;
        future_into_py(py, async move {
            let (reply, answer) = oneshot::channel();
            let request = Request::Detect {
                catalog: catalog.clone(),
                language,
                expert,
                reply,
            };
            requests.send(request).await.map_err(|_| closed())?;
            let served = answer.await.map_err(|_| closed())??;
            Ok(Installation::new(served, id, catalog))
        })
    }

    /// Starts serving the installation `detect` returned: subscribes every value (the first
    /// read), reconnects. The gateway samples each value with the interval of its class
    /// (seconds, at least 10) and pushes what changed; `overrides` moves single values
    /// (`"device/key"`) to another class (`"fast"`, `"measured"`, `"slow"`). Returns once
    /// serving has begun; the values arrive through `changes()`.
    #[pyo3(signature = (
        installation,
        *,
        fast_sampling = 60,
        measured_sampling = 60,
        slow_sampling = 300,
        overrides = None,
    ))]
    #[expect(clippy::needless_pass_by_value, reason = "pyo3 extracts the argument")]
    fn start<'py>(
        &self,
        py: Python<'py>,
        installation: PyRef<'py, Installation>,
        fast_sampling: i64,
        measured_sampling: i64,
        slow_sampling: i64,
        overrides: Option<HashMap<String, String>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        if installation.gateway != self.handle.shared.id {
            return Err(Error::Value(
                "the installation was detected by another gateway session".into(),
            )
            .into());
        }
        let secs = |name: &str, secs: i64| {
            u16::try_from(secs).map_err(|_| {
                Error::Value(format!("{name} must be 10 to 65535 seconds, not {secs}"))
            })
        };
        let mut sampling = Sampling {
            fast_secs: secs("fast_sampling", fast_sampling)?,
            measured_secs: secs("measured_sampling", measured_sampling)?,
            slow_secs: secs("slow_sampling", slow_sampling)?,
            overrides: Overrides::default(),
        };
        sampling
            .validate()
            .map_err(|e| Error::Value(e.to_string()))?;
        for (value, class) in overrides.unwrap_or_default() {
            sampling
                .overrides
                .insert(&value, &class)
                .map_err(|e| Error::Value(e.to_string()))?;
        }
        let served = installation.served.clone();
        let requests = self.handle.requests.clone();
        future_into_py(py, async move {
            let (reply, answer) = oneshot::channel();
            let request = Request::Start {
                served,
                sampling,
                reply,
            };
            requests.send(request).await.map_err(|_| closed())?;
            answer.await.map_err(|_| closed())??;
            Ok(())
        })
    }

    /// Batches of changes: the whole first read as the first batch, then pushes, and a
    /// (possibly empty) batch whenever `online` flips or an attempt to connect fails. Ends
    /// after `close()`; raises
    /// `LogonRefused` (the password changed) or `GatewayError` (a different gateway answers)
    /// when supervision gives up. Consumed once.
    fn changes(&self) -> PyResult<ChangeStream> {
        if self
            .handle
            .shared
            .changes_taken
            .swap(true, Ordering::AcqRel)
        {
            return Err(Error::Usage("changes() can be consumed only once".into()).into());
        }
        Ok(ChangeStream {
            shared: self.handle.shared.clone(),
        })
    }

    /// Validates, writes and returns the state read back. `payload` is a number, an option
    /// key or text, or `on`/`off`. A write whose await is cancelled may still be carried out.
    #[pyo3(signature = (*, device, key, payload))]
    fn write<'py>(
        &self,
        py: Python<'py>,
        device: String,
        key: String,
        payload: String,
    ) -> PyResult<Bound<'py, PyAny>> {
        let inputs = self.handle.shared.inputs().clone();
        future_into_py(py, async move {
            let inputs =
                inputs.ok_or_else(|| Error::Gateway("the gateway is not serving".into()))?;
            let (command, reply) = Command::with_reply(device, key, payload);
            inputs
                .send(Input::Command(command))
                .await
                .map_err(|_| closed())?;
            match reply.await {
                Ok(Ok(state)) => Ok(PyState(state)),
                Ok(Err(e @ (WriteError::Invalid(_) | WriteError::NotWritable))) => {
                    Err(Error::Command(e.to_string()).into())
                }
                Ok(Err(e)) => Err(Error::Gateway(e.to_string()).into()),
                Err(_) => Err(Error::Gateway("the session ended before the write".into()).into()),
            }
        })
    }

    /// Removes the subscriptions and closes the session cleanly; waits at most `timeout`
    /// seconds for it (the close goes on in the background after that). Idempotent.
    #[pyo3(signature = (*, timeout = 10.0))]
    fn close<'py>(&self, py: Python<'py>, timeout: f64) -> PyResult<Bound<'py, PyAny>> {
        let timeout = seconds(timeout, "timeout")?;
        let shared = self.handle.shared.clone();
        shared.close();
        let mut done = shared.done.subscribe();
        future_into_py(py, async move {
            // Timing out is fine: the task finishes the close on its own.
            let _ = tokio::time::timeout(timeout, done.wait_for(|done| *done)).await;
            Ok(())
        })
    }

    fn __repr__(&self) -> String {
        format!(
            "Gateway(type={:?}, online={})",
            self.info.gateway_type,
            self.online()
        )
    }
}

/// The async iterator returned by `Gateway.changes()`.
#[pyclass(frozen, module = "wism")]
pub struct ChangeStream {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for ChangeStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChangeStream").finish_non_exhaustive()
    }
}

#[pymethods]
impl ChangeStream {
    fn __aiter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __anext__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let shared = self.shared.clone();
        future_into_py(py, async move {
            match shared.next_batch().await {
                Next::Batch(changes) => Ok(changes.into_iter().map(Change).collect::<Vec<_>>()),
                Next::Failed(e) => Err(e.into()),
                Next::End => Err(PyStopAsyncIteration::new_err(())),
            }
        })
    }
}

fn closed() -> Error {
    Error::Gateway("the gateway session is closed".into())
}

fn seconds(value: f64, name: &str) -> PyResult<Duration> {
    Duration::try_from_secs_f64(value)
        .map_err(|_| Error::Value(format!("{name} must be a non-negative number")).into())
}

fn tls_config(
    cert: Option<Vec<u8>>,
    cert_password: Option<String>,
    verify_certificate: bool,
) -> PyResult<TlsConfig> {
    let identity = match cert {
        Some(pkcs12_der) => ClientIdentity {
            pkcs12_der,
            password: cert_password.unwrap_or_default(),
        },
        None if cert_password.is_some() => {
            return Err(Error::Value(
                "cert_password needs cert: the built-in certificate has its own".into(),
            )
            .into());
        }
        None => ClientIdentity {
            pkcs12_der: wism_data::CLIENT_CERT.to_vec(),
            password: wism_data::CLIENT_CERT_PASSWORD.to_owned(),
        },
    };
    Ok(TlsConfig {
        identity,
        server_name: SERVER_NAME.to_owned(),
        trusted_root_pem: verify_certificate.then(|| wism_data::GATEWAY_ROOT.to_vec()),
    })
}

/// A stable id for the gateway that does not show its hardware id (serial number or MAC
/// address) in clear text: the first 96 bits of SHA-256 over it, hex. Not a secret: MAC
/// addresses are few enough to try them all.
fn identity(hardware_id: &str) -> String {
    let digest = openssl::sha::sha256(format!("wism-gateway:{hardware_id}").as_bytes());
    digest[..12].iter().fold(String::new(), |mut hex, b| {
        let _ = write!(hex, "{b:02x}");
        hex
    })
}

/// What a gateway was identified by when `connect` reached it, hashed with [`identity`].
#[derive(Clone)]
struct Known {
    serial: Option<String>,
    /// Read at connect as well (best effort when there is a serial number), so a gateway stays
    /// recognizable when a firmware update adds a serial number.
    mac: Option<String>,
}

/// How a reconnect compares with [`Known`].
enum Sameness {
    Same,
    Different,
    /// Nothing to compare: the ids it was known by are gone.
    Unknown,
}

impl Known {
    /// The serial number and the MAC address; `None` if the gateway reports neither.
    async fn of(logged_on: &LoggedOn) -> Result<Option<Self>, ConnectError> {
        let serial = logged_on.serial_number().map(|s| identity(&s));
        let mac = match serial {
            // Only an extra id here: a gateway that cannot tell it is still identified.
            Some(_) => logged_on.mac_address().await.ok().flatten(),
            None => logged_on.mac_address().await?,
        }
        .map(|m| identity(&m));
        Ok((serial.is_some() || mac.is_some()).then_some(Self { serial, mac }))
    }

    /// `GatewayInfo.identity`: the serial number's, else the MAC address's.
    fn identity(&self) -> &str {
        self.serial
            .as_deref()
            .or(self.mac.as_deref())
            .unwrap_or_default()
    }

    /// `GatewayInfo.identities`: every id the gateway can be recognized by, preferred first.
    fn identities(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.serial.iter().chain(&self.mac).cloned().collect();
        ids.dedup();
        ids
    }

    /// Any id it was known by may match: a gateway known by its MAC address stays the same
    /// when a firmware update adds a serial number.
    async fn compare(&self, logged_on: &LoggedOn) -> Result<Sameness, ConnectError> {
        let serial = logged_on.serial_number().map(|s| identity(&s));
        if self.serial.is_some() && self.serial == serial {
            return Ok(Sameness::Same);
        }
        // Both report a serial number, and it differs.
        let serial_differs = self.serial.is_some() && serial.is_some();
        let mac = match &self.mac {
            Some(_) => logged_on.mac_address().await?.map(|m| identity(&m)),
            None => None,
        };
        Ok(match (&self.mac, mac) {
            (Some(known), Some(now)) if *known == now => Sameness::Same,
            (Some(_), Some(_)) => Sameness::Different,
            _ if serial_differs => Sameness::Different,
            _ => Sameness::Unknown,
        })
    }
}

fn gateway_info(logged_on: &LoggedOn, known: &Known) -> GatewayInfo {
    let system = logged_on.system.gateway.as_ref();
    GatewayInfo {
        identity: known.identity().to_owned(),
        identities: known.identities(),
        gateway_type: logged_on
            .logon
            .gateway_type
            .clone()
            .or_else(|| system.and_then(|g| g.gateway_type.clone()))
            .unwrap_or_else(|| "unknown".into()),
        firmware: logged_on
            .logon
            .software_version
            .clone()
            .or_else(|| system.and_then(|g| g.software_version.clone())),
    }
}

fn reason(state: &LogonState) -> String {
    match state {
        LogonState::Ok => "ok",
        LogonState::Pending => "pending",
        LogonState::Busy => "busy",
        LogonState::InvalidCredentials => "invalid_credentials",
        LogonState::Error => "error",
        LogonState::Other(other) => other,
    }
    .to_owned()
}

fn connect_error(e: ConnectError, retry_after: Option<Duration>) -> Error {
    match e {
        ConnectError::Unreachable(message) => Error::Unreachable {
            message,
            retry_after,
        },
        ConnectError::LogonRefused(state) => {
            let reason = reason(&state);
            Error::LogonRefused {
                message: format!("the gateway refused the logon: {reason}"),
                reason,
                retry_after,
            }
        }
        ConnectError::Tls(message) => Error::Tls {
            message,
            retry_after,
        },
        ConnectError::Failed(message) => Error::Gateway(message),
    }
}

// Reaching the gateway.

trait Stream: AsyncRead + AsyncWrite + Send {}
impl<T: AsyncRead + AsyncWrite + Send> Stream for T {}

/// TLS to a real gateway, or an in-memory connection to a `wism.testing.FakeGateway`.
#[derive(Clone)]
enum Dialer {
    Tls {
        host: String,
        port: u16,
        tls: TlsConfig,
    },
    Fake(wism_bridge::testing::FakeGateway),
}

enum DialError {
    Unreachable(String),
    Tls(String),
}

impl DialError {
    fn into_error(self, retry_after: Option<Duration>) -> Error {
        match self {
            Self::Unreachable(message) => Error::Unreachable {
                message,
                retry_after,
            },
            Self::Tls(message) => Error::Tls {
                message,
                retry_after,
            },
        }
    }
}

/// Where a connection goes, resolved once: the lease is keyed by it and the connection made
/// to it, so the two cannot diverge.
enum Address {
    Resolved(SocketAddr),
    /// The host name does not resolve; the error says why.
    Unresolved(String),
    Fake,
}

impl Address {
    /// The guard's key for this address.
    fn lease_host<'a>(&'a self, host: &'a str) -> Cow<'a, str> {
        match self {
            Self::Resolved(address) => Cow::Owned(address.ip().to_string()),
            Self::Unresolved(_) | Self::Fake => Cow::Borrowed(host),
        }
    }
}

impl Dialer {
    /// The first IPv4 address of the host, else its first address.
    async fn resolve(&self) -> Address {
        let Self::Tls { host, port, .. } = self else {
            return Address::Fake;
        };
        match tokio::net::lookup_host((host.as_str(), *port)).await {
            Ok(addresses) => {
                let addresses: Vec<SocketAddr> = addresses.collect();
                match addresses.iter().find(|a| a.is_ipv4()).or(addresses.first()) {
                    Some(address) => Address::Resolved(*address),
                    None => Address::Unresolved(format!("{host} has no address")),
                }
            }
            Err(e) => Address::Unresolved(format!("resolving {host}: {e}")),
        }
    }

    async fn dial(&self, address: &Address) -> Result<Pin<Box<dyn Stream>>, DialError> {
        match (self, address) {
            (Self::Tls { tls, .. }, Address::Resolved(address)) => {
                let ip = address.ip().to_string();
                match tls::connect(&ip, address.port(), tls).await {
                    Ok(stream) => Ok(Box::pin(stream)),
                    Err(e @ (tls::TlsError::Connect(_) | tls::TlsError::ConnectTimeout)) => {
                        Err(DialError::Unreachable(e.to_string()))
                    }
                    Err(e) => Err(DialError::Tls(e.to_string())),
                }
            }
            (Self::Tls { .. }, Address::Unresolved(e)) => Err(DialError::Unreachable(e.clone())),
            (Self::Fake(fake), _) => match fake.connect() {
                Ok(stream) => Ok(Box::pin(stream)),
                Err(e) => Err(DialError::Unreachable(e.to_string())),
            },
            (Self::Tls { .. }, Address::Fake) => {
                Err(DialError::Unreachable("no address for this gateway".into()))
            }
        }
    }
}

/// The process-wide guard, or the own guard of a fake gateway (with its short delays).
#[derive(Clone)]
enum Guard {
    Global,
    Own(Arc<HostGuard>),
}

impl Guard {
    fn get(&self) -> &HostGuard {
        match self {
            Self::Global => HostGuard::global(),
            Self::Own(guard) => guard,
        }
    }
}

#[derive(Clone)]
struct Target {
    host: String,
    port: u16,
    password: String,
    dialer: Dialer,
    guard: Guard,
}

/// Resolves once `stop` turns true (or its sender is gone).
async fn stopped(stop: &mut watch::Receiver<bool>) {
    let _ = stop.wait_for(|stop| *stop).await;
}

/// The lease of a connection attempt, also reachable by its timeout.
#[derive(Default)]
struct LeaseSlot(Mutex<SlotState>);

#[derive(Default)]
struct SlotState {
    resolved: bool,
    lease: Option<HostLease>,
    timed_out: bool,
}

impl LeaseSlot {
    fn state(&self) -> MutexGuard<'_, SlotState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn resolved(&self) {
        self.state().resolved = true;
    }

    fn fill(&self, lease: HostLease) {
        self.state().lease = Some(lease);
    }

    fn take(&self) -> Option<HostLease> {
        self.state().lease.take()
    }

    /// Records a failed attempt and returns the reconnect delay; `None` once the timeout
    /// recorded it.
    fn record(&self, outcome: Outcome) -> Option<Duration> {
        let mut state = self.state();
        if state.timed_out {
            return None;
        }
        state.lease.as_mut().map(|lease| lease.record(outcome))
    }

    /// The attempt is late. While connecting it counts as failed, with wism's reconnect
    /// delay; while waiting for the lease, an earlier session of this process still holds it
    /// (or has just released it); or the host name is still being resolved.
    fn time_out(&self, timeout: Duration, host: &str) -> Error {
        let mut state = self.state();
        state.timed_out = true;
        let secs = timeout.as_secs_f64();
        let (message, retry_after) = match (state.resolved, state.lease.as_mut()) {
            (_, Some(lease)) => (
                format!("timed out after {secs} s"),
                Some(lease.record(Outcome::ConnectFailed)),
            ),
            (true, None) => (
                "an earlier session of this process to the gateway is still open or closing"
                    .to_owned(),
                None,
            ),
            (false, None) => (format!("timed out after {secs} s resolving {host}"), None),
        };
        Error::Unreachable {
            message,
            retry_after,
        }
    }
}

/// How long an abandoned attempt waits for its TLS connection to close before logging on.
const DIAL_CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

/// What a successful attempt hands on.
type Connected = (LoggedOn, HostLease, GatewayInfo, Known);

/// Resolves the host, takes the lease, dials, logs on and tells which gateway answers. A failed
/// attempt counts for the reconnect delay; a successful one clears it. The lease is in `slot`
/// while connecting.
async fn attempt(
    target: &Target,
    stop: &watch::Receiver<bool>,
    slot: &LeaseSlot,
) -> Result<Connected, Error> {
    let abandoned = || Error::Gateway("connecting was abandoned".into());
    let (address, lease) = {
        let mut stop = stop.clone();
        tokio::select! {
            leased = async {
                let address = target.dialer.resolve().await;
                slot.resolved();
                let host = address.lease_host(&target.host);
                let lease = target.guard.get().lease(&host, target.port).await;
                (address, lease)
            } => leased,
            () = stopped(&mut stop) => return Err(abandoned()),
        }
    };
    slot.fill(lease);
    let mut stream = match target.dialer.dial(&address).await {
        Ok(stream) => stream,
        Err(e) => return Err(e.into_error(slot.record(Outcome::ConnectFailed))),
    };
    if *stop.borrow() {
        // Not logged on yet: the gateway only sees a TLS connection come and go.
        let _ = tokio::time::timeout(DIAL_CLOSE_TIMEOUT, stream.shutdown()).await;
        return Err(abandoned());
    }
    let logged_on = match log_on(stream, &target.password, stop).await {
        Ok(logged_on) => logged_on,
        Err(_) if *stop.borrow() => return Err(abandoned()),
        Err(e) => {
            let delay = slot.record(e.outcome());
            return Err(connect_error(e, delay));
        }
    };
    let known = Known::of(&logged_on).await;
    let error = match known {
        _ if *stop.borrow() => abandoned(),
        Ok(Some(known)) => match slot.take() {
            Some(mut lease) => {
                lease.succeeded();
                let info = gateway_info(&logged_on, &known);
                return Ok((logged_on, lease, info, known));
            }
            None => abandoned(),
        },
        Ok(None) => Error::Gateway(
            "the gateway reports neither a serial number nor a MAC address, so it cannot be told \
             apart from others"
                .into(),
        ),
        Err(e) => {
            let delay = slot.record(e.outcome());
            connect_error(e, delay)
        }
    };
    logged_on.gateway.close().await;
    Err(error)
}

/// The task behind one `Gateway`: connects, hands a handle to the caller, then serves until
/// closed. Answers within `timeout`. A late or abandoned (cancelled) attempt stops between
/// requests and closes its session cleanly.
async fn connect_and_serve(
    target: Target,
    timeout: Duration,
    mut reply: oneshot::Sender<Result<(Handle, GatewayInfo), Error>>,
) {
    let (stop, stop_rx) = watch::channel(false);
    let slot = LeaseSlot::default();
    let result = {
        let attempt = attempt(&target, &stop_rx, &slot);
        tokio::pin!(attempt);
        tokio::select! {
            biased;
            result = &mut attempt => result,
            () = reply.closed() => {
                // Nobody waits any more.
                stop.send_replace(true);
                attempt.await
            }
            () = tokio::time::sleep(timeout) => {
                let _ = reply.send(Err(slot.time_out(timeout, &target.host)));
                stop.send_replace(true);
                if let Ok((logged_on, lease, _, _)) = attempt.await {
                    logged_on.gateway.close().await;
                    drop(lease);
                }
                return;
            }
        }
    };
    let (logged_on, lease, info, known) = match result {
        Ok(connected) => connected,
        Err(e) => {
            let _ = reply.send(Err(e));
            return;
        }
    };
    let shared = Arc::new(Shared::new(stop));
    let (requests, requests_rx) = mpsc::channel(8);
    let handle = Handle {
        requests,
        shared: shared.clone(),
    };
    // If the caller is gone, the handle is dropped here, which stops the session below.
    let _ = reply.send(Ok((handle, info)));
    let session = Session {
        logged_on,
        lease,
        requests: requests_rx,
        shared,
        target,
        known,
    };
    session.run().await;
}

// The session task.

/// What Python holds: the way to the session task. Dropping it closes the session.
struct Handle {
    requests: mpsc::Sender<Request>,
    shared: Arc<Shared>,
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.shared.stop.send_replace(true);
    }
}

enum Request {
    Detect {
        catalog: Arc<CatalogData>,
        language: String,
        expert: bool,
        reply: oneshot::Sender<Result<Arc<Served>, Error>>,
    },
    Start {
        served: Arc<Served>,
        sampling: Sampling,
        reply: oneshot::Sender<Result<(), Error>>,
    },
}

impl Request {
    fn refuse(self, error: Error) {
        // The asker may be gone; nothing to do then.
        match self {
            Self::Detect { reply, .. } => {
                let _ = reply.send(Err(error));
            }
            Self::Start { reply, .. } => {
                let _ = reply.send(Err(error));
            }
        }
    }
}

struct Detected {
    served: Arc<Served>,
    catalog: Arc<CatalogData>,
    language: String,
    expert: bool,
}

struct Session {
    logged_on: LoggedOn,
    lease: HostLease,
    requests: mpsc::Receiver<Request>,
    shared: Arc<Shared>,
    target: Target,
    known: Known,
}

impl Session {
    async fn run(self) {
        let Self {
            mut logged_on,
            lease,
            mut requests,
            shared,
            target,
            known,
        } = self;
        let prefix = format!("wism_{}", known.identity());
        let mut stop = shared.stop.subscribe();
        let mut detected: Option<Detected> = None;
        let start = loop {
            let request = tokio::select! {
                biased;
                () = stopped(&mut stop) => break None,
                request = requests.recv() => match request {
                    Some(request) => request,
                    None => break None,
                },
            };
            match request {
                Request::Detect {
                    catalog,
                    language,
                    expert,
                    reply,
                } => match logged_on.detect(&catalog, &stop).await {
                    Ok(found) => {
                        let options = PlanOptions {
                            language: &language,
                            unique_id_prefix: &prefix,
                            expert,
                        };
                        let served =
                            Arc::new(plan_detected(&catalog, &logged_on.logon, &found, &options));
                        detected = Some(Detected {
                            served: served.clone(),
                            catalog,
                            language,
                            expert,
                        });
                        let _ = reply.send(Ok(served));
                    }
                    Err(e) => {
                        // The session is unusable (or stopping): close it.
                        let _ = reply.send(Err(Error::Gateway(e.to_string())));
                        break None;
                    }
                },
                Request::Start {
                    served,
                    sampling,
                    reply,
                } => match detected.take() {
                    Some(d) if Arc::ptr_eq(&d.served, &served) => {
                        break Some((d, sampling, reply));
                    }
                    other => {
                        detected = other;
                        let _ = reply.send(Err(Error::Value(
                            "start needs the installation of the latest detect".into(),
                        )));
                    }
                },
            }
        };
        let Some((detected, sampling, reply)) = start else {
            logged_on.gateway.close().await;
            drop(lease);
            shared.finish();
            return;
        };

        let served = detected.served.clone();
        let (inputs, mut inputs_rx) = mpsc::channel(16);
        *shared.inputs() = Some(inputs);
        let _ = reply.send(Ok(()));
        let connector = Reconnect {
            first: Some((logged_on.gateway, (*detected.served).clone())),
            target,
            known,
            prefix,
            detected,
            shared: shared.clone(),
        };
        let sink = FeedSink {
            shared: shared.clone(),
            detected: served,
        };
        {
            let supervising =
                supervise(connector, &sink, &mut inputs_rx, &mut stop, sampling, lease);
            tokio::pin!(supervising);
            let mut open = true;
            loop {
                tokio::select! {
                    () = &mut supervising => break,
                    request = requests.recv(), if open => match request {
                        Some(request) => request.refuse(Error::Usage(
                            "the gateway is serving already".into(),
                        )),
                        None => open = false,
                    },
                }
            }
        }
        shared.inputs().take();
        shared.finish();
    }
}

/// Hands the session opened by `Gateway.connect` to supervision, then reconnects on its own
/// (same password, catalog, language and expert switch). Gives up when the gateway refuses
/// the password or a different gateway answers: retrying cannot help.
struct Reconnect {
    first: Option<(SessionGateway, Served)>,
    target: Target,
    known: Known,
    prefix: String,
    detected: Detected,
    shared: Arc<Shared>,
}

impl Connector for Reconnect {
    type Gateway = SessionGateway;

    async fn connect(
        &mut self,
        shutdown: watch::Receiver<bool>,
    ) -> Result<(SessionGateway, Served), ConnectError> {
        if let Some(first) = self.first.take() {
            return Ok(first);
        }
        let address = self.target.dialer.resolve().await;
        let stream = self
            .target
            .dialer
            .dial(&address)
            .await
            .map_err(|e| match e {
                DialError::Unreachable(m) => ConnectError::Unreachable(m),
                DialError::Tls(m) => ConnectError::Tls(m),
            })?;
        let mut logged_on = match log_on(stream, &self.target.password, &shutdown).await {
            Ok(logged_on) => logged_on,
            Err(ConnectError::LogonRefused(LogonState::InvalidCredentials)) => {
                let state = LogonState::InvalidCredentials;
                self.shared.give_up(connect_error(
                    ConnectError::LogonRefused(state.clone()),
                    None,
                ));
                return Err(ConnectError::LogonRefused(state));
            }
            Err(e) => return Err(e),
        };
        let message = match self.known.compare(&logged_on).await {
            Ok(Sameness::Same) => None,
            Ok(Sameness::Different) => Some("a different gateway answers at this address"),
            Ok(Sameness::Unknown) => Some(
                "the gateway no longer reports a serial number or MAC address, so it cannot be \
                 told apart from others",
            ),
            Err(e) => {
                logged_on.gateway.close().await;
                return Err(e);
            }
        };
        if let Some(message) = message {
            logged_on.gateway.close().await;
            self.shared.give_up(Error::Gateway(message.into()));
            return Err(ConnectError::Failed(message.into()));
        }
        let d = &self.detected;
        match logged_on.detect(&d.catalog, &shutdown).await {
            Ok(found) => {
                let options = PlanOptions {
                    language: &d.language,
                    unique_id_prefix: &self.prefix,
                    expert: d.expert,
                };
                let served = plan_detected(&d.catalog, &logged_on.logon, &found, &options);
                Ok((logged_on.gateway, served))
            }
            Err(e) => {
                logged_on.gateway.close().await;
                Err(e)
            }
        }
    }
}

// What Python sees of the session.

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// State shared by the session task, the `Gateway` and its `ChangeStream`.
struct Shared {
    /// Tells installations of different sessions apart.
    id: u64,
    stop: watch::Sender<bool>,
    /// The session is closed and the lease released.
    done: watch::Sender<bool>,
    feed: Mutex<Feed>,
    notify: Notify,
    inputs: Mutex<Option<mpsc::Sender<Input>>>,
    changes_taken: AtomicBool,
}

/// Changes not yet taken by Python, at most one per entity (the latest).
#[derive(Default)]
struct Feed {
    changes: Vec<values::Change>,
    index: HashMap<(String, String), usize>,
    /// `online` or the connection failure changed since the last batch.
    flipped: bool,
    online: bool,
    /// The last failed attempt since the gateway was online.
    failure: Option<Failure>,
    end: Option<Ending>,
}

struct Failure {
    error: ConnectError,
    next_attempt: Option<SystemTime>,
}

enum Ending {
    Closed,
    Failed(Error),
}

enum Next {
    Batch(Vec<values::Change>),
    Failed(Error),
    End,
}

impl Shared {
    fn new(stop: watch::Sender<bool>) -> Self {
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            stop,
            done: watch::Sender::new(false),
            feed: Mutex::new(Feed::default()),
            notify: Notify::new(),
            inputs: Mutex::new(None),
            changes_taken: AtomicBool::new(false),
        }
    }

    fn feed(&self) -> MutexGuard<'_, Feed> {
        self.feed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn inputs(&self) -> MutexGuard<'_, Option<mpsc::Sender<Input>>> {
        self.inputs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self, changes: Vec<values::Change>) {
        let mut feed = self.feed();
        if feed.end.is_some() {
            return;
        }
        for change in changes {
            let key = (change.device.clone(), change.key.clone());
            if let Some(&i) = feed.index.get(&key) {
                feed.changes[i] = change;
            } else {
                let i = feed.changes.len();
                feed.index.insert(key, i);
                feed.changes.push(change);
            }
        }
        // Before the first read is complete, changes wait for it.
        let wake = feed.online;
        drop(feed);
        if wake {
            self.notify.notify_waiters();
        }
    }

    fn set_online(&self, online: bool) {
        let mut feed = self.feed();
        if feed.end.is_some() || feed.online == online {
            return;
        }
        feed.online = online;
        if online {
            feed.failure = None;
        }
        feed.flipped = true;
        drop(feed);
        self.notify.notify_waiters();
    }

    /// An attempt to connect failed; the next follows after `retry_in`.
    fn set_failure(&self, error: ConnectError, retry_in: Duration) {
        let mut feed = self.feed();
        if feed.end.is_some() {
            return;
        }
        feed.failure = Some(Failure {
            error,
            next_attempt: SystemTime::now().checked_add(retry_in),
        });
        feed.flipped = true;
        drop(feed);
        self.notify.notify_waiters();
    }

    /// Supervision cannot go on: `changes()` raises `error` after the pending changes.
    fn give_up(&self, error: Error) {
        let mut feed = self.feed();
        feed.end.get_or_insert(Ending::Failed(error));
        feed.online = false;
        drop(feed);
        self.stop.send_replace(true);
        self.notify.notify_waiters();
    }

    /// `close()` was called: `changes()` ends now.
    fn close(&self) {
        self.stop.send_replace(true);
        let mut feed = self.feed();
        feed.changes.clear();
        feed.index.clear();
        feed.flipped = false;
        feed.online = false;
        feed.end.get_or_insert(Ending::Closed);
        drop(feed);
        self.notify.notify_waiters();
    }

    /// The session task ended: the session is closed and the lease released.
    fn finish(&self) {
        let mut feed = self.feed();
        feed.online = false;
        feed.end.get_or_insert(Ending::Closed);
        drop(feed);
        self.notify.notify_waiters();
        self.done.send_replace(true);
    }

    async fn next_batch(&self) -> Next {
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            {
                let mut feed = self.feed();
                // Changes wait for the first read to complete (online), or for the end.
                let ready = feed.online || feed.end.is_some();
                if feed.flipped || (ready && !feed.changes.is_empty()) {
                    feed.flipped = false;
                    feed.index.clear();
                    return Next::Batch(std::mem::take(&mut feed.changes));
                }
                match feed.end.replace(Ending::Closed) {
                    Some(Ending::Failed(e)) => return Next::Failed(e),
                    Some(Ending::Closed) => return Next::End,
                    None => feed.end = None,
                }
            }
            notified.await;
        }
    }
}

/// Session events into the feed of `changes()`.
struct FeedSink {
    shared: Arc<Shared>,
    /// What `detect` found, which the consumer serves.
    detected: Arc<Served>,
}

impl Sink for FeedSink {
    async fn emit(&self, event: SessionEvent) {
        match event {
            SessionEvent::Ready => self.shared.set_online(true),
            SessionEvent::Offline => self.shared.set_online(false),
            SessionEvent::ConnectFailed { error, retry_in } => {
                self.shared.set_failure(error, retry_in);
            }
            SessionEvent::Changed(changes) => self.shared.add(changes),
            // A reconnect detects again. Other devices or parameters than the consumer serves:
            // it has to start over (detect again), or it would show values of a device that
            // is gone and never the new ones.
            SessionEvent::Announce(served) if served.devices != self.detected.devices => {
                self.shared.give_up(Error::InstallationChanged(
                    "a reconnect detected other devices or parameters".into(),
                ));
            }
            // Writes are answered directly; online counts from Ready.
            SessionEvent::Announce(_) | SessionEvent::Online | SessionEvent::Refused(_) => {}
        }
    }
}
