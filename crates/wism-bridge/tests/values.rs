//! The value tracker turns gateway entries into typed state changes.

#![allow(clippy::unwrap_used)]

use rust_decimal::Decimal;
use wism_bridge::sampling::SamplingClass;
use wism_bridge::values::{Change, Point, State, StateKind, ValueTracker};
use wism_model::convert::{Converter, Numeric16Kind};
use wism_model::value::Value;
use wism_proto::bundle::{EntryKind, EntryState, ResponseEntry};

fn entry(ba: u8, infonumber: u16, value: Option<u16>, state: EntryState) -> ResponseEntry {
    ResponseEntry {
        kind: EntryKind::Read,
        seq: "A;0".into(),
        bus_address: ba,
        infonumber,
        value,
        state,
        service: None,
    }
}

fn ok(ba: u8, infonumber: u16, value: u16) -> ResponseEntry {
    entry(ba, infonumber, Some(value), EntryState::Ok)
}

fn points() -> Vec<Point> {
    vec![
        Point {
            device: "cgb_2_1".into(),
            key: "180005".into(),
            source: (0x08, None),
            telegrams: vec![5],
            converter: Converter::Numeric16(Numeric16Kind::Ss10),
            kind: StateKind::Number,
            sampling: SamplingClass::Measured,
        },
        Point {
            device: "cgb_2_1".into(),
            key: "180033".into(),
            source: (0x08, None),
            telegrams: vec![551, 550],
            converter: Converter::Numeric32,
            kind: StateKind::Number,
            sampling: SamplingClass::Measured,
        },
        // a second parameter on the same telegram (another unit or variant)
        Point {
            device: "cgb_2_1".into(),
            key: "180099".into(),
            source: (0x08, None),
            telegrams: vec![5],
            converter: Converter::Numeric16(Numeric16Kind::Ss),
            kind: StateKind::Number,
            sampling: SamplingClass::Measured,
        },
    ]
}

/// A number change; `None` clears the value.
fn change(key: &str, number: Option<&str>) -> Change {
    Change {
        device: "cgb_2_1".into(),
        key: key.into(),
        state: number.map(|n| State::Number(n.parse().unwrap())),
    }
}

#[test]
fn publishes_decoded_values_once_and_only_on_change() {
    let mut t = ValueTracker::new(points());
    assert_eq!(
        t.apply(&[ok(0x08, 5, 215)]),
        vec![
            change("180005", Some("21.5")),
            change("180099", Some("215"))
        ]
    );
    assert_eq!(t.apply(&[ok(0x08, 5, 215)]), vec![]);
    assert_eq!(
        t.apply(&[ok(0x08, 5, 216)]),
        vec![
            change("180005", Some("21.6")),
            change("180099", Some("216"))
        ]
    );
}

#[test]
fn multi_telegram_values_wait_for_all_parts_and_survive_partial_pushes() {
    let mut t = ValueTracker::new(points());
    assert_eq!(
        t.apply(&[ok(0x08, 550, 0xFA87)]),
        vec![],
        "high word missing: nothing, and certainly no 0"
    );
    assert_eq!(
        t.apply(&[ok(0x08, 551, 0)]),
        vec![change("180033", Some("64135"))]
    );
    assert_eq!(
        t.apply(&[ok(0x08, 550, 0xFA88)]),
        vec![change("180033", Some("64136"))]
    );
}

#[test]
fn failed_reads_keep_the_last_value() {
    let mut t = ValueTracker::new(points());
    t.apply(&[ok(0x08, 5, 215)]);
    assert_eq!(
        t.apply(&[entry(0x08, 5, None, EntryState::Timeout)]),
        vec![]
    );
    assert_eq!(
        t.apply(&[entry(0x08, 5, Some(1), EntryState::Error)]),
        vec![]
    );
}

#[test]
fn not_available_clears_the_value() {
    let mut t = ValueTracker::new(points());
    t.apply(&[ok(0x08, 5, 215)]);
    // 0x8000 is the devices' "not available" marker
    assert_eq!(
        t.apply(&[ok(0x08, 5, 0x8000)]),
        vec![change("180005", None), change("180099", None)]
    );
    // an OK entry without data also means "no value"
    t.apply(&[ok(0x08, 5, 215)]);
    assert_eq!(
        t.apply(&[entry(0x08, 5, None, EntryState::Ok)]),
        vec![change("180005", None), change("180099", None)]
    );
}

#[test]
fn ignores_telegrams_nobody_asked_for_and_other_devices() {
    let mut t = ValueTracker::new(points());
    assert_eq!(t.apply(&[ok(0x08, 9999, 1), ok(0x51, 5, 1)]), vec![]);
}

#[test]
fn current_values_for_republishing() {
    let mut t = ValueTracker::new(points());
    t.apply(&[ok(0x08, 5, 215)]);
    let current: Vec<_> = t.current().collect();
    assert_eq!(
        current,
        vec![
            change("180005", Some("21.5")),
            change("180099", Some("215"))
        ]
    );
}

#[test]
fn the_first_result_always_publishes_so_values_of_earlier_runs_are_cleared() {
    let mut t = ValueTracker::new(points());
    assert_eq!(
        t.apply(&[ok(0x08, 5, 0x8000)]),
        vec![change("180005", None), change("180099", None)]
    );
}

