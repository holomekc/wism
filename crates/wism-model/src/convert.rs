//! Conversion between raw telegram bytes and values, matching the official client.
//!
//! Bytes of one info number are `[dh, dl]` (big-endian). Values that span several info
//! numbers receive the concatenated bytes in the order defined by the converter.
//! Encoding never clamps or rounds to the parameter's step; that is the caller's job.

use std::str::FromStr;

use rust_decimal::{Decimal, RoundingStrategy, prelude::ToPrimitive};

use crate::value::Value;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConvertError {
    #[error("expected {expected} bytes, got {actual}")]
    Length { expected: usize, actual: usize },
    #[error("invalid raw data: {0}")]
    InvalidRaw(String),
    #[error("invalid input {0:?}")]
    InvalidInput(String),
    #[error("value {0} is out of range")]
    OutOfRange(String),
    #[error("conversion not supported in this direction")]
    Unsupported,
}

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

    /// Divisor and decimal places of the plain scaled types.
    fn scale(self) -> (Decimal, u32) {
        match self {
            Self::Ss10 | Self::Us10 => (Decimal::TEN, 1),
            Self::Ss100 => (Decimal::ONE_HUNDRED, 2),
            Self::Us4 => (Decimal::from(4), 0),
            // The official client divides by the decimal 1/60 instead of multiplying by 60.
            Self::IntDiv60 => (
                Decimal::from_str("0.0166666666666666666666666667").unwrap_or(Decimal::ONE),
                0,
            ),
            _ => (Decimal::ONE, 0),
        }
    }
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

const NOT_AVAILABLE: [u8; 2] = [0x80, 0x00];

