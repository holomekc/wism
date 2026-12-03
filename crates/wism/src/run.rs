//! `wism run`: the bridge between the gateway and MQTT / Home Assistant.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use clap::Args;
use tokio::sync::watch;
use tracing::info;
use wism_bridge::connect::GatewayConnector;
use wism_bridge::guard::HostGuard;
use wism_bridge::supervise::supervise;
use wism_mqtt::client::{Client, MqttConfig};
use wism_mqtt::sink::MqttSink;
use wism_mqtt::topics::Topics;

use crate::adapters::MqttPublisher;
use crate::catalog_args::CatalogArgs;
use crate::gateway_args::GatewayArgs;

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
    let config = args.gateway.config()?;
    // Fail early on a wrong certificate password instead of retrying forever.
    config
        .tls
        .identity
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
    let sink = MqttSink::new(MqttPublisher(client.clone()), topics.clone());

    let (stop, mut shutdown) = watch::channel(false);
    tokio::spawn(async move {
        shutdown_signal().await;
        info!("shutting down");
        let _ = stop.send(true);
    });

    let lease = HostGuard::global()
        .lease(&args.gateway.host, args.gateway.port)
        .await;
    let connector = GatewayConnector {
        config,
        catalog,
        language: args.language,
        unique_id_prefix: format!("wism_{}", args.bridge_id),
    };
    supervise(
        connector,
        &sink,
        &mut commands,
        &mut shutdown,
        Duration::from_secs(args.poll_secs),
        lease,
    )
    .await;
    let _ = client.disconnect().await;
    Ok(())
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
