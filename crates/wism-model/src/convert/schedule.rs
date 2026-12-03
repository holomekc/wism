//! Time programs: three switching slots per telegram triple, in quarter hours.

use super::{ConvertError, fixed};
use crate::value::Value;

/// Marker for an unused slot.
const EMPTY_SLOT: [u8; 2] = [0x80, 0x80];

pub(super) fn decode(b: &[u8]) -> Result<Option<Value>, ConvertError> {
    let bytes = fixed::<6>(b)?;
    let slots: Vec<String> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|s| {
            if *s == EMPTY_SLOT {
                "00:00-00:00".to_owned()
            } else {
                format!("{}-{}", quarter_hours(s[0]), quarter_hours(s[1]))
            }
        })
        .collect();
    Ok(Some(Value::Text(slots.join(";"))))
}

pub(super) fn encode(input: &str) -> Result<Vec<u8>, ConvertError> {
    let invalid = || ConvertError::InvalidInput(input.to_owned());
    let slots: Vec<&str> = input.split(';').collect();
    if slots.len() != 3 {
        return Err(invalid());
    }
    let mut out = Vec::with_capacity(6);
    for slot in slots {
        let (start, end) = slot.split_once('-').ok_or_else(invalid)?;
        let (start, end) = (
            parse_quarter(start).ok_or_else(invalid)?,
            parse_quarter(end).ok_or_else(invalid)?,
        );
        if (start, end) == (0, 0) {
            out.extend_from_slice(&EMPTY_SLOT);
        } else {
            out.extend_from_slice(&[start, end]);
        }
    }
    Ok(out)
}

fn quarter_hours(q: u8) -> String {
    format!("{:02}:{:02}", q / 4, (q % 4) * 15)
}

/// `HH:MM` up to `24:00`, minutes truncated to the quarter hour like the official client.
fn parse_quarter(t: &str) -> Option<u8> {
    let (h, m) = t.split_once(':')?;
    if h.is_empty() || m.is_empty() || !(h.bytes().chain(m.bytes())).all(|c| c.is_ascii_digit()) {
        return None;
    }
    let (h, m): (u8, u8) = (h.parse().ok()?, m.parse().ok()?);
    if h > 24 || m > 59 || (h == 24 && m > 0) {
        return None;
    }
    Some(h * 4 + m / 15)
}
