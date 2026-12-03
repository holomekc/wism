//! Validating and encoding writes.

use rust_decimal::Decimal;
use wism_model::convert::{ConvertError, Converter, Numeric16Kind};
use wism_model::value::Value;
use wism_proto::bundle::RequestEntry;

/// What a parameter accepts.
#[derive(Debug, Clone, PartialEq)]
pub enum Rule {
    ReadOnly,
    /// Numbers; bounds that the data defines through other parameters are left open.
    Range {
        min: Option<Decimal>,
        max: Option<Decimal>,
        step: Option<Decimal>,
    },
    /// Option key with all texts that name it (German and translations).
    Options(Vec<(i64, Vec<String>)>),
    OnOff,
}

/// Where and how a parameter is written.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    /// Write bus address (differs from the read address for some devices).
    pub bus_address: u8,
    pub service: Option<u16>,
    pub telegrams: Vec<u16>,
    pub converter: Converter,
    pub rule: Rule,
}

#[derive(Debug, thiserror::Error)]
pub enum CommandError {
    #[error("parameter is read-only")]
    ReadOnly,
    #[error("not a valid value: {0:?}")]
    Invalid(String),
    #[error("{0} is out of range")]
    OutOfRange(Decimal),
    #[error("{0} is not a multiple of the step")]
    Step(Decimal),
    #[error("{0} cannot be stored exactly")]
    Precision(Decimal),
    #[error("unknown option {0:?}")]
    UnknownOption(String),
    #[error("converter produced {bytes} bytes for {telegrams} telegram(s)")]
    Layout { bytes: usize, telegrams: usize },
    #[error(transparent)]
    Convert(#[from] ConvertError),
}

impl Target {
    /// Whether the converter keeps the number as it is (no rounding or truncation).
    fn stores_exactly(&self, value: Decimal) -> Result<bool, CommandError> {
        let bytes = self.converter.encode(&value.to_string())?;
        let stored = match self.converter.decode(&bytes)? {
            Some(Value::Number(n)) => Some(n),
            Some(Value::Bool(b)) => Some(Decimal::from(u8::from(b))),
            Some(Value::Text(t)) => t.parse::<Decimal>().ok(),
            None => None,
        };
        Ok(stored == Some(value))
    }

    /// Write entries for a payload received over MQTT.
    pub fn encode(&self, payload: &str) -> Result<Vec<RequestEntry>, CommandError> {
        let input = payload.trim();
        let normalized = match &self.rule {
            Rule::ReadOnly => return Err(CommandError::ReadOnly),
            Rule::Range { min, max, step } => {
                let value: Decimal = input
                    .parse()
                    .map_err(|_| CommandError::Invalid(input.to_owned()))?;
                if min.is_some_and(|m| value < m) || max.is_some_and(|m| value > m) {
                    return Err(CommandError::OutOfRange(value));
                }
                if let Some(step) = step.filter(|s| !s.is_zero()) {
                    let base = min.unwrap_or(Decimal::ZERO);
                    if !((value - base) % step).is_zero() {
                        return Err(CommandError::Step(value));
                    }
                }
                if !self.stores_exactly(value)? {
                    return Err(CommandError::Precision(value));
                }
                input.to_owned()
            }
            Rule::Options(options) => options
                .iter()
                .find(|(key, texts)| key.to_string() == input || texts.iter().any(|t| t == input))
                .map(|(key, _)| key.to_string())
                .ok_or_else(|| CommandError::UnknownOption(input.to_owned()))?,
            Rule::OnOff => {
                let on = match input.to_ascii_lowercase().as_str() {
                    "1" | "on" | "true" => true,
                    "0" | "off" | "false" => false,
                    _ => return Err(CommandError::Invalid(input.to_owned())),
                };
                // The boolean converter takes C# spellings, the others numbers.
                match (&self.converter, on) {
                    (Converter::Numeric16(Numeric16Kind::Bool), true) => "true".to_owned(),
                    (Converter::Numeric16(Numeric16Kind::Bool), false) => "false".to_owned(),
                    (_, true) => "1".to_owned(),
                    (_, false) => "0".to_owned(),
                }
            }
        };
        let bytes = self.converter.encode(&normalized)?;
        if bytes.len() != self.telegrams.len() * 2 {
            return Err(CommandError::Layout {
                bytes: bytes.len(),
                telegrams: self.telegrams.len(),
            });
        }
        Ok(self
            .telegrams
            .iter()
            .zip(bytes.chunks(2))
            .enumerate()
            .map(|(i, (&infonumber, word))| RequestEntry::Write {
                seq: format!("W;{i}"),
                bus_address: self.bus_address,
                infonumber,
                value: u16::from_be_bytes([word[0], *word.get(1).unwrap_or(&0)]),
                service: self.service,
            })
            .collect())
    }
}
