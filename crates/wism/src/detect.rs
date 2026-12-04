//! `wism detect`: connect once, detect the installation, show what would be served, optionally
//! read every value once. Never writes.

use std::time::Instant;

use clap::Args;
use tokio::sync::watch;
use wism_bridge::detection;
use wism_bridge::serve::Gateway;
use wism_bridge::values::ValueTracker;
use wism_gateway::plan::{ReadItem, read_entries};

use wism_bridge::connect;

use crate::catalog_args::CatalogArgs;
use crate::gateway_args::GatewayArgs;

#[derive(Args)]
pub(crate) struct DetectArgs {
    #[command(flatten)]
    gateway: GatewayArgs,
    #[command(flatten)]
    catalog: CatalogArgs,
    #[arg(long, env = "WISM_LANGUAGE", default_value = "en")]
    language: String,
    /// List every entity, not only the devices.
    #[arg(long)]
    entities: bool,
    /// Read every value once and show the decoded payloads.
    #[arg(long)]
    values: bool,
}

pub(crate) async fn run(args: DetectArgs) -> anyhow::Result<()> {
    let catalog = args.catalog.load(&args.language)?;
    let config = args.gateway.config()?;
    let (stop, shutdown) = watch::channel(false);
    // Ctrl-C stops between gateway requests; the session is still closed cleanly.
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            eprintln!("stopping after the current request ...");
            let _ = stop.send(true);
        }
    });

    let started = Instant::now();
    let opened = connect::open(&config, &catalog, &shutdown).await?;
    let mut gateway = opened.gateway;
    let installation = &opened.installation;
    println!(
        "detected in {:?}: gateway firmware {}, BM0 master {}, {} devices, {} parameters",
        started.elapsed(),
        installation.gateway_firmware,
        installation.bm0_master,
        installation.devices.len(),
        installation.parameters.len()
    );
    for s in &installation.skipped {
        println!("  skipped {:?}: {:?}", s.source, s.reason);
    }
    for i in &installation.issues {
        println!("  issue {i:?}");
    }
    if opened.unanswered_reads > 0 {
        println!(
            "  {} detection reads without data (timeout, busy, ...): devices or parameters may be missing",
            opened.unanswered_reads
        );
    }
    if !opened.refused_reads.is_empty() {
        println!(
            "  {} detection reads refused (ER), usually values a device does not have",
            opened.refused_reads.len()
        );
    }

    let devices = detection::detected_devices(installation);
    let served = wism_bridge::plan::plan(
        &catalog,
        &devices,
        "wism_detect",
        &args.language,
        serde_json::Value::Null,
    );
    for d in &devices {
        println!(
            "\n{} {} (read 0x{:02X}, write 0x{:02X}, firmware {}): {} parameters read",
            d.template,
            d.index,
            d.read_address,
            d.write_address,
            d.sw_version.as_deref().unwrap_or("-"),
            d.parameters.len()
        );
    }
    println!(
        "\nserved: {} devices, {} values ({} measured, {} settings and counters), {} writable",
        served.devices.len(),
        served.points.len(),
        served.measured.len(),
        served.settings.len(),
        served.targets.len()
    );

    let outcome = async {
        let mut current = std::collections::HashMap::new();
        if args.values {
            let items: Vec<ReadItem> = served
                .measured
                .iter()
                .chain(&served.settings)
                .cloned()
                .collect();
            let t = Instant::now();
            let answers = gateway.pull(read_entries(&items, None)).await?;
            println!("read {} answers in {:?}", answers.len(), t.elapsed());
            let mut tracker = ValueTracker::new(served.points.clone());
            for c in tracker.apply(&answers) {
                current.insert((c.device, c.key), c.state.map(|s| s.to_string()));
            }
        }
        if args.entities || args.values {
            for d in &served.devices {
                println!("\n[{}] {}", d.device.slug, d.device.name);
                for e in &d.entities {
                    let writable = served
                        .targets
                        .contains_key(&(d.device.slug.clone(), e.key.clone()));
                    let value = match current.get(&(d.device.slug.clone(), e.key.clone())) {
                        Some(Some(v)) => v.clone(),
                        Some(None) => "(no value)".into(),
                        None if args.values => "(not read)".into(),
                        None => String::new(),
                    };
                    println!(
                        "  {:>7} {}{}{} = {value}",
                        e.key,
                        e.name,
                        if writable { " [w]" } else { "" },
                        if e.enabled_by_default {
                            ""
                        } else {
                            " [expert]"
                        },
                    );
                }
            }
        }
        anyhow::Ok(())
    }
    .await;
    gateway.close().await;
    println!("\nclosed cleanly");
    outcome
}
