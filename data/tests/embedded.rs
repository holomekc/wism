//! The data built into wism: the catalog and the client certificate of the official client.

use openssl::nid::Nid;
use wism_gateway::tls::ClientIdentity;

#[test]
fn the_built_in_catalog_is_the_committed_one() {
    let committed = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/catalog.json"))
        .expect("data/catalog.json");
    assert_eq!(wism_data::catalog_json().expect("decompress"), committed);
}

#[test]
fn the_built_in_catalog_loads() {
    let catalog = wism_data::catalog().expect("catalog");
    assert_eq!(catalog.source(), "WOLF Smartset 4.0.7");
    let languages = catalog.languages();
    assert!(
        languages.contains(&"de") && languages.contains(&"en"),
        "{languages:?}"
    );
}

#[test]
fn the_built_in_catalog_is_compressed() {
    assert!(wism_data::CATALOG_DEFLATE.len() < 2_000_000);
}

#[test]
fn the_built_in_client_certificate_loads_with_its_password() {
    let identity = ClientIdentity {
        pkcs12_der: wism_data::CLIENT_CERT.to_vec(),
        password: wism_data::CLIENT_CERT_PASSWORD.to_owned(),
    }
    .load()
    .expect("client certificate");
    let cn = identity
        .cert
        .subject_name()
        .entries_by_nid(Nid::COMMONNAME)
        .find_map(|e| e.data().to_string().ok());
    assert_eq!(cn.as_deref(), Some("pcapp-client-2017"));
}
