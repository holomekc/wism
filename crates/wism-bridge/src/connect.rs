//! Opening a gateway session: TLS, logon, system configuration, device detection and the
//! serving plan. Shared by the MQTT bridge and the Python bindings.

use std::collections::BTreeSet;
use std::sync::Arc;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{mpsc, watch};
use tracing::{info, warn};
use wism_gateway::session::{CloseReason, Event, Session, SessionConfig, SessionError};
use wism_gateway::tls::{self, TlsConfig};
use wism_model::catalog::Catalog;
use wism_model::detect::Installation;
use wism_proto::bundle::{RequestEntry, ResponseEntry};
use wism_proto::logon::LogonResponse;
use wism_proto::system_config::SystemConfig;

use crate::detection::{self, Detected};
use crate::plan;
use crate::serve::{Gateway, GatewayError, ReadAddress, Served};
use crate::supervise::{ConnectError, Connector};

/// How to reach and log on to a gateway.
#[derive(Clone)]
pub struct GatewayConfig {
    pub host: String,
    /// 9092 for ISM7 and WOLF Link.
    pub port: u16,
    pub password: String,
    pub tls: TlsConfig,
}

impl std::fmt::Debug for GatewayConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GatewayConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("tls", &self.tls)
            .finish_non_exhaustive()
    }
}

/// A logged-on session with the detected installation.
pub struct Opened {
    pub gateway: SessionGateway,
    pub logon: LogonResponse,
    /// Bus of the installation (`ebus`, ...), from the system configuration.
    pub bus_type: Option<String>,
    pub installation: Installation,
    /// Detection reads the gateway left unanswered, see [`detection::Detected`].
    pub unanswered_reads: usize,
    /// Detection reads the gateway refused, see [`detection::Detected`].
    pub refused_reads: BTreeSet<ReadAddress>,
}

impl std::fmt::Debug for Opened {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Opened")
            .field("bus_type", &self.bus_type)
            .field("unanswered_reads", &self.unanswered_reads)
            .finish_non_exhaustive()
    }
}

/// Connects, logs on and detects. On failure the session is closed cleanly.
///
/// Not cancel-safe: dropping the future mid-request can leave the gateway locked. Run it to
/// completion (in a task of its own if the caller may give up) and stop it with `shutdown`,
/// which ends long reads between requests.
pub async fn open(
    config: &GatewayConfig,
    catalog: &Catalog,
    shutdown: &watch::Receiver<bool>,
) -> Result<Opened, ConnectError> {
    let stream = tls::connect(&config.host, config.port, &config.tls)
        .await
        .map_err(|e| dial_error(&e))?;
    open_stream(stream, &config.password, catalog, shutdown).await
}

/// Not reached (TCP), or reached but no TLS session (handshake, certificate).
fn dial_error(e: &tls::TlsError) -> ConnectError {
    match e {
        tls::TlsError::Connect(_) | tls::TlsError::ConnectTimeout => {
            ConnectError::Unreachable(e.to_string())
        }
        _ => ConnectError::Tls(e.to_string()),
    }
}

/// [`open`] on an established stream (TLS, or a test double).
pub async fn open_stream<S>(
    stream: S,
    password: &str,
    catalog: &Catalog,
    shutdown: &watch::Receiver<bool>,
) -> Result<Opened, ConnectError>
where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    let mut logged_on = log_on(stream, password, shutdown).await?;
    match logged_on.detect(catalog, shutdown).await {
        Ok(detected) => Ok(Opened {
            bus_type: logged_on.system.bus_type,
            gateway: logged_on.gateway,
            logon: logged_on.logon,
            installation: detected.installation,
            unanswered_reads: detected.unanswered_reads,
            refused_reads: detected.refused_reads,
        }),
        Err(e) => {
            logged_on.gateway.close().await;
            Err(e)
        }
    }
}

