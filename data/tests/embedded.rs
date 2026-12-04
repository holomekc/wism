//! The data built into wism: the catalog and the client certificate of the official client.

use openssl::nid::Nid;
use wism_gateway::tls::ClientIdentity;
use wism_model::catalog::Languages;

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
fn the_built_in_catalog_loads_with_one_language() {
    let catalog = wism_data::catalog_with(Languages::Preferred(&["fr"])).expect("catalog");
    assert_eq!(catalog.language(), Some("fr"));
    assert_eq!(
        catalog.translate("Betriebsart", "fr"),
        "Mode fonctionnement:"
    );
    assert!(!catalog.loaded("en"));
    let all = wism_data::catalog().expect("catalog");
    assert_eq!(catalog.languages(), all.languages());
    assert_eq!(catalog.devices(), all.devices());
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

#[test]
fn the_built_in_gateway_root_is_the_self_signed_lucon_root() {
    let roots = openssl::x509::X509::stack_from_pem(wism_data::GATEWAY_ROOT).expect("PEM");
    let [root] = roots.as_slice() else {
        panic!("expected one certificate, got {}", roots.len());
    };
    let cn = |name: &openssl::x509::X509NameRef| {
        name.entries_by_nid(Nid::COMMONNAME)
            .find_map(|e| e.data().to_string().ok())
    };
    assert_eq!(
        cn(root.subject_name()).as_deref(),
        Some("LuCon Root CA (direct)")
    );
    assert_eq!(cn(root.issuer_name()), cn(root.subject_name()));
    let key = root.public_key().expect("public key");
    assert!(root.verify(&key).expect("signature"), "not self-signed");
    let until = openssl::asn1::Asn1Time::from_str("20350413000000Z").expect("time");
    assert!(root.not_after() > until, "{}", root.not_after());
}
