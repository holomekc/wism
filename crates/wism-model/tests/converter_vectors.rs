//! Runs the converter test vectors derived from the official client's converter code.

#![allow(clippy::unwrap_used)]

use std::fmt::Write as _;

use serde::Deserialize;
use serde_json::Value as Json;
use wism_model::convert::{BinaryWidth, Converter, DateTimeKind, Numeric16Kind};

#[derive(Deserialize)]
struct Vector {
    converter: String,
    config: Option<serde_json::Map<String, Json>>,
    direction: String,
    hex: Option<String>,
    value: Option<String>,
    error: bool,
}

/// Inputs the official client accepts but wism rejects on purpose, because writing them
/// to a heating system would not do what the user asked for:
/// - .NET number parsing quirks (`21,5` is read as 215 with `,` as thousands separator),
/// - values that do not fit the telegram and are silently wrapped or truncated,
/// - the "not available" marker 0x8000 written as a real value,
/// - text longer than the parameter, which is silently cut off.
const STRICTER_THAN_OFFICIAL: &[(&str, &str)] = &[
    ("NumericConverter16Template", "21,5"),
    ("NumericConverter16Template", "3276.8"),
    ("NumericConverter16Template", "-3276.8"),
    ("NumericConverter16Template", "70000"),
    ("NumericConverter16Template", "-1"),
    ("SolarStatisticConverterTemplate", "70000000"),
    ("UnicodeTextConverter", "0123456789ABCDEFG"),
];

/// Raw values that wism decodes differently from the official client:
/// - `0x80008000` in a 32-bit value is "no value" (the 16-bit marker 0x8000 in both
///   telegrams). Devices report it for counters they do not keep, e.g. the energy statistics
///   of a boiler without extended statistics; the official client shows 2147516416, but uses
///   the same value as "no value" for serial numbers (`BusconfigWriter`).
const DECODED_DIFFERENTLY: &[(&str, &str)] = &[("NumericConverter32Template", "80008000")];

fn converter_for(v: &Vector) -> Option<Converter> {
    let cfg = v.config.clone().unwrap_or_default();
    let text = |k: &str| {
        cfg.get(k)
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    Some(match v.converter.as_str() {
        "NumericConverter16Template" => {
            Converter::Numeric16(Numeric16Kind::from_type(&text("Type"))?)
        }
        "NumericConverter32Template" => Converter::Numeric32,
        "BinaryReadOnlyConverterTemplate" => Converter::BinaryReadOnly {
            width: if text("Type") == "UC" {
                BinaryWidth::Byte
            } else {
                BinaryWidth::Word
            },
            bit: cfg
                .get("Bitnumber")
                .and_then(Json::as_u64)
                .map(|b| u8::try_from(b).unwrap()),
            on_value: cfg
                .get("OnValue")
                .and_then(Json::as_u64)
                .map_or(1, |v| u16::try_from(v).unwrap()),
        },
        "MixerStateConverterTemplate" => Converter::MixerState,
        "READONLY_Bit0to3ConverterTemplate" => Converter::LowNibble,
        "READONLY_Bit4to7ConverterTemplate" => Converter::HighNibble,
        "BM2DateConverterTemplate" => Converter::Bm2Date,
        "BM2TimeConverterTemplate" => Converter::Bm2Time,
        "DateTimeConverterTemplate" => Converter::DateTime(match text("Type").as_str() {
            "Date_DD_MM_YY" => DateTimeKind::Date,
            _ => DateTimeKind::Time,
        }),
        "SolarStatisticConverterTemplate" => Converter::SolarStatistic {
            with_megawatt: text("Type").ends_with("_MW"),
        },
        "TimespanConverterTemplate" => Converter::Timespan,
        "TimeprogConverterTemplate" => Converter::Timeprog,
        "UnicodeTextConverter" => Converter::UnicodeText { telegrams: 15 },
        "NullConverterTemplate" => Converter::Null,
        _ => return None, // Modbus and service-telegram time programs: not implemented yet
    })
}

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

#[test]
fn a_32_bit_value_of_two_not_available_telegrams_is_no_value() {
    assert_eq!(
        Converter::Numeric32.decode(&bytes("80008000")).unwrap(),
        None
    );
    // one marker alone can be a real value: the low word of a counter passes 0x8000
    for (raw, value) in [("00008000", "32768"), ("80000000", "2147483648")] {
        let got = Converter::Numeric32.decode(&bytes(raw)).unwrap();
        assert_eq!(got.map(|v| v.to_string()).as_deref(), Some(value), "{raw}");
    }
}

#[test]
fn all_vectors_match_the_official_client() {
    let vectors: Vec<Vector> =
        serde_json::from_str(include_str!("fixtures/converter-vectors.json")).unwrap();
    let mut failures = Vec::new();
    let mut run = 0;
    for v in &vectors {
        let Some(conv) = converter_for(v) else {
            continue;
        };
        let input = v.value.clone().unwrap_or_default();
        if STRICTER_THAN_OFFICIAL
            .iter()
            .any(|(c, i)| *c == v.converter && *i == input)
        {
            continue;
        }
        run += 1;
        let label = format!(
            "{} {:?} {} {:?}/{:?}",
            v.converter, v.config, v.direction, v.hex, v.value
        );
        if v.direction.as_str() == "decode" {
            if DECODED_DIFFERENTLY
                .iter()
                .any(|(c, h)| *c == v.converter && Some(*h) == v.hex.as_deref())
            {
                continue;
            }
            let got = conv.decode(&bytes(v.hex.as_deref().unwrap_or_default()));
            match (&got, v.error) {
                (Err(_), true) => {}
                (Ok(value), false) => {
                    let got_text = value.as_ref().map(std::string::ToString::to_string);
                    if got_text != v.value {
                        failures.push(format!("{label}: got {got_text:?}"));
                    }
                }
                _ => failures.push(format!("{label}: got {got:?}")),
            }
        } else {
            let got = conv.encode(&input);
            match (&got, v.error) {
                (Err(_), true) => {}
                (Ok(b), false) if Some(hex(b)) == v.hex.as_ref().map(|h| h.to_lowercase()) => {}
                _ => failures.push(format!("{label}: got {:?}", got.map(|b| hex(&b)))),
            }
        }
    }
    assert!(run >= 150, "only {run} vectors ran");
    assert!(
        failures.is_empty(),
        "{} of {run} vectors failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