/// A logged-on session with the gateway's system configuration, not yet detected.
#[derive(Debug)]
pub struct LoggedOn {
    pub gateway: SessionGateway,
    pub logon: LogonResponse,
    pub system: SystemConfig,
}

/// Logs on and reads the system configuration. On failure the session is closed cleanly.
///
/// Not cancel-safe, like [`open`]. The session stops between requests once `shutdown` turns
/// true, also later in [`LoggedOn::detect`] and while serving.
pub async fn log_on<S>(
    stream: S,
    password: &str,
    shutdown: &watch::Receiver<bool>,
) -> Result<LoggedOn, ConnectError>
where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    let (mut session, events) = Session::start(stream, SessionConfig::default());
    // Long reads stop between bundles on shutdown, so the session can still close cleanly.
    session.stop_on(shutdown.clone());
    let gateway = SessionGateway::new(session, events);
    match logon_and_configuration(&gateway, password, shutdown).await {
        Ok((logon, system)) => Ok(LoggedOn {
            gateway,
            logon,
            system,
        }),
        Err(e) => {
            gateway.close().await;
            Err(e)
        }
    }
}

fn stopping(shutdown: &watch::Receiver<bool>) -> Result<(), ConnectError> {
    if *shutdown.borrow() {
        Err(ConnectError::Failed("shutting down".into()))
    } else {
        Ok(())
    }
}

async fn logon_and_configuration(
    gateway: &SessionGateway,
    password: &str,
    shutdown: &watch::Receiver<bool>,
) -> Result<(LogonResponse, SystemConfig), ConnectError> {
    let logon = gateway.session.logon(password).await.map_err(|e| match e {
        SessionError::LogonRefused(state) => ConnectError::LogonRefused(state),
        other => ConnectError::Unreachable(other.to_string()),
    })?;
    info!(software = ?logon.software_version, "logged on");
    stopping(shutdown)?;
    let system = gateway
        .session
        .system_config()
        .await
        .map_err(|e| ConnectError::Failed(format!("reading the system configuration: {e}")))?;
    if let Some(e) = &system.error_message {
        info!(error = %e, "gateway reports");
    }
    stopping(shutdown)?;
    Ok((logon, system))
}

impl LoggedOn {
    /// What tells this gateway apart from others, normalized (alphanumerics, upper case): the
    /// serial number of the logon answer, else the LAN MAC address of the ISM configuration
    /// (read only then). `None` if the gateway reports neither.
    pub async fn hardware_id(&self) -> Result<Option<String>, ConnectError> {
        match self.serial_number() {
            Some(serial) => Ok(Some(serial)),
            None => self.mac_address().await,
        }
    }

    /// The serial number of the logon answer, normalized.
    pub fn serial_number(&self) -> Option<String> {
        self.logon.serial_number.as_deref().and_then(normalize_id)
    }

    /// The LAN MAC address of the ISM configuration (one request), normalized.
    pub async fn mac_address(&self) -> Result<Option<String>, ConnectError> {
        let config = self
            .gateway
            .session
            .ism_config()
            .await
            .map_err(|e| ConnectError::Failed(format!("reading the ISM configuration: {e}")))?;
        Ok(config.mac_address_lan.as_deref().and_then(normalize_id))
    }

    /// Detects the devices (three read phases, as the official client). The session stays
    /// open on failure; close it.
    pub async fn detect(
        &mut self,
        catalog: &Catalog,
        shutdown: &watch::Receiver<bool>,
    ) -> Result<Detected, ConnectError> {
        stopping(shutdown)?;
        let config = detection::system_config(&self.system, self.logon.software_version.as_deref());
        let detected = detection::detect(&mut self.gateway, &config, catalog)
            .await
            .map_err(|e| ConnectError::Failed(format!("detecting the devices: {e}")))?;
        info!(
            devices = detected.installation.devices.len(),
            parameters = detected.installation.parameters.len(),
            "detected"
        );
        Ok(detected)
    }
}

