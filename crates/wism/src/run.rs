//! `wism run`: the bridge between the gateway and MQTT / Home Assistant.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use clap::Args;
use tokio::sync::watch;
use tracing::info;
use wism_bridge::serve::Served;
use wism_bridge::supervise::{ConnectError, Connector, supervise};
use wism_gateway::backoff::Backoff;
use wism_gateway::tls::TlsConfig;
use wism_model::catalog::Catalog;
use wism_mqtt::client::{Client, MqttConfig};
use wism_mqtt::topics::Topics;

use crate::adapters::{MqttPublisher, SessionGateway};
use crate::catalog_args::CatalogArgs;
use crate::connection;
use crate::gateway_args::GatewayArgs;
use wism_bridge::detection;

#[derive(Args)]
pub struct RunArgs {
    #[command(flatten)]
    gateway: GatewayArgs,
    #[command(flatten)]
    catalog: CatalogArgs,
    /// Language of names and options in Home Assistant (ISO 639-1, e.g. `en`, `de`).
    #[arg(long, env = "WISM_LANGUAGE", default_value = "en")]
    language: String,
    /// Read values that the gateway does not push this often.
    #[arg(long, env = "WISM_POLL_SECS", default_value_t = 300, value_parser = clap::value_parser!(u64).range(1..))]
    poll_secs: u64,
    #[arg(long, env = "WISM_MQTT_HOST", default_value = "localhost")]
    mqtt_host: String,
    #[arg(long, env = "WISM_MQTT_PORT", default_value_t = 1883)]
    mqtt_port: u16,
    #[arg(long, env = "WISM_MQTT_USERNAME")]
    mqtt_username: Option<String>,
    #[arg(long, env = "WISM_MQTT_PASSWORD", hide_env_values = true)]
    mqtt_password: Option<String>,
    /// Root of the state and command topics.
    #[arg(long, env = "WISM_MQTT_PREFIX", default_value = "wism")]
    prefix: String,
    #[arg(long, env = "WISM_DISCOVERY_PREFIX", default_value = "homeassistant")]
    discovery_prefix: String,
    /// Distinguishes several bridges on one broker; part of every unique id.
    #[arg(long, env = "WISM_BRIDGE_ID", default_value = "ism7")]
    bridge_id: String,
}

pub async fn run(args: RunArgs) -> anyhow::Result<()> {
    let catalog = Arc::new(args.catalog.load(&args.language)?);
    let tls = args.gateway.tls_config()?;
    // Fail early on a wrong certificate password instead of retrying forever.
    tls.identity
        .load()
        .context("loading the client certificate")?;

    let topics = Topics::new(&args.prefix, &args.discovery_prefix, &args.bridge_id);
    let (client, mut commands) = Client::connect(
        &MqttConfig {
            host: args.mqtt_host.clone(),
            port: args.mqtt_port,
            client_id: format!("wism-{}", args.bridge_id),
            username: args.mqtt_username.clone(),
            password: args.mqtt_password.clone(),
        },
        topics.clone(),
    );
    let publisher = MqttPublisher(client.clone());

    let (stop, mut shutdown) = watch::channel(false);
    tokio::spawn(async move {
        shutdown_signal().await;
        info!("shutting down");
        let _ = stop.send(true);
    });

    let connector = GatewayConnector {
        gateway: args.gateway,
        tls,
        catalog,
        language: args.language,
        bridge_id: args.bridge_id,
    };
    supervise(
        connector,
        &publisher,
        &topics,
        &mut commands,
        &mut shutdown,
        Duration::from_secs(args.poll_secs),
        Backoff::default(),
    )
    .await;
    let _ = client.disconnect().await;
    Ok(())
}

struct GatewayConnector {
    gateway: GatewayArgs,
    tls: TlsConfig,
    catalog: Arc<Catalog>,
    language: String,
    bridge_id: String,
}

impl Connector for GatewayConnector {
    type Gateway = SessionGateway;

    async fn connect(
        &mut self,
        shutdown: watch::Receiver<bool>,
    ) -> Result<(SessionGateway, Served), ConnectError> {
        let opened = connection::open(&self.gateway, &self.tls, &self.catalog, &shutdown).await?;
        let logon = &opened.logon;
        let devices = detection::detected_devices(&opened.installation);
        let info = serde_json::json!({
            "version": env!("CARGO_PKG_VERSION"),
            "catalog": self.catalog.source(),
            "gateway": {
                "type": logon.gateway_type,
                "software": logon.software_version,
                "hardware": logon.hardware_version,
            },
            "language": self.language,
            "devices": devices.iter().map(|d| &d.template).collect::<Vec<_>>(),
        });
        let served = wism_bridge::plan::plan(
            &self.catalog,
            &devices,
            &self.bridge_id,
            &self.language,
            info,
        );
        info!(
            devices = served.devices.len(),
            values = served.points.len(),
            pushed = served.push.len(),
            polled = served.poll.len(),
            "serving"
        );
        Ok((opened.gateway, served))
    }
}

async fn shutdown_signal() {
    #[cfg(unix)]
    match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        Ok(mut term) => tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        },
        Err(e) => {
            tracing::warn!(error = %e, "SIGTERM cannot be handled; stop with Ctrl-C");
            let _ = tokio::signal::ctrl_c().await;
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}
