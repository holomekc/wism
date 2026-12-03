//! WOLF ISM7 wire protocol: framing and message encoding/decoding. Pure, no I/O.

pub mod frame;
pub mod hex;
pub mod logon;
pub mod message_type;
pub mod system_config;

/// Errors raised while decoding gateway messages.
#[derive(Debug, thiserror::Error)]
pub enum ProtoError {
    #[error("invalid XML: {0}")]
    Xml(#[from] quick_xml::DeError),
    #[error("invalid hex value {0:?}")]
    Hex(String),
}