/// How to present a detected installation.
#[derive(Debug, Clone, Copy)]
pub struct PlanOptions<'a> {
    /// Language of names and options (ISO 639-1).
    pub language: &'a str,
    /// Entity unique ids are `{unique_id_prefix}_{slug}_{ptid}`.
    pub unique_id_prefix: &'a str,
    /// Serve installer parameters (as config/diagnostic entities, disabled by default).
    pub expert: bool,
}

/// What to serve for an opened session, with entity unique ids `{unique_id_prefix}_{slug}_{ptid}`
/// and installer parameters included.
pub fn serving_plan(
    catalog: &Catalog,
    opened: &Opened,
    language: &str,
    unique_id_prefix: &str,
) -> Served {
    let options = PlanOptions {
        language,
        unique_id_prefix,
        expert: true,
    };
    plan(
        catalog,
        &opened.logon,
        &opened.installation,
        (opened.unanswered_reads, &opened.refused_reads),
        &options,
    )
}

/// What to serve for a detected installation.
pub fn plan_detected(
    catalog: &Catalog,
    logon: &LogonResponse,
    detected: &Detected,
    options: &PlanOptions<'_>,
) -> Served {
    plan(
        catalog,
        logon,
        &detected.installation,
        (detected.unanswered_reads, &detected.refused_reads),
        options,
    )
}

fn plan(
    catalog: &Catalog,
    logon: &LogonResponse,
    installation: &Installation,
    (unanswered_reads, refused_reads): (usize, &BTreeSet<ReadAddress>),
    options: &PlanOptions<'_>,
) -> Served {
    let mut devices = detection::detected_devices(installation);
    if !options.expert {
        // After naming: device names may come from installer menus.
        for device in &mut devices {
            device.parameters.retain(|p| !p.access.expert);
        }
    }
    let info = serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "catalog": catalog.source(),
        "gateway": {
            "type": logon.gateway_type,
            "software": logon.software_version,
            "hardware": logon.hardware_version,
        },
        "language": options.language,
        "devices": devices.iter().map(|d| &d.template).collect::<Vec<_>>(),
    });
    let mut served = plan::plan(
        catalog,
        &devices,
        options.unique_id_prefix,
        options.language,
        info,
    );
    served.gaps = detection::gaps(installation, unanswered_reads);
    served.refused_reads.clone_from(refused_reads);
    let [fast, measured, slow] = served.counts();
    info!(
        devices = served.devices.len(),
        values = served.points.len(),
        fast,
        measured,
        slow,
        "serving"
    );
    served
}

/// Connects to one gateway for [`crate::supervise::supervise`]: open, detect, plan.
#[derive(Debug)]
pub struct GatewayConnector {
    pub config: GatewayConfig,
    pub catalog: Arc<Catalog>,
    /// Language of names and options (ISO 639-1).
    pub language: String,
    pub unique_id_prefix: String,
}

impl Connector for GatewayConnector {
    type Gateway = SessionGateway;

    async fn connect(
        &mut self,
        shutdown: watch::Receiver<bool>,
    ) -> Result<(SessionGateway, Served), ConnectError> {
        let opened = open(&self.config, &self.catalog, &shutdown).await?;
        let served = serving_plan(
            &self.catalog,
            &opened,
            &self.language,
            &self.unique_id_prefix,
        );
        Ok((opened.gateway, served))
    }
}

/// A gateway session as the serving loop needs it.
pub struct SessionGateway {
    pub session: Session,
    pub events: mpsc::Receiver<Event>,
    /// Backs up [`Event::Closed`], which a full event channel can drop.
    pub closed: watch::Receiver<Option<CloseReason>>,
}

impl std::fmt::Debug for SessionGateway {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionGateway").finish_non_exhaustive()
    }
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

#[expect(clippy::needless_pass_by_value, reason = "used as `map_err(failed)`")]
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

/// Alphanumerics in upper case; `None` if nothing is left.
fn normalize_id(id: &str) -> Option<String> {
    let id: String = id
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect();
    (!id.is_empty()).then_some(id)
}
