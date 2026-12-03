//! `wism probe`: a careful one-shot connection for diagnostics and live tests.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use clap::Args;
use wism_gateway::session::{Event, Session, SessionConfig};
use wism_gateway::tls::{self, ClientIdentity, TlsConfig};
use wism_proto::bundle::{RequestEntry, ResponseEntry};

#[derive(Args)]
pub struct ProbeArgs {
    /// Gateway host or IP.
    #[arg(long, env = "WISM_HOST")]
    host: String,
    #[arg(long, env = "WISM_PORT", default_value_t = 9092)]
    port: u16,
    /// Gateway password.
    #[arg(long, env = "WISM_PASSWORD", hide_env_values = true)]
    password: String,
    /// Client certificate (PKCS#12).
    #[arg(long, env = "WISM_CLIENT_CERT")]
    client_cert: PathBuf,
    #[arg(long, env = "WISM_CLIENT_CERT_PASSWORD", hide_env_values = true)]
    client_cert_password: String,
    /// Root CA (PEM) the gateway certificate must chain to; omit to skip verification.
    #[arg(long, env = "WISM_GATEWAY_ROOT")]
    gateway_root: Option<PathBuf>,
    /// Values to read as `<bus address>:<info number>`, e.g. `0x08:10033`.
    #[arg(long = "read", value_delimiter = ',')]
    reads: Vec<String>,
    /// Keep a push subscription on the read values open for this many seconds.
    #[arg(long, default_value_t = 0)]
    subscribe_secs: u64,
}

pub async fn run(args: ProbeArgs) -> anyhow::Result<()> {
    let entries = args
        .reads
        .iter()
        .enumerate()
        .map(|(i, r)| parse_read(i, r))
        .collect::<anyhow::Result<Vec<_>>>()?;
    let config = TlsConfig {
        identity: ClientIdentity {
            pkcs12_der: std::fs::read(&args.client_cert).context("reading client certificate")?,
            password: args.client_cert_password.clone(),
        },
        server_name: "ism7.server".into(),
        trusted_root_pem: args
            .gateway_root
            .as_ref()
            .map(std::fs::read)
            .transpose()
            .context("reading root CA")?,
    };

    let started = Instant::now();
    let stream = tls::connect(&args.host, args.port, &config)
        .await
        .context("connecting")?;
    println!(
        "connected in {:?} (cipher {})",
        started.elapsed(),
        cipher(&stream)
    );
    let (session, mut events) = Session::start(stream, SessionConfig::default());

    let outcome = async {
        let t = Instant::now();
        let logon = session.logon(&args.password).await.context("logon")?;
        println!(
            "logon ok in {:?}: type={:?} software={:?} hardware={:?}",
            t.elapsed(),
            logon.gateway_type,
            logon.software_version,
            logon.hardware_version
        );

        let t = Instant::now();
        let system = session.system_config().await.context("system config")?;
        println!(
            "system config in {:?}: bus={:?}",
            t.elapsed(),
            system.bus_type
        );
        for d in &system.bus_devices {
            println!(
                "  bus device ba=0x{:02X} did=0x{:02X} sv=0x{:02X} sr=0x{:02X} cfg=0x{:04X}",
                d.bus_address, d.device_id, d.software_version, d.software_revision, d.config
            );
        }
        for d in &system.modbus_devices {
            println!(
                "  modbus device ba=0x{:02X} type=0x{:02X}",
                d.bus_address, d.device_type
            );
        }
        if let Some(e) = &system.error_message {
            println!("  gateway error: {e}");
        }

        if !entries.is_empty() {
            let t = Instant::now();
            let values = session.pull(entries.clone()).await.context("pull")?;
            println!("pull of {} values in {:?}", values.len(), t.elapsed());
            print_entries(&values);
        }

        if args.subscribe_secs > 0 && !entries.is_empty() {
            let initial = session
                .subscribe(entries.clone())
                .await
                .context("subscribe")?;
            println!(
                "subscribed, {} initial values; listening {} s (Ctrl-C stops)",
                initial.len(),
                args.subscribe_secs
            );
            let deadline = tokio::time::sleep(Duration::from_secs(args.subscribe_secs));
            tokio::pin!(deadline);
            loop {
                tokio::select! {
                    _ = &mut deadline => break,
                    _ = tokio::signal::ctrl_c() => break,
                    event = events.recv() => match event {
                        Some(Event::Push(values)) => { println!("push:"); print_entries(&values); }
                        Some(Event::Closed(reason)) => bail!("session closed by {reason:?}"),
                        None => break,
                    }
                }
            }
        }
        anyhow::Ok(())
    }
    .await;

    // Always try to leave the gateway in a clean state, also after errors.
    let t = Instant::now();
    session.close().await.context("closing")?;
    println!("closed cleanly in {:?}", t.elapsed());
    outcome
}

fn parse_read(index: usize, spec: &str) -> anyhow::Result<RequestEntry> {
    let (ba, info) = spec
        .split_once(':')
        .with_context(|| format!("expected <ba>:<in>, got {spec:?}"))?;
    let bus_address =
        wism_proto::hex::parse_u8(ba).with_context(|| format!("bus address {ba:?}"))?;
    let infonumber: u16 = info
        .parse()
        .with_context(|| format!("info number {info:?}"))?;
    Ok(RequestEntry::Read {
        seq: format!("A;{index}"),
        bus_address,
        infonumbers: vec![infonumber],
        sampling_secs: Some(60),
        service: None,
    })
}

fn print_entries(values: &[ResponseEntry]) {
    for v in values {
        let raw = v
            .value
            .map(|x| format!("0x{x:04X} ({x})"))
            .unwrap_or_else(|| "-".into());
        println!(
            "  ba=0x{:02X} in={:>5} {:?} raw={raw}",
            v.bus_address, v.infonumber, v.state
        );
    }
}

fn cipher<S>(stream: &tokio_openssl::SslStream<S>) -> String {
    stream
        .ssl()
        .current_cipher()
        .map(|c| c.name().to_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_read_spec() {
        let RequestEntry::Read {
            seq,
            bus_address,
            infonumbers,
            ..
        } = parse_read(3, "0x08:10033").unwrap()
        else {
            panic!("not a read");
        };
        assert_eq!(
            (seq.as_str(), bus_address, infonumbers),
            ("A;3", 0x08, vec![10033])
        );
    }

    #[test]
    fn rejects_malformed_read_specs() {
        for spec in [
            "0x08",
            "08:1",
            "zz:1",
            "0x08:",
            "0x08:70000",
            "0x08:-1",
            "0x100:1",
        ] {
            assert!(parse_read(0, spec).is_err(), "{spec}");
        }
    }
}
