//! TLS transport to the gateway.
//!
//! ISM7 and WOLF Link gateways speak TLS 1.2 only and require a client certificate. Firmware
//! before 5.20 offers static RSA key exchange only (`TLS_RSA_WITH_AES_256_CBC_SHA256`); WOLF
//! Link firmware 5.20 offers ECDHE only. The client offers both, so gateways keep working
//! across firmware updates. rustls does not implement static RSA, hence OpenSSL.

use std::pin::Pin;
use std::time::Duration;

use openssl::pkcs12::Pkcs12;
use openssl::pkey::{PKey, Private};
use openssl::ssl::{SslConnector, SslMethod, SslVerifyMode, SslVersion};
use openssl::x509::store::X509StoreBuilder;
use openssl::x509::{X509, X509VerifyResult};
use tokio::net::TcpStream;
use tokio_openssl::SslStream;

/// Client certificate presented to the gateway.
#[derive(Clone)]
pub struct ClientIdentity {
    pub pkcs12_der: Vec<u8>,
    pub password: String,
}

/// Private key and certificates read from a [`ClientIdentity`].
pub struct LoadedIdentity {
    pub key: PKey<Private>,
    pub cert: X509,
    pub chain: Vec<X509>,
}

impl std::fmt::Debug for LoadedIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadedIdentity").finish_non_exhaustive()
    }
}

impl ClientIdentity {
    pub fn load(&self) -> Result<LoadedIdentity, TlsError> {
        let pkcs12 = Pkcs12::from_der(&self.pkcs12_der)?;
        let parsed = match pkcs12.parse2(&self.password) {
            Ok(parsed) => parsed,
            // Older exports (also the official WOLF client certificate) use RC2-40, which
            // OpenSSL 3 only decrypts with the legacy provider. Load it on demand only.
            Err(_) if enable_legacy_algorithms() => pkcs12.parse2(&self.password)?,
            Err(e) => return Err(e.into()),
        };
        Ok(LoadedIdentity {
            key: parsed.pkey.ok_or(TlsError::Identity("private key"))?,
            cert: parsed.cert.ok_or(TlsError::Identity("certificate"))?,
            chain: parsed.ca.into_iter().flatten().collect(),
        })
    }
}

impl std::fmt::Debug for ClientIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientIdentity").finish_non_exhaustive()
    }
}

/// Name the gateway certificates are issued for. The official client connects by address and
/// expects this name, whatever the host is called.
pub const SERVER_NAME: &str = "ism7.server";

#[derive(Debug, Clone)]
pub struct TlsConfig {
    pub identity: ClientIdentity,
    /// Name the gateway certificate must be issued for ([`SERVER_NAME`]), also sent as SNI.
    pub server_name: String,
    /// Root CA (PEM) the gateway certificate must chain to, the only one trusted; `None`
    /// disables verification. Revocation is not checked, as in the official client.
    pub trusted_root_pem: Option<Vec<u8>>,
}

#[derive(Debug, thiserror::Error)]
pub enum TlsError {
    #[error("connect failed: {0}")]
    Connect(#[from] std::io::Error),
    #[error("connect timed out")]
    ConnectTimeout,
    #[error("TLS setup failed: {0}")]
    Setup(#[from] openssl::error::ErrorStack),
    #[error("TLS handshake failed: {0}")]
    Handshake(#[from] openssl::ssl::Error),
    #[error("client certificate has no {0}")]
    Identity(&'static str),
    /// Not issued by the trusted root, for another name, expired or not valid yet (a wrong
    /// clock, e.g. on a device without a real-time clock right after boot).
    #[error("gateway certificate not trusted: {0}")]
    Untrusted(X509VerifyResult),
    #[error("the gateway root CA contains no certificate")]
    NoRoot,
}

/// Timeout for TCP connect and TLS handshake each, as in the official client.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

pub async fn connect(
    host: &str,
    port: u16,
    config: &TlsConfig,
) -> Result<SslStream<TcpStream>, TlsError> {
    let connector = connector(config)?;
    let tcp = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect((host, port)))
        .await
        .map_err(|_| TlsError::ConnectTimeout)??;
    tcp.set_nodelay(true)?;
    let mut ssl = connector.configure()?;
    ssl.set_use_server_name_indication(true);
    ssl.set_verify_hostname(config.trusted_root_pem.is_some());
    let ssl = ssl.into_ssl(&config.server_name)?;
    let mut stream = SslStream::new(ssl, tcp)?;
    let handshake = tokio::time::timeout(CONNECT_TIMEOUT, Pin::new(&mut stream).connect())
        .await
        .map_err(|_| TlsError::ConnectTimeout)?;
    if let Err(e) = handshake {
        let verified = stream.ssl().verify_result();
        return Err(
            if config.trusted_root_pem.is_some() && verified != X509VerifyResult::OK {
                TlsError::Untrusted(verified)
            } else {
                e.into()
            },
        );
    }
    Ok(stream)
}

/// ECDHE for WOLF Link firmware 5.20 and later (what it accepts, strongest first), static
/// RSA for older firmware. Static RSA is below OpenSSL's default security level.
const CIPHERS: &str = "ECDHE-RSA-AES256-GCM-SHA384:ECDHE-RSA-AES128-GCM-SHA256:\
                       ECDHE-RSA-AES256-SHA384:ECDHE-RSA-AES128-SHA256:\
                       AES256-SHA256:@SECLEVEL=0";

fn connector(config: &TlsConfig) -> Result<SslConnector, TlsError> {
    let mut b = SslConnector::builder(SslMethod::tls_client())?;
    b.set_min_proto_version(Some(SslVersion::TLS1_2))?;
    b.set_max_proto_version(Some(SslVersion::TLS1_2))?;
    b.set_cipher_list(CIPHERS)?;

    let identity = config.identity.load()?;
    b.set_private_key(&identity.key)?;
    b.set_certificate(&identity.cert)?;
    for extra in identity.chain {
        b.add_extra_chain_cert(extra)?;
    }

    match &config.trusted_root_pem {
        Some(pem) => {
            // Only this root: a fresh store instead of the system one the builder loaded.
            // The security level of the cipher list (0) applies to the chain as well, so old
            // keys and signatures of the gateway's certificate still verify.
            let roots = X509::stack_from_pem(pem)?;
            if roots.is_empty() {
                return Err(TlsError::NoRoot);
            }
            let mut store = X509StoreBuilder::new()?;
            for root in roots {
                store.add_cert(root)?;
            }
            b.set_cert_store(store.build());
            b.set_verify(SslVerifyMode::PEER);
        }
        None => b.set_verify(SslVerifyMode::NONE),
    }
    Ok(b.build())
}

/// Loads OpenSSL's legacy provider (keeping the default one) once per process.
/// Returns whether it is available.
fn enable_legacy_algorithms() -> bool {
    use openssl::provider::Provider;
    use std::sync::OnceLock;
    static LEGACY: OnceLock<Option<Provider>> = OnceLock::new();
    LEGACY
        .get_or_init(|| Provider::try_load(None, "legacy", true).ok())
        .is_some()
}
