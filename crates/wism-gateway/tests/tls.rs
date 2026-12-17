//! The TLS client must speak what the gateways speak: TLS 1.2 with a client certificate, either
//! static RSA key exchange (`AES256-SHA256`, firmware before 5.20) or ECDHE (WOLF Link firmware
//! 5.20 and later). It verifies the gateway certificate like the
//! official client: chain to the given root, name `ism7.server`, validity period.
//!
//! The certificates here come from a test CA generated per test, never the WOLF one.

#![allow(clippy::unwrap_used, clippy::panic)]

use openssl::asn1::Asn1Time;
use openssl::hash::MessageDigest;
use openssl::pkcs12::Pkcs12;
use openssl::pkey::{PKey, Private};
use openssl::rsa::Rsa;
use openssl::ssl::{SslAcceptor, SslMethod, SslVerifyMode, SslVersion};
use openssl::x509::extension::BasicConstraints;
use openssl::x509::{X509, X509NameBuilder};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use wism_gateway::tls::{ClientIdentity, SERVER_NAME, TlsConfig, TlsError, connect};

const DAY: i64 = 24 * 60 * 60;

/// A certificate as the test server presents it.
struct Spec<'a> {
    cn: &'a str,
    /// Validity in days relative to now.
    valid: (i64, i64),
    digest: MessageDigest,
}

impl Spec<'_> {
    /// Like the gateway's: the name only in the subject CN, no subjectAltName.
    fn gateway() -> Self {
        Spec {
            cn: SERVER_NAME,
            valid: (-1, 1),
            digest: MessageDigest::sha256(),
        }
    }
}

fn key(bits: u32) -> PKey<Private> {
    PKey::from_rsa(Rsa::generate(bits).unwrap()).unwrap()
}

fn time(days: i64) -> Asn1Time {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    Asn1Time::from_unix(i64::try_from(now).unwrap() + days * DAY).unwrap()
}

fn cert(spec: &Spec<'_>, key: &PKey<Private>, issuer: Option<(&X509, &PKey<Private>)>) -> X509 {
    let mut name = X509NameBuilder::new().unwrap();
    name.append_entry_by_text("CN", spec.cn).unwrap();
    let name = name.build();
    let mut b = X509::builder().unwrap();
    b.set_version(2).unwrap();
    b.set_subject_name(&name).unwrap();
    b.set_issuer_name(issuer.map_or(&*name, |(c, _)| c.subject_name()))
        .unwrap();
    b.set_pubkey(key).unwrap();
    b.set_not_before(&time(spec.valid.0)).unwrap();
    b.set_not_after(&time(spec.valid.1)).unwrap();
    if issuer.is_none() {
        let ca = BasicConstraints::new().critical().ca().build().unwrap();
        b.append_extension(ca).unwrap();
    }
    b.sign(issuer.map_or(key, |(_, k)| k), spec.digest).unwrap();
    b.build()
}

struct Ca {
    cert: X509,
    key: PKey<Private>,
}

impl Ca {
    fn new(cn: &str) -> Self {
        let key = key(2048);
        let spec = Spec {
            cn,
            valid: (-1, 365),
            ..Spec::gateway()
        };
        Ca {
            cert: cert(&spec, &key, None),
            key,
        }
    }

    fn issue(&self, spec: &Spec<'_>, key: &PKey<Private>) -> X509 {
        cert(spec, key, Some((&self.cert, &self.key)))
    }

    fn pem(&self) -> Vec<u8> {
        self.cert.to_pem().unwrap()
    }
}

fn client_identity(ca: &Ca) -> ClientIdentity {
    let client_key = key(2048);
    let client_cert = ca.issue(
        &Spec {
            cn: "client",
            ..Spec::gateway()
        },
        &client_key,
    );
    let p12 = Pkcs12::builder()
        .name("client")
        .pkey(&client_key)
        .cert(&client_cert)
        .build2("pw")
        .unwrap();
    ClientIdentity {
        pkcs12_der: p12.to_der().unwrap(),
        password: "pw".into(),
    }
}

fn config(identity: ClientIdentity, root: Option<Vec<u8>>) -> TlsConfig {
    TlsConfig {
        identity,
        server_name: SERVER_NAME.into(),
        trusted_root_pem: root,
    }
}

/// What the test server saw of one connection.
struct Seen {
    cipher: String,
    client_cert: bool,
    data: [u8; 4],
}

/// The only cipher of gateways with firmware before 5.20.
const STATIC_RSA: &str = "AES256-SHA256";

/// The TLS 1.2 ciphers that a WOLF Link with firmware 5.20 accepts (probed on a real gateway);
/// it no longer accepts [`STATIC_RSA`].
const FIRMWARE_5_20: [&str; 4] = [
    "ECDHE-RSA-AES256-GCM-SHA384",
    "ECDHE-RSA-AES128-GCM-SHA256",
    "ECDHE-RSA-AES256-SHA384",
    "ECDHE-RSA-AES128-SHA256",
];

