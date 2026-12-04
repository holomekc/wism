//! How to reach the gateway; shared by all commands.

use std::path::PathBuf;

use anyhow::Context;
use clap::Args;
use wism_bridge::connect::GatewayConfig;
use wism_gateway::tls::{ClientIdentity, TlsConfig};

#[derive(Args, Clone)]
pub(crate) struct GatewayArgs {
    /// Gateway host or IP.
    #[arg(long, env = "WISM_HOST")]
    pub host: String,
    #[arg(long, env = "WISM_PORT", default_value_t = 9092)]
    pub port: u16,
    /// Gateway password.
    #[arg(long, env = "WISM_PASSWORD", hide_env_values = true)]
    pub password: String,
    /// Client certificate (PKCS#12); default: the official client's certificate built into
    /// wism.
    #[arg(long, env = "WISM_CLIENT_CERT")]
    pub client_cert: Option<PathBuf>,
    /// Password of `--client-cert`.
    #[arg(
        long,
        env = "WISM_CLIENT_CERT_PASSWORD",
        hide_env_values = true,
        requires = "client_cert"
    )]
    pub client_cert_password: Option<String>,
    /// Root CA (PEM) the gateway certificate must chain to; omit to skip verification.
    #[arg(long, env = "WISM_GATEWAY_ROOT")]
    pub gateway_root: Option<PathBuf>,
}

impl GatewayArgs {
    /// Everything needed to connect; reads the certificate files.
    pub(crate) fn config(&self) -> anyhow::Result<GatewayConfig> {
        Ok(GatewayConfig {
            host: self.host.clone(),
            port: self.port,
            password: self.password.clone(),
            tls: self.tls_config()?,
        })
    }

    /// The client certificate and the optional gateway root.
    pub(crate) fn tls_config(&self) -> anyhow::Result<TlsConfig> {
        Ok(TlsConfig {
            identity: self.client_identity()?,
            server_name: "ism7.server".into(),
            trusted_root_pem: self
                .gateway_root
                .as_ref()
                .map(std::fs::read)
                .transpose()
                .context("reading root CA")?,
        })
    }

    fn client_identity(&self) -> anyhow::Result<ClientIdentity> {
        Ok(match &self.client_cert {
            Some(path) => ClientIdentity {
                pkcs12_der: std::fs::read(path).with_context(|| {
                    format!("reading the client certificate {}", path.display())
                })?,
                password: self.client_cert_password.clone().unwrap_or_default(),
            },
            None => ClientIdentity {
                pkcs12_der: wism_data::CLIENT_CERT.to_vec(),
                password: wism_data::CLIENT_CERT_PASSWORD.to_owned(),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        gateway: GatewayArgs,
    }

    fn parse(args: &[&str]) -> Result<GatewayArgs, clap::Error> {
        let base = ["wism", "--host", "gateway.invalid", "--password", "x"];
        Cli::try_parse_from(base.iter().chain(args)).map(|cli| cli.gateway)
    }

    #[test]
    fn uses_the_built_in_client_certificate_by_default() {
        let identity = parse(&[]).unwrap().client_identity().unwrap();
        assert_eq!(identity.pkcs12_der, wism_data::CLIENT_CERT);
        assert_eq!(identity.password, wism_data::CLIENT_CERT_PASSWORD);
        identity.load().unwrap();
    }

    #[test]
    fn reads_a_client_certificate_file_instead() {
        let path = std::env::temp_dir().join(format!("wism-{}-client.p12", std::process::id()));
        std::fs::write(&path, b"not pkcs12").unwrap();
        let args = parse(&[
            "--client-cert",
            path.to_str().unwrap(),
            "--client-cert-password",
            "secret",
        ])
        .unwrap();
        let identity = args.client_identity().unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(identity.pkcs12_der, b"not pkcs12");
        assert_eq!(identity.password, "secret");
    }

    #[test]
    fn a_client_certificate_file_may_have_no_password() {
        let path = std::env::temp_dir().join(format!("wism-{}-nopw.p12", std::process::id()));
        std::fs::write(&path, b"x").unwrap();
        let args = parse(&["--client-cert", path.to_str().unwrap()]).unwrap();
        let identity = args.client_identity().unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(identity.password, "");
    }

    #[test]
    fn a_certificate_password_without_a_certificate_is_an_error() {
        // It would not fit the built-in certificate: say so instead of failing at logon.
        assert!(parse(&["--client-cert-password", "secret"]).is_err());
    }

    #[test]
    fn names_a_missing_client_certificate_file() {
        let args = parse(&["--client-cert", "/nonexistent/client.p12"]).unwrap();
        let error = args.client_identity().unwrap_err();
        assert!(
            format!("{error:#}").contains("/nonexistent/client.p12"),
            "{error:#}"
        );
    }
}
