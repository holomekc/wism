//! The TLS client must speak what the gateway speaks: TLS 1.2 with static RSA key exchange
//! (`AES256-SHA256`) and a client certificate.

use openssl::asn1::Asn1Time;
use openssl::hash::MessageDigest;
use openssl::pkcs12::Pkcs12;
use openssl::pkey::{PKey, Private};
use openssl::rsa::Rsa;
use openssl::ssl::{SslAcceptor, SslMethod, SslVerifyMode, SslVersion};
use openssl::x509::extension::{BasicConstraints, SubjectAlternativeName};
use openssl::x509::{X509, X509NameBuilder};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use wism_gateway::tls::{ClientIdentity, TlsConfig, connect};

fn cert(cn: &str, key: &PKey<Private>, issuer: Option<(&X509, &PKey<Private>)>) -> X509 {
    let mut name = X509NameBuilder::new().unwrap();
    name.append_entry_by_text("CN", cn).unwrap();
    let name = name.build();
    let mut b = X509::builder().unwrap();
    b.set_version(2).unwrap();
    b.set_subject_name(&name).unwrap();
    b.set_issuer_name(issuer.map(|(c, _)| c.subject_name()).unwrap_or(&name))
        .unwrap();
    b.set_pubkey(key).unwrap();
    b.set_not_before(&Asn1Time::days_from_now(0).unwrap())
        .unwrap();
    b.set_not_after(&Asn1Time::days_from_now(1).unwrap())
        .unwrap();
    match issuer {
        None => {
            let ca = BasicConstraints::new().critical().ca().build().unwrap();
            b.append_extension(ca).unwrap();
        }
        Some((issuer_cert, _)) => {
            let san = SubjectAlternativeName::new()
                .dns(cn)
                .build(&b.x509v3_context(Some(issuer_cert), None))
                .unwrap();
            b.append_extension(san).unwrap();
        }
    }
    b.sign(
        issuer.map(|(_, k)| k).unwrap_or(key),
        MessageDigest::sha256(),
    )
    .unwrap();
    b.build()
}

fn key() -> PKey<Private> {
    PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap()
}

#[tokio::test]
async fn negotiates_tls12_static_rsa_with_a_client_certificate() {
    let ca_key = key();
    let ca = cert("test root", &ca_key, None);
    let server_key = key();
    let server_cert = cert("ism7.server", &server_key, Some((&ca, &ca_key)));
    let client_key = key();
    let client_cert = cert("client", &client_key, Some((&ca, &ca_key)));
    let p12 = Pkcs12::builder()
        .name("client")
        .pkey(&client_key)
        .cert(&client_cert)
        .build2("pw")
        .unwrap();

    let mut acceptor = SslAcceptor::mozilla_intermediate(SslMethod::tls_server()).unwrap();
    acceptor.set_private_key(&server_key).unwrap();
    acceptor.set_certificate(&server_cert).unwrap();
    acceptor
        .set_min_proto_version(Some(SslVersion::TLS1_2))
        .unwrap();
    acceptor
        .set_max_proto_version(Some(SslVersion::TLS1_2))
        .unwrap();
    acceptor
        .set_cipher_list("AES256-SHA256:@SECLEVEL=0")
        .unwrap();
    acceptor.cert_store_mut().add_cert(ca.clone()).unwrap();
    acceptor.set_verify(SslVerifyMode::PEER | SslVerifyMode::FAIL_IF_NO_PEER_CERT);
    let acceptor = acceptor.build();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let ssl = openssl::ssl::Ssl::new(acceptor.context()).unwrap();
        let mut tls = tokio_openssl::SslStream::new(ssl, tcp).unwrap();
        std::pin::Pin::new(&mut tls).accept().await.unwrap();
        let cipher = tls.ssl().current_cipher().unwrap().name().to_owned();
        let peer = tls.ssl().peer_certificate().is_some();
        let mut buf = [0u8; 4];
        tls.read_exact(&mut buf).await.unwrap();
        (cipher, peer, buf)
    });

    let config = TlsConfig {
        identity: ClientIdentity {
            pkcs12_der: p12.to_der().unwrap(),
            password: "pw".into(),
        },
        server_name: "ism7.server".into(),
        trusted_root_pem: Some(ca.to_pem().unwrap()),
    };
    let mut stream = connect("127.0.0.1", port, &config).await.unwrap();
    stream.write_all(b"ping").await.unwrap();
    let (cipher, peer, buf) = server.await.unwrap();
    assert_eq!(cipher, "AES256-SHA256");
    assert!(peer, "client certificate not sent");
    assert_eq!(&buf, b"ping");
}

#[tokio::test]
async fn rejects_a_gateway_certificate_from_another_root() {
    let other_key = key();
    let other = cert("other root", &other_key, None);
    let server_key = key();
    let server_cert = cert("ism7.server", &server_key, None);
    let client_key = key();
    let client_cert = cert("client", &client_key, None);
    let p12 = Pkcs12::builder()
        .name("client")
        .pkey(&client_key)
        .cert(&client_cert)
        .build2("pw")
        .unwrap();

    let mut acceptor = SslAcceptor::mozilla_intermediate(SslMethod::tls_server()).unwrap();
    acceptor.set_private_key(&server_key).unwrap();
    acceptor.set_certificate(&server_cert).unwrap();
    acceptor
        .set_cipher_list("AES256-SHA256:@SECLEVEL=0")
        .unwrap();
    acceptor
        .set_max_proto_version(Some(SslVersion::TLS1_2))
        .unwrap();
    let acceptor = acceptor.build();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let ssl = openssl::ssl::Ssl::new(acceptor.context()).unwrap();
        let mut tls = tokio_openssl::SslStream::new(ssl, tcp).unwrap();
        let _ = std::pin::Pin::new(&mut tls).accept().await;
    });

    let config = TlsConfig {
        identity: ClientIdentity {
            pkcs12_der: p12.to_der().unwrap(),
            password: "pw".into(),
        },
        server_name: "ism7.server".into(),
        trusted_root_pem: Some(other.to_pem().unwrap()),
    };
    assert!(connect("127.0.0.1", port, &config).await.is_err());
}
