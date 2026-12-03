//! Opening a gateway session: TLS, logon, system configuration, device detection and the
//! serving plan. Shared by the MQTT bridge and the Python bindings.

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

use crate::detection;
use crate::plan::plan;
use crate::serve::{Gateway, GatewayError, Served};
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
    pub refused_reads: std::collections::BTreeSet<crate::serve::ReadAddress>,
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
        .map_err(|e| ConnectError::Unreachable(e.to_string()))?;
    open_stream(stream, &config.password, catalog, shutdown).await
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
    let (mut session, events) = Session::start(stream, SessionConfig::default());
    // Long reads stop between bundles on shutdown, so the session can still close cleanly.
    session.stop_on(shutdown.clone());
    let mut gateway = SessionGateway::new(session, events);
    match logon_and_detect(&mut gateway, password, catalog, shutdown).await {
        Ok((logon, bus_type, detected)) => Ok(Opened {
            gateway,
            logon,
            bus_type,
            installation: detected.installation,
            unanswered_reads: detected.unanswered_reads,
            refused_reads: detected.refused_reads,
        }),
        Err(e) => {
            gateway.close().await;
            Err(e)
        }
    }
}

async fn logon_and_detect(
    gateway: &mut SessionGateway,
    password: &str,
    catalog: &Catalog,
    shutdown: &watch::Receiver<bool>,
) -> Result<(LogonResponse, Option<String>, detection::Detected), ConnectError> {
    let stopping = || {
        if *shutdown.borrow() {
            Err(ConnectError::Failed("shutting down".into()))
        } else {
            Ok(())
        }
    };
    let logon = gateway.session.logon(password).await.map_err(|e| match e {
        SessionError::LogonRefused(state) => ConnectError::LogonRefused(state),
        other => ConnectError::Unreachable(other.to_string()),
    })?;
    info!(software = ?logon.software_version, "logged on");
    stopping()?;
    let system = gateway
        .session
        .system_config()
        .await
        .map_err(|e| ConnectError::Failed(format!("reading the system configuration: {e}")))?;
    if let Some(e) = &system.error_message {
        info!(error = %e, "gateway reports");
    }
    stopping()?;
    let config = detection::system_config(&system, logon.software_version.as_deref());
    let detected = detection::detect(gateway, &config, catalog)
        .await
        .map_err(|e| ConnectError::Failed(format!("detecting the devices: {e}")))?;
    info!(
        devices = detected.installation.devices.len(),
        parameters = detected.installation.parameters.len(),
        "detected"
    );
    Ok((logon, system.bus_type, detected))
}

/// What to serve for an opened session, with entity unique ids `{unique_id_prefix}_{slug}_{ptid}`.
pub fn serving_plan(
    catalog: &Catalog,
    opened: &Opened,
    language: &str,
    unique_id_prefix: &str,
) -> Served {
    let logon = &opened.logon;
    let devices = detection::detected_devices(&opened.installation);
    let info = serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "catalog": catalog.source(),
        "gateway": {
            "type": logon.gateway_type,
            "software": logon.software_version,
            "hardware": logon.hardware_version,
        },
        "language": language,
        "devices": devices.iter().map(|d| &d.template).collect::<Vec<_>>(),
    });
    let mut served = plan(catalog, &devices, unique_id_prefix, language, info);
    served.gaps = detection::gaps(&opened.installation, opened.unanswered_reads);
    served.refused_reads = opened.refused_reads.clone();
    info!(
        devices = served.devices.len(),
        values = served.points.len(),
        pushed = served.push.len(),
        polled = served.poll.len(),
        "serving"
    );
    served
}

/// Connects to one gateway for [`crate::supervise::supervise`]: open, detect, plan.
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
