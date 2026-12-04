//! Data from the official WOLF software that wism needs, built in so that neither the binary
//! nor the Python extension needs files from the user. See `data/README.md` for the sources.

use wism_model::catalog::{Catalog, CatalogError};

/// `data/catalog.json`, compressed with DEFLATE at build time.
pub const CATALOG_DEFLATE: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/catalog.json.deflate"));

/// The PKCS#12 client certificate of the official WOLF client (`data/client.pfx`). The
/// gateways only accept TLS clients that present it.
pub const CLIENT_CERT: &[u8] = include_bytes!("../client.pfx");

/// Password of [`CLIENT_CERT`]: the published copy is stored without one.
pub const CLIENT_CERT_PASSWORD: &str = "";

/// The root CA of the gateway certificates (`data/gateway-root.pem`, PEM), which the official
/// client verifies them against.
pub const GATEWAY_ROOT: &[u8] = include_bytes!("../gateway-root.pem");

#[derive(Debug, thiserror::Error)]
pub enum DataError {
    #[error("the built-in catalog is corrupt: {0}")]
    Corrupt(String),
    #[error("the built-in catalog does not load: {0}")]
    Catalog(#[from] CatalogError),
}

/// The built-in catalog as JSON.
pub fn catalog_json() -> Result<String, DataError> {
    let json = miniz_oxide::inflate::decompress_to_vec(CATALOG_DEFLATE)
        .map_err(|e| DataError::Corrupt(e.to_string()))?;
    String::from_utf8(json).map_err(|e| DataError::Corrupt(e.to_string()))
}

/// The built-in catalog, loaded. Takes a moment (megabytes of JSON).
pub fn catalog() -> Result<Catalog, DataError> {
    Ok(Catalog::from_json(&catalog_json()?)?)
}
