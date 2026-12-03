//! Dates, times and durations.

use super::{ConvertError, DateTimeKind, NOT_AVAILABLE, fixed, join_words, words};
use crate::value::Value;

/// Largest day count a 16-bit word can carry.
const MAX_DAYS: u64 = u16::MAX as u64;

pub(super) fn decode_bm2_date(b: &[u8]) -> Result<Option<Value>, ConvertError> {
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

pub(super) fn encode_bm2_date(input: &str) -> Result<Vec<u8>, ConvertError> {
    let (day, month, year) = parse_date(input)?;
    // Seven bits of year; 2064-01-01 would collide with the "not available" marker.
    if !(2000..2128).contains(&year) || (year, month, day) == (2064, 1, 1) {
        return Err(ConvertError::OutOfRange(input.to_owned()));
    }
    let w = ((year - 2000) << 9) | ((month - 1) << 5) | (day - 1);
    let w = u16::try_from(w).map_err(|_| ConvertError::OutOfRange(input.to_owned()))?;
    Ok(w.to_be_bytes().to_vec())
}

pub(super) fn decode_bm2_time(b: &[u8]) -> Result<Option<Value>, ConvertError> {
    let [hour, minute] = fixed::<2>(b)?;
    if [hour, minute] == NOT_AVAILABLE {
        return Ok(None);
    }
    Ok(Some(Value::Text(format_time(hour.into(), minute.into())?)))
}

pub(super) fn encode_bm2_time(input: &str) -> Result<Vec<u8>, ConvertError> {
    let (hour, minute) = parse_time(input)?;
    let out_of_range = |_| ConvertError::OutOfRange(input.to_owned());
    Ok(vec![
        u8::try_from(hour).map_err(out_of_range)?,
        u8::try_from(minute).map_err(out_of_range)?,
    ])
}

pub(super) fn decode_date_time(
    kind: DateTimeKind,
    b: &[u8],
) -> Result<Option<Value>, ConvertError> {
    let [x, y, z] = words::<3>(b)?;
    let text = match kind {
        DateTimeKind::Date => format_date(x.into(), y.into(), 2000 + u32::from(z))?,
        DateTimeKind::Time => format_time(x.into(), y.into())?,
    };
    Ok(Some(Value::Text(text)))
}

pub(super) fn encode_date_time(kind: DateTimeKind, input: &str) -> Result<Vec<u8>, ConvertError> {
    match kind {
        DateTimeKind::Date => {
            let (day, month, year) = parse_date(input)?;
            let year = year
                .checked_sub(2000)
                .ok_or_else(|| ConvertError::OutOfRange(input.to_owned()))?;
            join_words(&[day.into(), month.into(), year.into()], input)
        }
        DateTimeKind::Time => {
            let (hour, minute) = parse_time(input)?;
            join_words(&[hour.into(), minute.into(), 0], input)
        }
    }
}

pub(super) fn decode_timespan(b: &[u8]) -> Result<Option<Value>, ConvertError> {
    let [d, h, m] = words::<3>(b)?;
    let minutes = u64::from(d) * 1440 + u64::from(h) * 60 + u64::from(m);
    Ok(Some(Value::Text(format_timespan(minutes))))
}

pub(super) fn encode_timespan(input: &str) -> Result<Vec<u8>, ConvertError> {
    let minutes = parse_timespan(input)?;
    let days = minutes / 1440;
    if days > MAX_DAYS {
        return Err(ConvertError::OutOfRange(input.to_owned()));
    }
    join_words(&[days, (minutes / 60) % 24, minutes % 60], input)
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
    (1..=days).contains(&day) && (1..=9999).contains(&year)
}

fn numbers(input: &str, separator: char) -> Result<Vec<u32>, ConvertError> {
    input
        .split(separator)
        .map(|p| {
            if p.is_empty() || !p.bytes().all(|c| c.is_ascii_digit()) {
                return Err(ConvertError::InvalidInput(input.to_owned()));
            }
            p.parse()
                .map_err(|_| ConvertError::InvalidInput(input.to_owned()))
        })
        .collect()
}

/// `dd.MM.yyyy`.
fn parse_date(input: &str) -> Result<(u32, u32, u32), ConvertError> {
    let [day, month, year] = numbers(input, '.')?[..] else {
        return Err(ConvertError::InvalidInput(input.to_owned()));
    };
    if !is_valid_date(day, month, year) {
        return Err(ConvertError::InvalidInput(input.to_owned()));
    }
    Ok((day, month, year))
}

/// `HH:mm` or `HH:mm:ss`; seconds must be valid but are not used.
fn parse_time(input: &str) -> Result<(u32, u32), ConvertError> {
    let (hour, minute, second) = match numbers(input, ':')?[..] {
        [h, m] => (h, m, 0),
        [h, m, s] => (h, m, s),
        _ => return Err(ConvertError::InvalidInput(input.to_owned())),
    };
    if hour > 23 || minute > 59 || second > 59 {
        return Err(ConvertError::InvalidInput(input.to_owned()));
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

/// `d`, `hh:mm[:ss]` or `d.hh:mm[:ss]`, in minutes.
fn parse_timespan(input: &str) -> Result<u64, ConvertError> {
    let out_of_range = || ConvertError::OutOfRange(input.to_owned());
    let (days, clock) = match input.split_once('.') {
        Some((d, rest)) => (Some(d), Some(rest)),
        None if input.contains(':') => (None, Some(input)),
        None => (Some(input), None),
    };
    let days = match days {
        Some(d) => u64::from(
            *numbers(d, '.')?
                .first()
                .ok_or_else(|| ConvertError::InvalidInput(input.to_owned()))?,
        ),
        None => 0,
    };
    if days > MAX_DAYS {
        return Err(out_of_range());
    }
    let clock = match clock {
        Some(c) => parse_time(c).map(|(h, m)| u64::from(h) * 60 + u64::from(m))?,
        None => 0,
    };
    Ok(days * 1440 + clock)
}