#[test]
fn decode_errors_keep_the_last_value() {
    let mut t = ValueTracker::new(vec![Point {
        device: "cgb_2_1".into(),
        key: "date".into(),
        source: (0x08, None),
        telegrams: vec![7],
        converter: Converter::Bm2Date,
        kind: StateKind::Number,
        sampling: SamplingClass::Measured,
    }]);
    // 2024-02-03: year 24, month index 1, day index 2
    let valid = (24 << 9) | (1 << 5) | 2;
    assert_eq!(t.apply(&[ok(0x08, 7, valid)]).len(), 1);
    // month index 15 is no month
    let invalid = (24 << 9) | (15 << 5) | 2;
    assert_eq!(t.apply(&[ok(0x08, 7, invalid)]), vec![]);
}

#[test]
fn states_follow_the_entity_kind() {
    let n = |s: &str| Value::Number(s.parse().unwrap());
    let cases = [
        // numbers stay numbers, normalized like the official client prints them
        (
            StateKind::Number,
            n("21.50"),
            State::Number(Decimal::new(215, 1)),
        ),
        // numbers stored in a boolean telegram
        (
            StateKind::Number,
            Value::Bool(true),
            State::Number(1.into()),
        ),
        // on/off values
        (StateKind::Bool, n("1"), State::Bool(true)),
        (StateKind::Bool, n("0"), State::Bool(false)),
        (StateKind::Bool, Value::Bool(true), State::Bool(true)),
        // neither on nor off: passed on as it is, not guessed
        (StateKind::Bool, n("2"), State::Number(2.into())),
        // option lists: the option key
        (StateKind::Key, n("2"), State::Key(2)),
        (StateKind::Key, n("2.0"), State::Key(2)),
        (StateKind::Key, Value::Bool(true), State::Key(1)),
        (StateKind::Key, n("2.5"), State::Number(Decimal::new(25, 1))),
        // dates, times and programs are text whatever the entity
        (
            StateKind::Number,
            Value::Text("12:30".into()),
            State::Text("12:30".into()),
        ),
        (
            StateKind::Key,
            Value::Text("x".into()),
            State::Text("x".into()),
        ),
    ];
    for (kind, value, expected) in cases {
        assert_eq!(
            State::of(kind, value.clone()),
            expected,
            "{kind:?} {value:?}"
        );
    }
}

#[test]
fn states_render_as_language_neutral_text() {
    let text = |s: State| s.to_string();
    assert_eq!(text(State::Number(Decimal::new(2150, 2))), "21.5");
    assert_eq!(text(State::Number(Decimal::new(-30, 0))), "-30");
    assert_eq!(text(State::Number(Decimal::new(64135, 0))), "64135");
    assert_eq!(text(State::Bool(true)), "1");
    assert_eq!(text(State::Bool(false)), "0");
    assert_eq!(text(State::Key(2)), "2");
    assert_eq!(text(State::Text("12:30".into())), "12:30");
}

#[test]
fn every_state_renders_like_the_decoded_value_did() {
    // MQTT payloads must not change: the text of a state equals the payload the value had
    // before states were typed (numbers normalized, booleans 1/0, text as is), for every
    // entity kind.
    let old = |v: &Value| match v {
        Value::Number(n) => n.normalize().to_string(),
        Value::Bool(b) => if *b { "1" } else { "0" }.to_owned(),
        Value::Text(t) => t.clone(),
    };
    let values = [
        Value::Number("21.50".parse().unwrap()),
        Value::Number("-0".parse().unwrap()),
        Value::Number("0".parse().unwrap()),
        Value::Number("1".parse().unwrap()),
        Value::Number("1.0".parse().unwrap()),
        Value::Number("2".parse().unwrap()),
        Value::Number("-3".parse().unwrap()),
        Value::Number("2.5".parse().unwrap()),
        Value::Number("79228162514264337593543950335".parse().unwrap()),
        Value::Bool(true),
        Value::Bool(false),
        Value::Text("12:30".into()),
    ];
    for kind in [StateKind::Number, StateKind::Bool, StateKind::Key] {
        for v in &values {
            assert_eq!(
                State::of(kind, v.clone()).to_string(),
                old(v),
                "{kind:?} {v:?}"
            );
        }
    }
}

#[test]
fn option_lists_and_switches_change_in_their_own_type() {
    let point = |key: &str, telegram, kind| Point {
        device: "bm_2_0".into(),
        key: key.into(),
        source: (0x35, None),
        telegrams: vec![telegram],
        converter: Converter::Numeric16(Numeric16Kind::Us),
        kind,
        sampling: SamplingClass::Measured,
    };
    let mut t = ValueTracker::new(vec![
        point("mode", 1, StateKind::Key),
        point("pump", 2, StateKind::Bool),
    ]);
    let states: Vec<_> = t
        .apply(&[ok(0x35, 1, 2), ok(0x35, 2, 1)])
        .into_iter()
        .map(|c| c.state)
        .collect();
    assert_eq!(states, [Some(State::Key(2)), Some(State::Bool(true))]);
}

#[test]
fn looks_up_the_current_state_of_a_value() {
    let mut t = ValueTracker::new(points());
    assert_eq!(t.state("cgb_2_1", "180005"), None, "not read yet");
    t.apply(&[ok(0x08, 5, 215)]);
    assert_eq!(
        t.state("cgb_2_1", "180005"),
        Some(Some(State::Number(Decimal::new(215, 1))))
    );
    t.apply(&[ok(0x08, 5, 0x8000)]);
    assert_eq!(t.state("cgb_2_1", "180005"), Some(None), "no value");
    assert_eq!(t.state("cgb_2_1", "nope"), None);
}
