//! WOLF ISM7 wire protocol: framing and message encoding/decoding. Pure, no I/O.

pub mod bundle;
pub mod frame;
pub mod hex;
pub mod ism_config;
pub mod keep_alive;
pub mod logon;
pub mod message_type;
pub mod system_config;

/// Errors raised while decoding gateway messages.
#[derive(Debug, thiserror::Error)]
pub enum ProtoError {
    #[error("invalid XML: {0}")]
    Xml(#[from] quick_xml::DeError),
    #[error("malformed message: {0}")]
    Malformed(String),
    #[error("invalid hex value {0:?}")]
    Hex(String),
}
