//! Hex byte notation used by the gateway (`0x8`, `0x4A`, `0xC000`).

use crate::ProtoError;

pub fn parse_u16(s: &str) -> Result<u16, ProtoError> {
    let digits = s
        .strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .ok_or_else(|| ProtoError::Hex(s.to_owned()))?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ProtoError::Hex(s.to_owned()));
    }
    u16::from_str_radix(digits, 16).map_err(|_| ProtoError::Hex(s.to_owned()))
}

pub fn parse_u8(s: &str) -> Result<u8, ProtoError> {
    u8::try_from(parse_u16(s)?).map_err(|_| ProtoError::Hex(s.to_owned()))
}

/// Formats a byte the way the official client does (`0x08`).
pub fn format_u8(value: u8) -> String {
    format!("0x{value:02X}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_unpadded_and_padded_values() {
        assert_eq!(parse_u16("0x8").unwrap(), 8);
        assert_eq!(parse_u16("0x4A").unwrap(), 0x4A);
        assert_eq!(parse_u16("0xc000").unwrap(), 0xC000);
    }

    #[test]
    fn rejects_values_without_prefix_or_out_of_range() {
        assert!(parse_u16("12").is_err());
        assert!(parse_u8("0x100").is_err());
    }

    #[test]
    fn formats_bytes_like_the_official_client() {
        assert_eq!(format_u8(8), "0x08");
        assert_eq!(format_u8(0x4A), "0x4A");
    }

    #[test]
    fn rejects_signs_and_empty_digits() {
        assert!(parse_u16("0x+8").is_err());
        assert!(parse_u16("0x").is_err());
    }
}
