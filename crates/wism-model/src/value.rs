//! Decoded parameter values.

use std::fmt;

use rust_decimal::Decimal;

/// A decoded value. `Display` renders it exactly like the official client does, which is
/// also the text form used on MQTT.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Number(Decimal),
    Bool(bool),
    /// Dates, times, time programs and other formatted values.
    Text(String),
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            // The official client uses .NET `decimal`, which never prints trailing zeros
            // after rounding (`20`, not `20.0`).
            Self::Number(n) => write!(f, "{}", n.normalize()),
            Self::Bool(true) => f.write_str("True"),
            Self::Bool(false) => f.write_str("False"),
            Self::Text(t) => f.write_str(t),
        }
    }
}