/// A server with the gateway's TLS settings on a local port, offering only `ciphers`. It
/// requires a client certificate issued by `client_ca`.
async fn gateway_like_server(
    cert: X509,
    key: PKey<Private>,
    client_ca: &X509,
    ciphers: &str,
) -> (u16, tokio::task::JoinHandle<Option<Seen>>) {
    let mut acceptor = SslAcceptor::mozilla_intermediate(SslMethod::tls_server()).unwrap();
    // The security level first: it also limits the certificates the server may use.
    acceptor
        .set_min_proto_version(Some(SslVersion::TLS1_2))
        .unwrap();
    acceptor
        .set_max_proto_version(Some(SslVersion::TLS1_2))
        .unwrap();
    acceptor
        .set_cipher_list(&format!("{ciphers}:@SECLEVEL=0"))
        .unwrap();
    acceptor.set_private_key(&key).unwrap();
    acceptor.set_certificate(&cert).unwrap();
    acceptor
        .cert_store_mut()
        .add_cert(client_ca.clone())
        .unwrap();
    acceptor.set_verify(SslVerifyMode::PEER | SslVerifyMode::FAIL_IF_NO_PEER_CERT);
    let acceptor = acceptor.build();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let ssl = openssl::ssl::Ssl::new(acceptor.context()).unwrap();
        let mut tls = tokio_openssl::SslStream::new(ssl, tcp).unwrap();
        std::pin::Pin::new(&mut tls).accept().await.ok()?;
        let cipher = tls.ssl().current_cipher().unwrap().name().to_owned();
        let client_cert = tls.ssl().peer_certificate().is_some();
        let mut data = [0u8; 4];
        tls.read_exact(&mut data).await.ok()?;
        Some(Seen {
            cipher,
            client_cert,
            data,
        })
    });
    (port, server)
}

/// Connects to a server presenting `spec`, issued by `issuer`, while trusting `root`.
async fn connect_to(
    issuer: &Ca,
    spec: &Spec<'_>,
    server_key: PKey<Private>,
    root: Option<Vec<u8>>,
) -> Result<Seen, TlsError> {
    connect_with_ciphers(issuer, spec, server_key, root, STATIC_RSA).await
}

/// Like [`connect_to`], to a server that offers only `ciphers`.
async fn connect_with_ciphers(
    issuer: &Ca,
    spec: &Spec<'_>,
    server_key: PKey<Private>,
    root: Option<Vec<u8>>,
    ciphers: &str,
) -> Result<Seen, TlsError> {
    let server_cert = issuer.issue(spec, &server_key);
    let (port, server) = gateway_like_server(server_cert, server_key, &issuer.cert, ciphers).await;
    let mut stream = connect("127.0.0.1", port, &config(client_identity(issuer), root)).await?;
    stream.write_all(b"ping").await.unwrap();
    Ok(server.await.unwrap().unwrap())
}

fn assert_untrusted(result: Result<Seen, TlsError>, reason: &str) {
    match result {
        Err(e @ TlsError::Untrusted(_)) => {
            let message = e.to_string();
            assert!(message.contains("certificate not trusted"), "{message}");
            assert!(message.contains(reason), "{message}");
        }
        Err(e) => panic!("expected an untrusted certificate, got {e}"),
        Ok(_) => panic!("expected an untrusted certificate, connected"),
    }
}

#[tokio::test]
async fn negotiates_tls12_static_rsa_with_a_client_certificate() {
    let ca = Ca::new("test root");
    let seen = connect_to(&ca, &Spec::gateway(), key(2048), Some(ca.pem()))
        .await
        .unwrap();
    assert_eq!(seen.cipher, STATIC_RSA);
    assert!(seen.client_cert, "client certificate not sent");
    assert_eq!(&seen.data, b"ping");
}

#[tokio::test]
async fn negotiates_each_ecdhe_cipher_of_firmware_5_20_with_a_client_certificate() {
    let ca = Ca::new("test root");
    for cipher in FIRMWARE_5_20 {
        let seen = connect_with_ciphers(&ca, &Spec::gateway(), key(2048), Some(ca.pem()), cipher)
            .await
            .unwrap_or_else(|e| panic!("{cipher}: {e}"));
        assert_eq!(seen.cipher, cipher);
        assert!(seen.client_cert, "{cipher}: client certificate not sent");
        assert_eq!(&seen.data, b"ping");
    }
}

#[tokio::test]
async fn verifies_old_key_sizes_and_sha1_with_ecdhe_too() {
    let ca = Ca::new("test root");
    let spec = Spec {
        digest: MessageDigest::sha1(),
        ..Spec::gateway()
    };
    connect_with_ciphers(&ca, &spec, key(1024), Some(ca.pem()), FIRMWARE_5_20[3])
        .await
        .unwrap();
}

#[tokio::test]
async fn accepts_a_certificate_for_ism7_server_from_the_root() {
    // Connected by IP: the name checked is `ism7.server`, not the address.
    let ca = Ca::new("test root");
    connect_to(&ca, &Spec::gateway(), key(2048), Some(ca.pem()))
        .await
        .unwrap();
}

