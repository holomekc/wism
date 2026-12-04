//! Numeric converters: 16/32-bit numbers, bits, mixer state and energy counters.

use rust_decimal::{Decimal, RoundingStrategy, prelude::ToPrimitive};

use super::{BinaryWidth, ConvertError, NOT_AVAILABLE, fixed, words};
use crate::value::Value;

/// Variants of the 16-bit numeric converter (`NumericConverter16Template`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Numeric16Kind {
    Ss,
    Ss10,
    Ss100,
    Us,
    Us10,
    /// Signed, value = raw / 4 rounded to an integer.
    Us4,
    /// Displayed as raw × 60 (fan speed).
    IntDiv60,
    /// Burner output in percent: raw × 20 / 51.
    Sspr,
    Bool,
    /// Single signed byte.
    Sc,
    /// Single unsigned byte.
    Uc,
}

impl Numeric16Kind {
    /// Maps the `Type` attribute of the WOLF converter data.
    pub fn from_type(name: &str) -> Option<Self> {
        Some(match name {
            "SS" => Self::Ss,
            "SS10" => Self::Ss10,
            "SS100" => Self::Ss100,
            "US" => Self::Us,
            "US10" => Self::Us10,
            "US4" => Self::Us4,
            "IntDiv60" | "USM60" => Self::IntDiv60,
            "SSPR" => Self::Sspr,
            "BOOL" => Self::Bool,
            "SC" => Self::Sc,
            "UC" => Self::Uc,
            _ => return None,
        })
    }

    fn signed(self) -> bool {
        matches!(
            self,
            Self::Ss | Self::Ss10 | Self::Ss100 | Self::Us4 | Self::IntDiv60 | Self::Sc
        )
    }

    fn single_byte(self) -> bool {
        matches!(self, Self::Sc | Self::Uc)
    }

    /// Raw values that can be written: everything that fits, except the "not available" marker.
    fn writable(self, raw: i64) -> bool {
        match (self.single_byte(), self.signed()) {
            (true, true) => (-127..=127).contains(&raw),
            (true, false) => (0..=255).contains(&raw) && raw != 0x80,
            (false, true) => (-32767..=32767).contains(&raw),
            (false, false) => (0..=65535).contains(&raw) && raw != 0x8000,
        }
    }

    /// Divisor and decimal places of the plain scaled types.
    fn scale(self) -> (Decimal, u32) {
        match self {
            Self::Ss10 | Self::Us10 => (Decimal::TEN, 1),
            Self::Ss100 => (Decimal::ONE_HUNDRED, 2),
            Self::Us4 => (Decimal::from(4), 0),
            // The official client divides by the decimal 1/60 instead of multiplying by 60.
            Self::IntDiv60 => (
                Decimal::from_i128_with_scale(166_666_666_666_666_666_666_666_667, 28),
                0,
            ),
            _ => (Decimal::ONE, 0),
        }
    }
}

pub(super) fn decode16(kind: Numeric16Kind, b: &[u8]) -> Result<Option<Value>, ConvertError> {
    let bytes = fixed::<2>(b)?;
    let raw: i32 = if kind.single_byte() {
        if bytes[0] == 0x80 {
            return Ok(None);
        }
        if kind.signed() {
            i32::from(bytes[0].cast_signed())
        } else {
            i32::from(bytes[0])
        }
    } else {
        // 0x8000 means "not available" for every 16-bit type, even unsigned ones.
        if bytes == NOT_AVAILABLE {
            return Ok(None);
        }
        let word = u16::from_be_bytes(bytes);
        if kind.signed() {
            i32::from(word.cast_signed())
        } else {
            i32::from(word)
        }
    };
    Ok(Some(match kind {
        Numeric16Kind::Bool => Value::Bool(raw > 0),
        Numeric16Kind::Sspr => Value::Number((raw * 20 / 51).into()),
        _ => {
            let (divisor, places) = kind.scale();
            Value::Number(
                (Decimal::from(raw) / divisor)
                    .round_dp_with_strategy(places, RoundingStrategy::MidpointAwayFromZero),
            )
        }
    }))
}

