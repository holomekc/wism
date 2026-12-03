//! The value tracker turns gateway entries into MQTT payload changes.

use wism_bridge::values::{Change, Point, ValueTracker};
use wism_model::convert::{Converter, Numeric16Kind};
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
        },
        Point {
            device: "cgb_2_1".into(),
            key: "180033".into(),
            source: (0x08, None),
            telegrams: vec![551, 550],
            converter: Converter::Numeric32,
        },
        // a second parameter on the same telegram (another unit or variant)
        Point {
            device: "cgb_2_1".into(),
            key: "180099".into(),
            source: (0x08, None),
            telegrams: vec![5],
            converter: Converter::Numeric16(Numeric16Kind::Ss),
        },
    ]
}

fn change(key: &str, payload: Option<&str>) -> Change {
    Change {
        device: "cgb_2_1".into(),
        key: key.into(),
        payload: payload.map(str::to_owned),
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
    }]);
    // 2024-02-03: year 24, month index 1, day index 2
    let valid = (24 << 9) | (1 << 5) | 2;
    assert_eq!(t.apply(&[ok(0x08, 7, valid)]).len(), 1);
    // month index 15 is no month
    let invalid = (24 << 9) | (15 << 5) | 2;
    assert_eq!(t.apply(&[ok(0x08, 7, invalid)]), vec![]);
}
