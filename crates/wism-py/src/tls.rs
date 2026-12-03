//! The OpenSSL built into the extension, which the gateways need: TLS 1.2 with static RSA
//! and client certificates that only the legacy provider can read.

use std::time::Duration;

use pyo3::prelude::*;
use tokio::io::AsyncWriteExt;
use wism_gateway::tls::{self, ClientIdentity, TlsConfig};

use crate::errors::TlsError;

/// Name the gateway certificates are issued for, also sent as SNI.
pub(crate) const SERVER_NAME: &str = "ism7.server";

/// How long closing waits for the gateway, as `SessionConfig::close_timeout`.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

/// Reads a PKCS#12 client certificate and returns its subject common name.
#[pyfunction]
pub(crate) fn load_identity(pkcs12: Vec<u8>, password: String) -> PyResult<String> {
    let identity = ClientIdentity {
        pkcs12_der: pkcs12,
        password,
    }
    .load()
    .map_err(|e| TlsError::new_err(e.to_string()))?;
    identity
        .cert
        .subject_name()
        .entries_by_nid(openssl::nid::Nid::COMMONNAME)
        .next()
        .and_then(|cn| cn.data().to_string().ok())
        .ok_or_else(|| TlsError::new_err("certificate has no common name"))
}

/// The client certificate of the official WOLF client, built into wism, and its password:
/// `(pkcs12, password)`. The gateways only accept clients that present it.
#[pyfunction]
pub(crate) fn default_client_cert() -> (&'static [u8], &'static str) {
    (wism_data::CLIENT_CERT, wism_data::CLIENT_CERT_PASSWORD)
}

/// Version of the OpenSSL linked into the extension.
#[pyfunction]
pub(crate) fn openssl_version() -> &'static str {
    openssl::version::version()
}

/// Connects with the gateway's TLS settings and returns the negotiated cipher, then closes.
/// A spike for the asyncio bridge; `Gateway.connect` will replace it.
///
/// The connection runs in its own task: cancelling the Python await (timeouts, unloads) only
/// stops waiting, while the task still closes the connection cleanly.
#[pyfunction]
pub(crate) fn handshake(
    py: Python<'_>,
    host: String,
    port: u16,
    pkcs12: Vec<u8>,
    password: String,
) -> PyResult<Bound<'_, PyAny>> {
    let config = TlsConfig {
        identity: ClientIdentity {
            pkcs12_der: pkcs12,
            password,
        },
        server_name: SERVER_NAME.to_owned(),
        trusted_root_pem: None,
    };
    let task = pyo3_async_runtimes::tokio::get_runtime().spawn(async move {
        let mut stream = tls::connect(&host, port, &config)
            .await
            .map_err(|e| e.to_string())?;
        let cipher = stream
            .ssl()
            .current_cipher()
            .map(|c| c.name().to_owned())
            .unwrap_or_default();
        // Close cleanly (TLS close_notify, then FIN): gateways can lock up after unclean
        // disconnects. A peer that already hung up is no error here.
        let _ = tokio::time::timeout(CLOSE_TIMEOUT, stream.shutdown()).await;
        Ok::<_, String>(cipher)
    });
    pyo3_async_runtimes::tokio::future_into_py(py, async move {
        match task.await {
            Ok(result) => result.map_err(TlsError::new_err),
            Err(e) => Err(TlsError::new_err(e.to_string())),
        }
    })
}
