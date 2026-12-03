//! How to reach the gateway; shared by all commands.

use std::path::PathBuf;

use anyhow::Context;
use clap::Args;
use wism_bridge::connect::GatewayConfig;
use wism_gateway::tls::{ClientIdentity, TlsConfig};

#[derive(Args, Clone)]
pub struct GatewayArgs {
    /// Gateway host or IP.
    #[arg(long, env = "WISM_HOST")]
    pub host: String,
    #[arg(long, env = "WISM_PORT", default_value_t = 9092)]
    pub port: u16,
    /// Gateway password.
    #[arg(long, env = "WISM_PASSWORD", hide_env_values = true)]
    pub password: String,
    /// Client certificate (PKCS#12).
    #[arg(long, env = "WISM_CLIENT_CERT")]
    pub client_cert: PathBuf,
    #[arg(long, env = "WISM_CLIENT_CERT_PASSWORD", hide_env_values = true)]
    pub client_cert_password: String,
    /// Root CA (PEM) the gateway certificate must chain to; omit to skip verification.
    #[arg(long, env = "WISM_GATEWAY_ROOT")]
    pub gateway_root: Option<PathBuf>,
}

impl GatewayArgs {
    /// Everything needed to connect; reads the certificate files.
    pub fn config(&self) -> anyhow::Result<GatewayConfig> {
        Ok(GatewayConfig {
            host: self.host.clone(),
            port: self.port,
            password: self.password.clone(),
            tls: self.tls_config()?,
        })
    }

    /// The client certificate and the optional gateway root.
    pub fn tls_config(&self) -> anyhow::Result<TlsConfig> {
        Ok(TlsConfig {
            identity: ClientIdentity {
                pkcs12_der: std::fs::read(&self.client_cert)
                    .context("reading client certificate")?,
                password: self.client_cert_password.clone(),
            },
            server_name: "ism7.server".into(),
            trusted_root_pem: self
                .gateway_root
                .as_ref()
                .map(std::fs::read)
                .transpose()
                .context("reading root CA")?,
        })
    }
}
