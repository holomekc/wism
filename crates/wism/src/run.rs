//! `wism run`: the bridge between the gateway and MQTT / Home Assistant.

use std::sync::Arc;

use anyhow::Context;
use clap::Args;
use tokio::sync::watch;
use tracing::info;
use wism_bridge::connect::GatewayConnector;
use wism_bridge::guard::HostGuard;
use wism_bridge::serve::Sampling;
use wism_bridge::supervise::supervise;
use wism_mqtt::client::{Client, MqttConfig};
use wism_mqtt::inventory::Rules;
use wism_mqtt::sink::{Cleanup, MqttSink};
use wism_mqtt::topics::Topics;

use crate::adapters::MqttPublisher;
use crate::catalog_args::CatalogArgs;
use crate::gateway_args::GatewayArgs;

#[derive(Args)]
pub(crate) struct RunArgs {
    #[command(flatten)]
    gateway: GatewayArgs,
    #[command(flatten)]
    catalog: CatalogArgs,
    /// Language of names and options in Home Assistant (ISO 639-1, e.g. `en`, `de`).
    #[arg(long, env = "WISM_LANGUAGE", default_value = "en")]
    language: String,
    /// How often the gateway samples settings and counters (seconds); measured values: 60.
    #[arg(long, env = "WISM_SETTINGS_SAMPLING_SECS", default_value_t = 300, value_parser = clap::value_parser!(u16).range(1..))]
    settings_sampling_secs: u16,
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
    /// Remove entities that are no longer served from Home Assistant (`true` / `false`).
    #[arg(
        long,
        env = "WISM_DISCOVERY_CLEANUP",
        default_value_t = true,
        action = clap::ArgAction::Set,
        value_parser = clap::builder::BoolishValueParser::new(),
    )]
    discovery_cleanup: bool,
    /// Counted detections in a row without an entity before it is removed.
    #[arg(long, env = "WISM_DISCOVERY_CLEANUP_MISSES", default_value_t = 3, value_parser = clap::value_parser!(u32).range(1..))]
    discovery_cleanup_misses: u32,
    /// Seconds since the first of these misses before an entity is removed.
    #[arg(
        long,
        env = "WISM_DISCOVERY_CLEANUP_MIN_AGE_SECS",
        default_value_t = 86400
    )]
    discovery_cleanup_min_age_secs: u64,
}

impl RunArgs {
    fn cleanup(&self) -> Cleanup {
        if self.discovery_cleanup {
            Cleanup::On(Rules {
                misses: self.discovery_cleanup_misses,
                min_age_secs: self.discovery_cleanup_min_age_secs,
            })
        } else {
            Cleanup::Off
        }
    }
}

pub(crate) async fn run(args: RunArgs) -> anyhow::Result<()> {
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
    let sink =
        MqttSink::new(MqttPublisher(client.clone()), topics.clone()).with_cleanup(args.cleanup());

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
        Sampling {
            settings_secs: args.settings_sampling_secs,
            ..Sampling::default()
        },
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

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        run: RunArgs,
    }

    fn parse(args: &[&str]) -> Result<RunArgs, clap::Error> {
        let base = ["wism", "--host", "gateway.invalid", "--password", "x"];
        Cli::try_parse_from(base.iter().chain(args)).map(|cli| cli.run)
    }

    #[test]
    fn removes_entities_after_three_missed_detections_over_a_day_by_default() {
        let rules = |misses, min_age_secs| {
            Cleanup::On(Rules {
                misses,
                min_age_secs,
            })
        };
        assert_eq!(parse(&[]).unwrap().cleanup(), rules(3, 86400));
        let args = parse(&[
            "--discovery-cleanup-misses",
            "5",
            "--discovery-cleanup-min-age-secs",
            "0",
        ])
        .unwrap();
        assert_eq!(args.cleanup(), rules(5, 0));
    }

    #[test]
    fn cleanup_can_be_switched_off() {
        for off in ["false", "off", "0", "no"] {
            let args = parse(&["--discovery-cleanup", off]).unwrap();
            assert_eq!(args.cleanup(), Cleanup::Off, "{off}");
        }
        let args = parse(&["--discovery-cleanup", "true"]).unwrap();
        assert!(matches!(args.cleanup(), Cleanup::On(_)));
    }

    #[test]
    fn settings_and_counters_are_sampled_every_five_minutes_by_default() {
        assert_eq!(parse(&[]).unwrap().settings_sampling_secs, 300);
        let args = parse(&["--settings-sampling-secs", "900"]).unwrap();
        assert_eq!(args.settings_sampling_secs, 900);
        assert!(parse(&["--settings-sampling-secs", "0"]).is_err());
        assert!(parse(&["--settings-sampling-secs", "65536"]).is_err());
    }

    #[test]
    fn at_least_one_miss() {
        assert!(parse(&["--discovery-cleanup-misses", "0"]).is_err());
    }
}
