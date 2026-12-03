//! Connecting to the gateway and detecting the installation; shared by `run` and `detect`.

use tokio::sync::watch;
use tracing::info;
use wism_bridge::detection;
use wism_bridge::serve::Gateway;
use wism_bridge::supervise::ConnectError;
use wism_gateway::session::{Session, SessionConfig, SessionError};
use wism_gateway::tls::{self, TlsConfig};
use wism_model::catalog::Catalog;
use wism_model::detect::Installation;
use wism_proto::logon::LogonResponse;

use crate::adapters::SessionGateway;
use crate::gateway_args::GatewayArgs;

pub struct Opened {
    pub gateway: SessionGateway,
    pub logon: LogonResponse,
    pub installation: Installation,
}

/// Connects, logs on and detects. On failure the session is closed cleanly.
pub async fn open(
    args: &GatewayArgs,
    tls: &TlsConfig,
    catalog: &Catalog,
    shutdown: &watch::Receiver<bool>,
) -> Result<Opened, ConnectError> {
    let stream = tls::connect(&args.host, args.port, tls)
        .await
        .map_err(|e| ConnectError::Unreachable(e.to_string()))?;
    let (mut session, events) = Session::start(stream, SessionConfig::default());
    // Long reads stop between bundles on shutdown, so the session can still close cleanly.
    session.stop_on(shutdown.clone());
    let mut gateway = SessionGateway::new(session, events);
    match logon_and_detect(&mut gateway, &args.password, catalog, shutdown).await {
        Ok((logon, installation)) => Ok(Opened {
            gateway,
            logon,
            installation,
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
) -> Result<(LogonResponse, Installation), ConnectError> {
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
    let installation = detection::detect(gateway, &config, catalog)
        .await
        .map_err(|e| ConnectError::Failed(format!("detecting the devices: {e}")))?;
    info!(
        devices = installation.devices.len(),
        parameters = installation.parameters.len(),
        "detected"
    );
    Ok((logon, installation))
}

/// Loads and checks the catalog and the language.
pub fn load_catalog(path: &std::path::Path, language: &str) -> anyhow::Result<Catalog> {
    use anyhow::Context;
    let json = std::fs::read_to_string(path)
        .with_context(|| format!("reading the catalog {}", path.display()))?;
    let catalog = Catalog::from_json(&json).context("loading the catalog")?;
    anyhow::ensure!(
        catalog.languages().contains(&language),
        "the catalog has no language {language:?}; available: {}",
        catalog.languages().join(", ")
    );
    Ok(catalog)
}
