//! Validating and encoding writes received over MQTT. Nothing reaches the heating unless it
//! is within what the WOLF data allows.

#![allow(clippy::panic, clippy::unwrap_used)]

use rust_decimal::Decimal;
use wism_bridge::command::{CommandError, Rule, Target};
use wism_model::convert::{Converter, Numeric16Kind};
use wism_proto::bundle::RequestEntry;

fn target(converter: Converter, rule: Rule) -> Target {
    Target {
        bus_address: 0x30,
        service: None,
        telegrams: vec![5],
        converter,
        rule,
    }
}

fn writes(entries: &[RequestEntry]) -> Vec<(u8, u16, u16)> {
    entries
        .iter()
        .map(|e| match e {
            RequestEntry::Write {
                bus_address,
                infonumber,
                value,
                ..
            } => (*bus_address, *infonumber, *value),
            RequestEntry::Read { .. } => panic!("read"),
        })
        .collect()
}

fn d(s: &str) -> Decimal {
    s.parse().unwrap()
}

fn temperature() -> Target {
    target(
        Converter::Numeric16(Numeric16Kind::Ss10),
        Rule::Range {
            min: Some(d("5")),
            max: Some(d("30")),
            step: Some(d("0.5")),
        },
    )
}

#[test]
fn numbers_in_range_and_on_the_step_are_encoded() {
    assert_eq!(
        writes(&temperature().encode("21.5").unwrap()),
        vec![(0x30, 5, 215)]
    );
    assert_eq!(
        writes(&temperature().encode(" 5 ").unwrap()),
        vec![(0x30, 5, 50)]
    );
    assert_eq!(
        writes(&temperature().encode("30.0").unwrap()),
        vec![(0x30, 5, 300)]
    );
}

#[test]
fn numbers_outside_the_range_or_off_the_step_are_refused() {
    assert!(matches!(
        temperature().encode("4.5"),
        Err(CommandError::OutOfRange(_))
    ));
    assert!(matches!(
        temperature().encode("30.5"),
        Err(CommandError::OutOfRange(_))
    ));
    assert!(matches!(
        temperature().encode("21.3"),
        Err(CommandError::Step(_))
    ));
    assert!(matches!(
        temperature().encode("warm"),
        Err(CommandError::Invalid(_))
    ));
    assert!(matches!(
        temperature().encode(""),
        Err(CommandError::Invalid(_))
    ));
}

#[test]
fn the_step_counts_from_the_minimum() {
    let t = target(
        Converter::Numeric16(Numeric16Kind::Ss),
        Rule::Range {
            min: Some(d("1")),
            max: Some(d("9")),
            step: Some(d("2")),
        },
    );
    assert!(t.encode("3").is_ok());
    assert!(matches!(t.encode("4"), Err(CommandError::Step(_))));
}

#[test]
fn options_accept_key_or_any_known_text() {
    let t = target(
        Converter::Numeric16(Numeric16Kind::Us),
        Rule::Options(vec![
            (0, vec!["Standby".into(), "Standby".into()]),
            (2, vec!["Automatik".into(), "Automatic".into()]),
        ]),
    );
    assert_eq!(writes(&t.encode("2").unwrap()), vec![(0x30, 5, 2)]);
    assert_eq!(writes(&t.encode("Automatic").unwrap()), vec![(0x30, 5, 2)]);
    assert_eq!(writes(&t.encode("Automatik").unwrap()), vec![(0x30, 5, 2)]);
    assert!(matches!(t.encode("1"), Err(CommandError::UnknownOption(_))));
    assert!(matches!(
        t.encode("Turbo"),
        Err(CommandError::UnknownOption(_))
    ));
}

#[test]
fn switches_accept_common_spellings() {
    let t = target(Converter::Numeric16(Numeric16Kind::Us), Rule::OnOff);
    for on in ["1", "ON", "on", "true"] {
        assert_eq!(writes(&t.encode(on).unwrap()), vec![(0x30, 5, 1)], "{on}");
    }
    for off in ["0", "OFF", "false"] {
        assert_eq!(writes(&t.encode(off).unwrap()), vec![(0x30, 5, 0)], "{off}");
    }
    assert!(t.encode("maybe").is_err());
}

#[test]
fn read_only_values_are_refused() {
    let t = target(Converter::Numeric16(Numeric16Kind::Us), Rule::ReadOnly);
    assert!(matches!(t.encode("1"), Err(CommandError::ReadOnly)));
}

#[test]
fn multi_telegram_values_write_every_telegram() {
    let t = Target {
        bus_address: 0x30,
        service: Some(7),
        telegrams: vec![553, 552],
        converter: Converter::Numeric32,
        rule: Rule::Range {
            min: None,
            max: None,
            step: None,
        },
    };
    let e = t.encode("65537").unwrap();
    assert_eq!(writes(&e), vec![(0x30, 553, 1), (0x30, 552, 1)]);
    assert!(matches!(
        &e[0],
        RequestEntry::Write {
            service: Some(7),
            ..
        }
    ));
}

#[test]
fn converter_errors_are_reported() {
    let t = target(
        Converter::MixerState,
        Rule::Range {
            min: None,
            max: None,
            step: None,
        },
    );
    assert!(matches!(t.encode("1"), Err(CommandError::Convert(_))));
}

#[test]
fn switches_on_boolean_converters() {
    let t = target(Converter::Numeric16(Numeric16Kind::Bool), Rule::OnOff);
    assert_eq!(writes(&t.encode("ON").unwrap()), vec![(0x30, 5, 1)]);
    assert_eq!(writes(&t.encode("0").unwrap()), vec![(0x30, 5, 0)]);
}

#[test]
fn refuses_when_the_converter_does_not_fill_the_telegrams() {
    let t = Target {
        bus_address: 0x30,
        service: None,
        telegrams: vec![1, 2],
        converter: Converter::Numeric16(Numeric16Kind::Us),
        rule: Rule::Range {
            min: None,
            max: None,
            step: None,
        },
    };
    assert!(matches!(t.encode("1"), Err(CommandError::Layout { .. })));
}

#[test]
fn refuses_numbers_the_converter_would_change() {
    // no step in the data: the converter's resolution decides
    let open = |converter| {
        target(
            converter,
            Rule::Range {
                min: None,
                max: None,
                step: None,
            },
        )
    };
    let tenths = open(Converter::Numeric16(Numeric16Kind::Ss10));
    assert_eq!(
        writes(&tenths.encode("21.5").unwrap()),
        vec![(0x30, 5, 215)]
    );
    assert!(matches!(
        tenths.encode("21.55"),
        Err(CommandError::Precision(v)) if v == d("21.55")
    ));

    let mut counter = open(Converter::Numeric32);
    counter.telegrams = vec![1, 2];
    assert!(matches!(
        counter.encode("1.9"),
        Err(CommandError::Precision(_))
    ));
    assert!(counter.encode("2").is_ok());
}