pub(super) fn encode16(kind: Numeric16Kind, input: &str) -> Result<Vec<u8>, ConvertError> {
    let out_of_range = || ConvertError::OutOfRange(input.to_owned());
    let raw: i64 = match kind {
        Numeric16Kind::Bool => match input.to_ascii_lowercase().as_str() {
            "true" => 1,
            "false" => 0,
            _ => return Err(ConvertError::InvalidInput(input.to_owned())),
        },
        Numeric16Kind::Sspr => {
            let n = parse_decimal(input)?
                .trunc()
                .to_i64()
                .ok_or_else(out_of_range)?;
            let product = n.checked_mul(51).ok_or_else(out_of_range)?;
            // Ceiling of n × 51 / 20, as the official client computes it.
            product / 20 + i64::from(product % 20 > 0)
        }
        _ => {
            let (divisor, _) = kind.scale();
            parse_decimal(input)?
                .checked_mul(divisor)
                .ok_or_else(out_of_range)?
                .round_dp_with_strategy(0, RoundingStrategy::MidpointAwayFromZero)
                .to_i64()
                .ok_or_else(out_of_range)?
        }
    };
    if !kind.writable(raw) {
        return Err(out_of_range());
    }
    let [.., high, low] = raw.to_be_bytes();
    Ok(if kind.single_byte() {
        vec![low, 0x00]
    } else {
        vec![high, low]
    })
}

/// "Not available" in both telegrams of a 32-bit value. The official client decodes it as a
/// number, but treats it as "no value" for serial numbers; devices report it for counters
/// they do not keep.
const NOT_AVAILABLE_32: u32 = 0x8000_8000;

pub(super) fn decode32(b: &[u8]) -> Result<Option<Value>, ConvertError> {
    let raw = u32::from_be_bytes(fixed::<4>(b)?);
    Ok((raw != NOT_AVAILABLE_32).then(|| Value::Number(raw.into())))
}

pub(super) fn encode32(input: &str) -> Result<Vec<u8>, ConvertError> {
    let raw = parse_decimal(input)?
        .trunc()
        .to_u32()
        .filter(|&raw| raw != NOT_AVAILABLE_32)
        .ok_or_else(|| ConvertError::OutOfRange(input.to_owned()))?;
    Ok(raw.to_be_bytes().to_vec())
}

pub(super) fn decode_binary(
    width: BinaryWidth,
    bit: Option<u8>,
    on_value: u16,
    b: &[u8],
) -> Result<Option<Value>, ConvertError> {
    let bytes = fixed::<2>(b)?;
    let raw = match width {
        BinaryWidth::Byte => u16::from(bytes[0]),
        BinaryWidth::Word => u16::from_be_bytes(bytes),
    };
    let on = match bit {
        Some(n) => {
            let shifted = raw
                .checked_shr(n.into())
                .ok_or_else(|| ConvertError::InvalidRaw(format!("bit {n}")))?;
            shifted & 1 == on_value
        }
        None => raw == on_value,
    };
    Ok(Some(Value::Number(u8::from(on).into())))
}

pub(super) fn decode_mixer(b: &[u8]) -> Result<Option<Value>, ConvertError> {
    let [_, open, _, close] = fixed::<4>(b)?;
    let state: u8 = if open != 0 { 2 } else { u8::from(close != 0) };
    Ok(Some(Value::Number(state.into())))
}

pub(super) fn decode_solar(with_megawatt: bool, b: &[u8]) -> Result<Option<Value>, ConvertError> {
    let w: Vec<u16> = if with_megawatt {
        words::<3>(b)?.to_vec()
    } else {
        words::<2>(b)?.to_vec()
    };
    if w.iter().all(|x| *x == 0xFFFF) {
        return Ok(None);
    }
    let wh: u64 = w
        .iter()
        .zip([1u64, 1_000, 1_000_000])
        .map(|(x, f)| u64::from(*x) * f)
        .sum();
    Ok(Some(Value::Number(wh.into())))
}

pub(super) fn encode_solar(with_megawatt: bool, input: &str) -> Result<Vec<u8>, ConvertError> {
    let mut n = parse_decimal(input)?
        .to_u64()
        .ok_or_else(|| ConvertError::OutOfRange(input.to_owned()))?;
    let mw = n / 1_000_000;
    if with_megawatt {
        n %= 1_000_000;
    }
    let mut w = vec![n % 1000, n / 1000];
    if with_megawatt {
        w.push(mw);
    }
    super::join_words(&w, input)
}

/// Strict number parsing: optional minus, digits, optional fraction. Nothing else.
pub(crate) fn parse_decimal(input: &str) -> Result<Decimal, ConvertError> {
    let invalid = || ConvertError::InvalidInput(input.to_owned());
    let unsigned = input.strip_prefix('-').unwrap_or(input);
    let (int, frac) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let digits_ok = |s: &str| s.bytes().all(|c| c.is_ascii_digit());
    if int.is_empty()
        || !digits_ok(int)
        || !digits_ok(frac)
        || (unsigned.contains('.') && frac.is_empty())
    {
        return Err(invalid());
    }
    input.parse().map_err(|_| invalid())
}
