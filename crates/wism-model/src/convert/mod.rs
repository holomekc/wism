//! Conversion between raw telegram bytes and values, matching the official client.
//!
//! Bytes of one info number are `[dh, dl]` (big-endian). Values that span several info
//! numbers receive the concatenated bytes in the order defined by the converter.
//!
//! Decoding follows the official client exactly (verified with test vectors derived from
//! its converter code). Encoding is deliberately stricter: inputs must be plain numbers or
//! well-formed dates/times, and values that do not fit the telegram are rejected instead of
//! being wrapped. Clamping to a parameter's min/max/step is the caller's job.

mod calendar;
mod numeric;
mod schedule;

use crate::value::Value;

pub use numeric::Numeric16Kind;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConvertError {
    #[error("expected {expected} bytes, got {actual}")]
    Length { expected: usize, actual: usize },
    #[error("invalid raw data: {0}")]
    InvalidRaw(String),
    #[error("invalid input {0:?}")]
    InvalidInput(String),
    #[error("value {0} does not fit the telegram")]
    OutOfRange(String),
    #[error("conversion not supported in this direction")]
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryWidth {
    Byte,
    Word,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateTimeKind {
    /// Three telegrams `[day][month][year - 2000]`.
    Date,
    /// Three telegrams `[hour][minute][second]`, shown without seconds.
    Time,
}

/// A converter as defined by the WOLF converter data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Converter {
    Numeric16(Numeric16Kind),
    /// Unsigned 32-bit value from two telegrams `[high][low]`.
    Numeric32,
    BinaryReadOnly {
        width: BinaryWidth,
        bit: Option<u8>,
        on_value: u16,
    },
    /// Mixer motor from two telegrams `[open][close]`: 0 off, 1 closing, 2 opening.
    MixerState,
    LowNibble,
    HighNibble,
    Bm2Date,
    Bm2Time,
    DateTime(DateTimeKind),
    /// Energy in Wh from `[W][kW]` or `[W][kW][MW]`.
    SolarStatistic {
        with_megawatt: bool,
    },
    /// Duration from `[days][hours][minutes]`.
    Timespan,
    /// Three switching slots, quarter hours per byte.
    Timeprog,
    /// Write-only text, one UTF-16 code unit per telegram.
    UnicodeText {
        telegrams: usize,
    },
    /// Placeholder without conversion.
    Null,
}

/// Raw value the devices use for "not available".
pub(crate) const NOT_AVAILABLE: [u8; 2] = [0x80, 0x00];

impl Converter {
    /// Decodes raw bytes. `Ok(None)` means the device reports "not available".
    pub fn decode(&self, b: &[u8]) -> Result<Option<Value>, ConvertError> {
        match self {
            Self::Numeric16(kind) => numeric::decode16(*kind, b),
            Self::Numeric32 => numeric::decode32(b),
            Self::BinaryReadOnly {
                width,
                bit,
                on_value,
            } => numeric::decode_binary(*width, *bit, *on_value, b),
            Self::MixerState => numeric::decode_mixer(b),
            Self::LowNibble => Ok(Some(Value::Number((fixed::<2>(b)?[1] & 0x0F).into()))),
            Self::HighNibble => Ok(Some(Value::Number((fixed::<2>(b)?[1] >> 4).into()))),
            Self::Bm2Date => calendar::decode_bm2_date(b),
            Self::Bm2Time => calendar::decode_bm2_time(b),
            Self::DateTime(kind) => calendar::decode_date_time(*kind, b),
            Self::SolarStatistic { with_megawatt } => numeric::decode_solar(*with_megawatt, b),
            Self::Timespan => calendar::decode_timespan(b),
            Self::Timeprog => schedule::decode(b),
            Self::UnicodeText { .. } | Self::Null => Err(ConvertError::Unsupported),
        }
    }

    /// Encodes a value given as text (as received from MQTT) into raw bytes.
    pub fn encode(&self, input: &str) -> Result<Vec<u8>, ConvertError> {
        match self {
            Self::Numeric16(kind) => numeric::encode16(*kind, input),
            Self::Numeric32 => numeric::encode32(input),
            Self::Bm2Date => calendar::encode_bm2_date(input),
            Self::Bm2Time => calendar::encode_bm2_time(input),
            Self::DateTime(kind) => calendar::encode_date_time(*kind, input),
            Self::SolarStatistic { with_megawatt } => numeric::encode_solar(*with_megawatt, input),
            Self::Timespan => calendar::encode_timespan(input),
            Self::Timeprog => schedule::encode(input),
            Self::UnicodeText { telegrams } => encode_text(*telegrams, input),
            Self::BinaryReadOnly { .. }
            | Self::MixerState
            | Self::LowNibble
            | Self::HighNibble
            | Self::Null => Err(ConvertError::Unsupported),
        }
    }
}

fn encode_text(telegrams: usize, input: &str) -> Result<Vec<u8>, ConvertError> {
    let units: Vec<u16> = input.encode_utf16().collect();
    // U+8000 would be indistinguishable from the padding marker.
    if units.len() > telegrams || units.contains(&0x8000) {
        return Err(ConvertError::InvalidInput(input.to_owned()));
    }
    let mut out: Vec<u8> = units.iter().flat_map(|u| u.to_be_bytes()).collect();
    out.resize(telegrams * 2, 0);
    for pad in out[units.len() * 2..].chunks_mut(2) {
        pad.copy_from_slice(&NOT_AVAILABLE);
    }
    Ok(out)
}

pub(crate) fn fixed<const N: usize>(b: &[u8]) -> Result<[u8; N], ConvertError> {
    b.try_into().map_err(|_| ConvertError::Length {
        expected: N,
        actual: b.len(),
    })
}

pub(crate) fn words<const N: usize>(b: &[u8]) -> Result<[u16; N], ConvertError> {
    let bytes = b.chunks_exact(2);
    if b.len() != N * 2 {
        return Err(ConvertError::Length {
            expected: N * 2,
            actual: b.len(),
        });
    }
    let mut out = [0u16; N];
    for (slot, chunk) in out.iter_mut().zip(bytes) {
        *slot = u16::from_be_bytes([chunk[0], chunk[1]]);
    }
    Ok(out)
}

/// Joins 16-bit words; any value above `u16::MAX` is rejected.
pub(crate) fn join_words(values: &[u64], input: &str) -> Result<Vec<u8>, ConvertError> {
    let mut out = Vec::with_capacity(values.len() * 2);
    for v in values {
        let word = u16::try_from(*v).map_err(|_| ConvertError::OutOfRange(input.to_owned()))?;
        out.extend_from_slice(&word.to_be_bytes());
    }
    Ok(out)
}
