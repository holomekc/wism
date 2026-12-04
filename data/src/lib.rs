//! Data from the official WOLF software that wism needs, built in so that neither the binary
//! nor the Python extension needs files from the user. See `data/README.md` for the sources.

use std::io::{self, BufReader, Read};

use miniz_oxide::inflate::stream::{InflateState, inflate};
use miniz_oxide::{DataFormat, MZError, MZFlush, MZStatus};
use wism_model::catalog::{Catalog, CatalogError, Languages};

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

/// The translation keys of the Home Assistant integration (`data/translation-keys.json`, see
/// `wism_bridge::translation::Registry`), generated with `tools/wism-translations`.
pub const TRANSLATION_KEYS: &str = include_str!("../translation-keys.json");

#[derive(Debug, thiserror::Error)]
pub enum DataError {
    #[error("the built-in catalog is corrupt: {0}")]
    Corrupt(String),
    #[error("the built-in catalog does not load: {0}")]
    Catalog(#[from] CatalogError),
}

/// The built-in catalog as JSON.
pub fn catalog_json() -> Result<String, DataError> {
    let mut json = String::new();
    Inflater::new(CATALOG_DEFLATE)
        .read_to_string(&mut json)
        .map_err(|e| DataError::Corrupt(e.to_string()))?;
    Ok(json)
}

/// The built-in catalog with every language. Takes a moment (megabytes of JSON).
pub fn catalog() -> Result<Catalog, DataError> {
    catalog_with(Languages::All)
}

/// The built-in catalog with the given translations, inflated while it is parsed.
pub fn catalog_with(languages: Languages<'_>) -> Result<Catalog, DataError> {
    let reader = BufReader::with_capacity(32 * 1024, Inflater::new(CATALOG_DEFLATE));
    Catalog::from_reader(reader, languages).map_err(|e| match e {
        CatalogError::Json(e) if e.is_io() => DataError::Corrupt(e.to_string()),
        e => DataError::Catalog(e),
    })
}

/// Inflates raw DEFLATE data while it is read.
struct Inflater {
    input: &'static [u8],
    state: Box<InflateState>,
    done: bool,
}

impl Inflater {
    fn new(input: &'static [u8]) -> Self {
        Self {
            input,
            state: InflateState::new_boxed(DataFormat::Raw),
            done: false,
        }
    }
}

impl Read for Inflater {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.done || out.is_empty() {
            return Ok(0);
        }
        loop {
            let result = inflate(&mut self.state, self.input, out, MZFlush::None);
            self.input = &self.input[result.bytes_consumed..];
            match result.status {
                Ok(MZStatus::StreamEnd) => {
                    self.done = true;
                    return Ok(result.bytes_written);
                }
                Ok(_) if result.bytes_written > 0 => return Ok(result.bytes_written),
                // Read a block header or the like: go on.
                Ok(_) => {}
                Err(MZError::Buf) => {
                    return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "truncated"));
                }
                Err(e) => return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{e:?}"))),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inflate_all(input: &'static [u8]) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        // A small buffer: many reads, each continuing the stream.
        let mut reader = BufReader::with_capacity(7, Inflater::new(input));
        reader.read_to_end(&mut out)?;
        Ok(out)
    }

    #[test]
    fn inflates_in_small_reads() {
        let json = inflate_all(CATALOG_DEFLATE).unwrap();
        assert_eq!(json, catalog_json().unwrap().into_bytes());
    }

    #[test]
    fn reports_truncated_or_corrupt_data() {
        let truncated = &CATALOG_DEFLATE[..CATALOG_DEFLATE.len() / 2];
        assert_eq!(
            inflate_all(truncated).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        assert_eq!(
            inflate_all(&[0xFF; 16]).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
}