impl Converter {
    /// Decodes raw bytes. `Ok(None)` means the device reports "not available".
    pub fn decode(&self, b: &[u8]) -> Result<Option<Value>, ConvertError> {
        match self {
            Self::Numeric16(kind) => decode_numeric16(*kind, b),
            Self::Numeric32 => {
                let raw = u32::from_be_bytes(fixed::<4>(b)?);
                Ok(Some(Value::Number(raw.into())))
            }
            Self::BinaryReadOnly {
                width,
                bit,
                on_value,
            } => {
                let raw = match width {
                    BinaryWidth::Byte => u16::from(fixed::<2>(b)?[0]),
                    BinaryWidth::Word => u16::from_be_bytes(fixed::<2>(b)?),
                };
                let on = match bit {
                    Some(n) => (raw >> n) & 1 == *on_value,
                    None => raw == *on_value,
                };
                Ok(Some(number(u8::from(on))))
            }
            Self::MixerState => {
                let [_, open, _, close] = fixed::<4>(b)?;
                Ok(Some(number(if open != 0 {
                    2
                } else if close != 0 {
                    1
                } else {
                    0
                })))
            }
            Self::LowNibble => Ok(Some(number(fixed::<2>(b)?[1] & 0x0F))),
            Self::HighNibble => Ok(Some(number(fixed::<2>(b)?[1] >> 4))),
            Self::Bm2Date => {
                let bytes = fixed::<2>(b)?;
                if bytes == NOT_AVAILABLE {
                    return Ok(None);
                }
                let w = u16::from_be_bytes(bytes);
                let (year, month, day) = (
                    2000 + u32::from(w >> 9),
                    u32::from((w >> 5) & 0x0F) + 1,
                    u32::from(w & 0x1F) + 1,
                );
                Ok(Some(Value::Text(format_date(day, month, year)?)))
            }
            Self::Bm2Time => {
                let [hour, minute] = fixed::<2>(b)?;
                if [hour, minute] == NOT_AVAILABLE {
                    return Ok(None);
                }
                Ok(Some(Value::Text(format_time(hour.into(), minute.into())?)))
            }
            Self::DateTime(kind) => {
                let [a, b2, c] = words::<3>(b)?;
                let text = match kind {
                    DateTimeKind::Date => format_date(a.into(), b2.into(), 2000 + u32::from(c))?,
                    DateTimeKind::Time => format_time(a.into(), b2.into())?,
                };
                Ok(Some(Value::Text(text)))
            }
            Self::SolarStatistic { with_megawatt } => {
                let w: Vec<u16> = if *with_megawatt {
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
            Self::Timespan => {
                let [d, h, m] = words::<3>(b)?;
                Ok(Some(Value::Text(format_timespan(
                    u64::from(d) * 1440 + u64::from(h) * 60 + u64::from(m),
                ))))
            }
            Self::Timeprog => {
                let slots: Vec<String> = fixed::<6>(b)?
                    .chunks(2)
                    .map(|s| match s {
                        [0x80, 0x80] => "00:00-00:00".to_owned(),
                        [start, end] => {
                            format!("{}-{}", quarter_hours(*start), quarter_hours(*end))
                        }
                        _ => unreachable!("chunks of two"),
                    })
                    .collect();
                Ok(Some(Value::Text(slots.join(";"))))
            }
            Self::UnicodeText { .. } | Self::Null => Err(ConvertError::Unsupported),
        }
    }

    /// Encodes a value given as text (as received from MQTT) into raw bytes.
    pub fn encode(&self, input: &str) -> Result<Vec<u8>, ConvertError> {
        match self {
            Self::Numeric16(kind) => encode_numeric16(*kind, input),
            Self::Numeric32 => {
                let v = parse_decimal(input)?.trunc();
                let raw = v
                    .to_u32()
                    .ok_or_else(|| ConvertError::OutOfRange(input.to_owned()))?;
                Ok(raw.to_be_bytes().to_vec())
            }
            Self::Bm2Date => {
                let (day, month, year) = parse_date(input)?;
                if !(2000..2128).contains(&year) {
                    return Err(ConvertError::OutOfRange(input.to_owned()));
                }
                let w = ((year - 2000) << 9) | ((month - 1) << 5) | (day - 1);
                Ok((w as u16).to_be_bytes().to_vec())
            }
            Self::Bm2Time => {
                let (hour, minute) = parse_time(input)?;
                Ok(vec![hour as u8, minute as u8])
            }
            Self::DateTime(DateTimeKind::Date) => {
                let (day, month, year) = parse_date(input)?;
                let year = year
                    .checked_sub(2000)
                    .ok_or_else(|| ConvertError::OutOfRange(input.to_owned()))?;
                Ok(join_words(&[day, month, year]))
            }
            Self::DateTime(DateTimeKind::Time) => {
                let (hour, minute) = parse_time(input)?;
                Ok(join_words(&[hour, minute, 0]))
            }
            Self::SolarStatistic { with_megawatt } => {
                let mut n: u64 = input
                    .parse()
                    .map_err(|_| ConvertError::InvalidInput(input.to_owned()))?;
                let mw = n / 1_000_000;
                if *with_megawatt {
                    n %= 1_000_000;
                }
                // The official client truncates each word to 16 bits.
                let mut w = vec![(n % 1000) as u16, (n / 1000) as u16];
                if *with_megawatt {
                    w.push(mw as u16);
                }
                Ok(w.iter().flat_map(|x| x.to_be_bytes()).collect())
            }
            Self::Timespan => {
                let minutes = parse_timespan(input)?;
                let (d, h, m) = (minutes / 1440, (minutes / 60) % 24, minutes % 60);
                Ok(join_words(&[d, h, m]))
            }
            Self::Timeprog => encode_timeprog(input),
            Self::UnicodeText { telegrams } => {
                let mut out: Vec<u8> = input
                    .encode_utf16()
                    .take(*telegrams)
                    .flat_map(u16::to_be_bytes)
                    .collect();
                while out.len() < telegrams * 2 {
                    out.extend_from_slice(&NOT_AVAILABLE);
                }
                Ok(out)
            }
            Self::BinaryReadOnly { .. }
            | Self::MixerState
            | Self::LowNibble
            | Self::HighNibble
            | Self::Null => Err(ConvertError::Unsupported),
        }
    }
}

fn decode_numeric16(kind: Numeric16Kind, b: &[u8]) -> Result<Option<Value>, ConvertError> {
    let bytes = fixed::<2>(b)?;
    let raw: i32 = if kind.single_byte() {
        if bytes[0] == 0x80 {
            return Ok(None);
        }
        if kind.signed() {
            i32::from(bytes[0] as i8)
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
            i32::from(word as i16)
        } else {
            i32::from(word)
        }
    };
    Ok(Some(match kind {
        Numeric16Kind::Bool => Value::Bool(raw > 0),
        Numeric16Kind::Sspr => number(raw * 20 / 51),
        _ => {
            let (divisor, places) = kind.scale();
            Value::Number(
                (Decimal::from(raw) / divisor)
                    .round_dp_with_strategy(places, RoundingStrategy::MidpointAwayFromZero),
            )
        }
    }))
}

fn encode_numeric16(kind: Numeric16Kind, input: &str) -> Result<Vec<u8>, ConvertError> {
    let raw: i64 = match kind {
        Numeric16Kind::Bool => match input.trim().to_ascii_lowercase().as_str() {
            "true" => 1,
            "false" => 0,
            _ => return Err(ConvertError::InvalidInput(input.to_owned())),
        },
        Numeric16Kind::Sspr => {
            let n = parse_decimal(input)?
                .trunc()
                .to_i64()
                .ok_or_else(|| ConvertError::OutOfRange(input.to_owned()))?;
            let r = n * 51 / 20;
            if n * 51 % 20 > 0 { r + 1 } else { r }
        }
        _ => {
            let (divisor, _) = kind.scale();
            (parse_decimal(input)? * divisor)
                .round_dp_with_strategy(0, RoundingStrategy::MidpointAwayFromZero)
                .to_i32()
                .ok_or_else(|| ConvertError::OutOfRange(input.to_owned()))?
                .into()
        }
    };
    // Two's complement, truncated to 16 bits like the official client.
    let [_, _, high, low] = (raw as i32).to_be_bytes();
    Ok(if kind.single_byte() {
        vec![low, 0x00]
    } else {
        vec![high, low]
    })
}

fn number(n: impl Into<Decimal>) -> Value {
    Value::Number(n.into())
}

fn fixed<const N: usize>(b: &[u8]) -> Result<[u8; N], ConvertError> {
    b.try_into().map_err(|_| ConvertError::Length {
        expected: N,
        actual: b.len(),
    })
}

fn words<const N: usize>(b: &[u8]) -> Result<[u16; N], ConvertError> {
    if b.len() != N * 2 {
        return Err(ConvertError::Length {
            expected: N * 2,
            actual: b.len(),
        });
    }
    let mut out = [0u16; N];
    for (i, chunk) in b.chunks(2).enumerate() {
        out[i] = u16::from_be_bytes([chunk[0], chunk[1]]);
    }
    Ok(out)
}

fn join_words(values: &[u32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|v| (*v as u16).to_be_bytes())
        .collect()
}

/// Strict number parsing: plain decimal notation only, nothing a .NET parser would guess.
fn parse_decimal(input: &str) -> Result<Decimal, ConvertError> {
    if input.contains(['e', 'E']) {
        return Err(ConvertError::InvalidInput(input.to_owned()));
    }
    Decimal::from_str(input).map_err(|_| ConvertError::InvalidInput(input.to_owned()))
}

fn format_date(day: u32, month: u32, year: u32) -> Result<String, ConvertError> {
    if !is_valid_date(day, month, year) {
        return Err(ConvertError::InvalidRaw(format!(
            "date {day}.{month}.{year}"
        )));
    }
    Ok(format!("{day:02}.{month:02}.{year:04}"))
}

fn format_time(hour: u32, minute: u32) -> Result<String, ConvertError> {
    if hour > 23 || minute > 59 {
        return Err(ConvertError::InvalidRaw(format!("time {hour}:{minute}")));
    }
    Ok(format!("{hour:02}:{minute:02}"))
}

fn is_valid_date(day: u32, month: u32, year: u32) -> bool {
    let leap = (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=days).contains(&day) && year >= 1
}

fn parse_date(input: &str) -> Result<(u32, u32, u32), ConvertError> {
    let invalid = || ConvertError::InvalidInput(input.to_owned());
    let parts: Vec<u32> = input
        .trim()
        .split('.')
        .map(|p| p.parse().map_err(|_| invalid()))
        .collect::<Result<_, _>>()?;
    let [day, month, year] = parts[..] else {
        return Err(invalid());
    };
    if !is_valid_date(day, month, year) {
        return Err(invalid());
    }
    Ok((day, month, year))
}

fn parse_time(input: &str) -> Result<(u32, u32), ConvertError> {
    let invalid = || ConvertError::InvalidInput(input.to_owned());
    let parts: Vec<u32> = input
        .trim()
        .split(':')
        .map(|p| p.parse().map_err(|_| invalid()))
        .collect::<Result<_, _>>()?;
    let (hour, minute) = match parts[..] {
        [h, m] | [h, m, _] => (h, m),
        _ => return Err(invalid()),
    };
    if hour > 23 || minute > 59 {
        return Err(invalid());
    }
    Ok((hour, minute))
}

/// .NET `TimeSpan` "c" format: `[d.]hh:mm:ss`.
fn format_timespan(total_minutes: u64) -> String {
    let (d, h, m) = (
        total_minutes / 1440,
        (total_minutes / 60) % 24,
        total_minutes % 60,
    );
    if d > 0 {
        format!("{d}.{h:02}:{m:02}:00")
    } else {
        format!("{h:02}:{m:02}:00")
    }
}

fn parse_timespan(input: &str) -> Result<u32, ConvertError> {
    let invalid = || ConvertError::InvalidInput(input.to_owned());
    let s = input.trim();
    let (days, clock) = match s.split_once('.') {
        Some((d, rest)) if rest.contains(':') => (d.parse::<u32>().map_err(|_| invalid())?, rest),
        _ if !s.contains(':') => return s.parse::<u32>().map(|d| d * 1440).map_err(|_| invalid()),
        _ => (0, s),
    };
    let (hour, minute) = parse_time(clock)?;
    Ok(days * 1440 + hour * 60 + minute)
}

fn quarter_hours(q: u8) -> String {
    format!("{:02}:{:02}", q / 4, (q % 4) * 15)
}

fn encode_timeprog(input: &str) -> Result<Vec<u8>, ConvertError> {
    let invalid = || ConvertError::InvalidInput(input.to_owned());
    let slots: Vec<&str> = input.split(';').collect();
    if slots.len() != 3 {
        return Err(invalid());
    }
    let mut out = Vec::with_capacity(6);
    for slot in slots {
        if slot.trim() == "00:00-00:00" {
            out.extend_from_slice(&[0x80, 0x80]);
            continue;
        }
        let (start, end) = slot.split_once('-').ok_or_else(invalid)?;
        for t in [start, end] {
            let (h, m) = t.trim().split_once(':').ok_or_else(invalid)?;
            let (h, m): (u32, u32) = (
                h.parse().map_err(|_| invalid())?,
                m.parse().map_err(|_| invalid())?,
            );
            if h > 24 || m > 59 || (h == 24 && m > 0) {
                return Err(invalid());
            }
            out.push((h * 4 + m / 15) as u8);
        }
    }
    Ok(out)
}
