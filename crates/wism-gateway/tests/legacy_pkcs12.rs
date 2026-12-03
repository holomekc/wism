//! Client certificates exported by older tools (including the one shipped with the official
//! WOLF software) are PKCS#12 files encrypted with RC2-40, which OpenSSL 3 only reads with
//! its legacy provider. This lives in its own test binary because providers are process-wide.

use wism_gateway::tls::ClientIdentity;

#[test]
fn reads_an_rc2_encrypted_pkcs12_identity() {
    let identity = ClientIdentity {
        pkcs12_der: include_bytes!("fixtures/legacy-rc2-client.p12").to_vec(),
        password: "test".into(),
    };
    let loaded = identity.load().expect("legacy PKCS#12 should load");
    assert!(loaded.key.rsa().is_ok());
    let cn = loaded
        .cert
        .subject_name()
        .entries()
        .next()
        .unwrap()
        .data()
        .to_string()
        .unwrap();
    assert_eq!(cn, "wism legacy test client");
}

#[test]
fn reports_a_wrong_password() {
    let identity = ClientIdentity {
        pkcs12_der: include_bytes!("fixtures/legacy-rc2-client.p12").to_vec(),
        password: "wrong".into(),
    };
    assert!(identity.load().is_err());
}