#[tokio::test]
async fn rejects_a_certificate_for_another_name() {
    let ca = Ca::new("test root");
    let spec = Spec {
        cn: "127.0.0.1",
        ..Spec::gateway()
    };
    let result = connect_to(&ca, &spec, key(2048), Some(ca.pem())).await;
    assert_untrusted(result, "hostname mismatch");
}

#[tokio::test]
async fn rejects_an_expired_certificate() {
    let ca = Ca::new("test root");
    let spec = Spec {
        valid: (-3, -1),
        ..Spec::gateway()
    };
    let result = connect_to(&ca, &spec, key(2048), Some(ca.pem())).await;
    assert_untrusted(result, "expired");
}

#[tokio::test]
async fn rejects_a_certificate_that_is_not_valid_yet() {
    // A Raspberry Pi without a real-time clock may run with a wrong clock after boot: the
    // error says so, and the supervisor retries.
    let ca = Ca::new("test root");
    let spec = Spec {
        valid: (1, 3),
        ..Spec::gateway()
    };
    let result = connect_to(&ca, &spec, key(2048), Some(ca.pem())).await;
    assert_untrusted(result, "not yet valid");
}

#[tokio::test]
async fn rejects_a_certificate_from_another_root() {
    let ca = Ca::new("test root");
    let other = Ca::new("other root");
    let result = connect_to(&ca, &Spec::gateway(), key(2048), Some(other.pem())).await;
    // The test server sends its CA along, which is not the trusted one.
    assert_untrusted(result, "self-signed certificate in certificate chain");
}

#[tokio::test]
async fn rejects_a_self_signed_certificate() {
    let ca = Ca::new("test root");
    let server_key = key(2048);
    let self_signed = cert(&Spec::gateway(), &server_key, None);
    let (port, _server) = gateway_like_server(self_signed, server_key, &ca.cert, STATIC_RSA).await;
    let result = connect(
        "127.0.0.1",
        port,
        &config(client_identity(&ca), Some(ca.pem())),
    )
    .await
    .map(|_| unreachable!());
    assert_untrusted(result, "self-signed");
}

/// Set in the child process of [`trusts_only_the_given_root_not_the_system_store`]: the
/// directory of the CA that `SSL_CERT_FILE` points to.
const CHILD_CA_DIR: &str = "WISM_TEST_SYSTEM_CA_DIR";

#[tokio::test]
async fn trusts_only_the_given_root_not_the_system_store() {
    // OpenSSL reads `SSL_CERT_FILE` as system store, so the check runs in a child process of
    // this test binary, with a test CA as the "system" store.
    if let Some(dir) = std::env::var_os(CHILD_CA_DIR) {
        let dir = std::path::PathBuf::from(dir);
        let ca = Ca {
            cert: X509::from_pem(&std::fs::read(dir.join("ca.pem")).unwrap()).unwrap(),
            key: PKey::private_key_from_pem(&std::fs::read(dir.join("ca.key")).unwrap()).unwrap(),
        };
        let other = Ca::new("other root");
        let result = connect_to(&ca, &Spec::gateway(), key(2048), Some(other.pem())).await;
        // The test server sends its CA along, which is not the trusted one.
        assert_untrusted(result, "self-signed certificate in certificate chain");
        return;
    }
    let dir = std::env::temp_dir().join(format!("wism-system-ca-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ca = Ca::new("system root");
    std::fs::write(dir.join("ca.pem"), ca.pem()).unwrap();
    std::fs::write(
        dir.join("ca.key"),
        ca.key.private_key_to_pem_pkcs8().unwrap(),
    )
    .unwrap();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "trusts_only_the_given_root_not_the_system_store"])
        .env("SSL_CERT_FILE", dir.join("ca.pem"))
        .env(CHILD_CA_DIR, &dir)
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[tokio::test]
async fn verifies_old_key_sizes_and_sha1_at_the_gateways_security_level() {
    // The gateway's cipher needs @SECLEVEL=0; verification must not reject what that level
    // allows, e.g. a 1024-bit key signed with SHA-1.
    let ca = Ca::new("test root");
    let spec = Spec {
        digest: MessageDigest::sha1(),
        ..Spec::gateway()
    };
    connect_to(&ca, &spec, key(1024), Some(ca.pem()))
        .await
        .unwrap();
}

#[tokio::test]
async fn without_a_root_any_certificate_is_accepted() {
    let ca = Ca::new("test root");
    let spec = Spec {
        cn: "elsewhere",
        valid: (-3, -1),
        ..Spec::gateway()
    };
    connect_to(&ca, &spec, key(2048), None).await.unwrap();
}

#[tokio::test]
async fn a_root_file_without_a_certificate_is_an_error() {
    let ca = Ca::new("test root");
    let result = connect(
        "127.0.0.1",
        9,
        &config(client_identity(&ca), Some(b"not a certificate".to_vec())),
    )
    .await;
    assert!(matches!(result, Err(TlsError::NoRoot)), "{result:?}");
}
