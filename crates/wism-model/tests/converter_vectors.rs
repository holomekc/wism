//! Runs the converter test vectors derived from the official client's converter code.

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

/// Inputs the official client accepts through .NET parsing quirks that wism rejects on
/// purpose (thousands separators, surrounding whitespace): a value that is not a plain
/// number must never be written to a heating system.
const STRICTER_THAN_OFFICIAL: &[(&str, &str)] = &[("NumericConverter16Template", "21,5")];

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
            bit: cfg.get("Bitnumber").and_then(Json::as_u64).map(|b| b as u8),
            on_value: cfg.get("OnValue").and_then(Json::as_u64).unwrap_or(1) as u16,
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
    bytes.iter().map(|b| format!("{b:02x}")).collect()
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
        match v.direction.as_str() {
            "decode" => {
                let got = conv.decode(&bytes(v.hex.as_deref().unwrap_or_default()));
                match (&got, v.error) {
                    (Err(_), true) => {}
                    (Ok(value), false) => {
                        let got_text = value.as_ref().map(|x| x.to_string());
                        if got_text != v.value {
                            failures.push(format!("{label}: got {got_text:?}"));
                        }
                    }
                    _ => failures.push(format!("{label}: got {got:?}")),
                }
            }
            _ => {
                let got = conv.encode(&input);
                match (&got, v.error) {
                    (Err(_), true) => {}
                    (Ok(b), false) if Some(hex(b)) == v.hex.as_ref().map(|h| h.to_lowercase()) => {}
                    _ => failures.push(format!("{label}: got {:?}", got.map(|b| hex(&b)))),
                }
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
