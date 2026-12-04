//! The inventory of announced entities, and when an entity that is no longer served is
//! removed from Home Assistant.

use std::collections::{BTreeSet, HashMap};

use serde_json::json;
use wism_bridge::entities::{Device, Entity, EntityKind};
use wism_bridge::sampling::SamplingClass;
use wism_bridge::serve::{DetectionGap, ReadAddress, Served, ServedDevice};
use wism_mqtt::inventory::{Inventory, NotCounted, Reconciled, Rules};

const HOUR: u64 = 3600;
const DAY: u64 = 24 * HOUR;
/// Some time in 2027.
const T0: u64 = 1_800_000_000;
const RULES: Rules = Rules {
    misses: 3,
    min_age_secs: DAY,
};

fn device(slug: &str, entities: &[(&str, EntityKind)]) -> ServedDevice {
    ServedDevice {
        device: Device {
            slug: slug.into(),
            name: slug.into(),
            german_name: String::new(),
            name_index: None,
            model: "BM-2".into(),
            sw_version: None,
            via: None,
        },
        entities: entities
            .iter()
            .map(|(key, kind)| Entity {
                key: (*key).into(),
                unique_id: format!("u_{slug}_{key}"),
                name: (*key).into(),
                kind: kind.clone(),
                category: None,
                enabled_by_default: true,
                sampling: SamplingClass::Measured,
            })
            .collect(),
    }
}

fn served(devices: Vec<ServedDevice>) -> Served {
    Served {
        devices,
        points: vec![],
        targets: HashMap::new(),
        info: json!({}),
        gaps: vec![],
        refused_reads: BTreeSet::new(),
    }
}

fn read(infonumber: u16) -> ReadAddress {
    ReadAddress {
        bus_address: 0x08,
        service: None,
        infonumber,
    }
}

fn switch() -> EntityKind {
    EntityKind::Switch
}

fn binary() -> EntityKind {
    EntityKind::BinarySensor
}

/// `bm_2_0` with the entities `1` (switch) and `2` (binary sensor), `mm_1` with `3`.
fn all() -> Served {
    served(vec![
        device("bm_2_0", &[("1", switch()), ("2", binary())]),
        device("mm_1", &[("3", binary())]),
    ])
}

/// `bm_2_0` without its entity `2`.
fn without_2() -> Served {
    served(vec![
        device("bm_2_0", &[("1", switch())]),
        device("mm_1", &[("3", binary())]),
    ])
}

/// The inventory after a first detection of everything.
fn start() -> Inventory {
    Inventory::default().reconcile(&all(), T0, RULES).inventory
}

/// Detections of `served` at the given times, starting from `inventory`; the last result.
fn detections(inventory: Inventory, served: &Served, times: &[u64]) -> Reconciled {
    let mut r = Reconciled {
        inventory,
        removed: vec![],
        missing_devices: vec![],
        replaced: vec![],
        not_counted: None,
    };
    for &now in times {
        r = r.inventory.reconcile(served, now, RULES);
    }
    r
}

const REMOVED: [(&str, &str); 1] = [("bm_2_0", "2")];

fn removed(r: &Reconciled) -> Vec<(&str, &str)> {
    r.removed
        .iter()
        .map(|(d, k)| (d.as_str(), k.as_str()))
        .collect()
}

#[test]
fn records_what_is_served() {
    let r = Inventory::default().reconcile(&all(), T0, RULES);
    assert!(r.removed.is_empty() && r.missing_devices.is_empty());
    assert_eq!(r.inventory.platform("bm_2_0", "1"), Some("switch"));
    assert_eq!(r.inventory.platform("bm_2_0", "2"), Some("binary_sensor"));
    assert_eq!(r.inventory.platform("mm_1", "3"), Some("binary_sensor"));
    assert!(r.inventory.tombstones("bm_2_0").is_empty());
}

#[test]
fn an_entity_is_removed_after_three_misses_over_at_least_a_day() {
    let r = detections(start(), &without_2(), &[T0 + HOUR, T0 + 2 * HOUR]);
    assert!(r.removed.is_empty());
    assert_eq!(r.inventory.misses("bm_2_0", "2"), Some(2));

    // three misses within minutes (a reconnect burst, a restart loop) are not enough
    let r = detections(r.inventory, &without_2(), &[T0 + 3 * HOUR]);
    assert!(r.removed.is_empty());
    assert_eq!(r.inventory.misses("bm_2_0", "2"), Some(3));

    // a day after the first miss
    let r = detections(r.inventory, &without_2(), &[T0 + HOUR + DAY]);
    assert_eq!(removed(&r), REMOVED);
    // announced with its platform only, which makes Home Assistant remove it
    assert_eq!(
        r.inventory.tombstones("bm_2_0"),
        [("2".to_owned(), "binary_sensor")]
    );

    // at the next complete detection the removal is done and the entity forgotten
    let next = detections(r.inventory, &without_2(), &[T0 + 2 * DAY]);
    assert!(next.removed.is_empty());
    assert!(next.inventory.tombstones("bm_2_0").is_empty());
    assert_eq!(next.inventory.platform("bm_2_0", "2"), None);
    assert_eq!(next.inventory.platform("bm_2_0", "1"), Some("switch"));
}

#[test]
fn a_long_absence_alone_is_not_enough() {
    let r = detections(start(), &without_2(), &[T0 + DAY, T0 + 5 * DAY]);
    assert!(r.removed.is_empty());
}

#[test]
fn misses_and_age_are_configurable() {
    let rules = Rules {
        misses: 1,
        min_age_secs: 0,
    };
    let r = start().reconcile(&without_2(), T0 + 1, rules);
    assert_eq!(removed(&r), REMOVED);
}

#[test]
fn reappearing_resets_the_count_and_the_age() {
    let missed = detections(start(), &without_2(), &[T0 + HOUR, T0 + 2 * HOUR]).inventory;
    let back = detections(missed, &all(), &[T0 + 3 * HOUR]).inventory;
    assert_eq!(back.misses("bm_2_0", "2"), Some(0));
    let r = detections(back, &without_2(), &[T0 + 2 * DAY, T0 + 2 * DAY + 1]);
    assert!(r.removed.is_empty(), "the misses start again");
    // the age counts from the first miss after it was back
    let r = detections(r.inventory, &without_2(), &[T0 + 2 * DAY + 2]);
    assert!(r.removed.is_empty());
    let r = detections(r.inventory, &without_2(), &[T0 + 3 * DAY]);
    assert_eq!(removed(&r), REMOVED);
}

#[test]
fn a_removed_entity_that_reappears_is_announced_again() {
    let gone = detections(start(), &without_2(), &[T0 + 1, T0 + 2, T0 + 1 + DAY]).inventory;
    assert_eq!(gone.tombstones("bm_2_0").len(), 1);
    let back = detections(gone, &all(), &[T0 + 2 * DAY]).inventory;
    assert!(back.tombstones("bm_2_0").is_empty());
    assert_eq!(back.misses("bm_2_0", "2"), Some(0));
}

#[test]
fn an_incomplete_detection_neither_counts_nor_removes() {
    let missed = detections(start(), &without_2(), &[T0 + 1, T0 + 2]).inventory;
    let mut partial = without_2();
    partial.gaps = vec![DetectionGap::UnansweredReads(1)];
    let r = detections(
        missed.clone(),
        &partial,
        &[T0 + DAY, T0 + 2 * DAY, T0 + 3 * DAY],
    );
    assert!(r.removed.is_empty());
    assert_eq!(r.not_counted, Some(NotCounted::Incomplete));
    assert_eq!(r.inventory.misses("bm_2_0", "2"), Some(2));
    // what is served is still recorded
    let mut new = served(vec![device("bm_2_0", &[("1", switch()), ("9", binary())])]);
    new.gaps = vec![DetectionGap::UnknownFirmware];
    let r = missed.reconcile(&new, T0 + DAY, RULES);
    assert_eq!(r.inventory.platform("bm_2_0", "9"), Some("binary_sensor"));
}

#[test]
fn an_incomplete_detection_keeps_a_removal_announced() {
    let gone = detections(start(), &without_2(), &[T0 + 1, T0 + 2, T0 + 1 + DAY]).inventory;
    let mut partial = without_2();
    partial.gaps = vec![DetectionGap::SkippedDevices(1)];
    let r = gone.reconcile(&partial, T0 + 2 * DAY, RULES);
    assert_eq!(
        r.inventory.tombstones("bm_2_0"),
        [("2".to_owned(), "binary_sensor")]
    );
}

/// A refusal (`ER`) that comes and goes, e.g. of a firmware read, changes what is selected
/// although the detection looks complete.
#[test]
fn a_detection_counts_only_with_the_refused_reads_of_the_one_before() {
    let mut refusing = without_2();
    refusing.refused_reads = BTreeSet::from([read(10033)]);
    let missed = detections(start(), &without_2(), &[T0 + 1, T0 + 2]).inventory;

    let r = missed.reconcile(&refusing, T0 + DAY, RULES);
    assert!(r.removed.is_empty());
    assert_eq!(r.not_counted, Some(NotCounted::RefusedReadsChanged));
    assert_eq!(r.inventory.misses("bm_2_0", "2"), Some(2));

    // the same refusals again: counts
    let r = r.inventory.reconcile(&refusing, T0 + DAY + 1, RULES);
    assert_eq!(r.not_counted, None);
    assert_eq!(removed(&r), REMOVED);
}

/// A new inventory has no entity that could count as gone, so there is nothing to compare the
/// refusals with: the first detection counts, whatever the gateway refused.
#[test]
fn the_first_detection_of_a_new_inventory_counts() {
    for refused in [BTreeSet::new(), BTreeSet::from([read(10033)])] {
        let mut first = all();
        first.refused_reads = refused.clone();
        let r = Inventory::default().reconcile(&first, T0, RULES);
        assert_eq!(r.not_counted, None, "{refused:?}");
        // and the refusals are recorded for the next one
        let r = r.inventory.reconcile(&first, T0 + 1, RULES);
        assert_eq!(r.not_counted, None, "{refused:?}");
    }
}

#[test]
fn the_first_refused_reads_are_only_recorded() {
    // an inventory that never saw a complete detection
    let unknown = Inventory::parse(
        r#"{"format": 1, "devices": {"bm_2_0": {"1": {"platform": "switch"},
            "2": {"platform": "binary_sensor", "misses": 2, "missing_since": 1}}}}"#,
    )
    .unwrap();
    let r = unknown.reconcile(&without_2(), T0 + DAY, RULES);
    assert_eq!(r.not_counted, Some(NotCounted::RefusedReadsUnknown));
    assert!(r.removed.is_empty());
    let r = r.inventory.reconcile(&without_2(), T0 + DAY + 1, RULES);
    assert_eq!(removed(&r), REMOVED);
}

/// Without a real-time clock the time can be 1970 until NTP answers.
#[test]
fn nothing_counts_while_the_clock_is_not_set() {
    let r = detections(start(), &without_2(), &[T0 + 1, T0 + 2]);
    let r = r.inventory.reconcile(&without_2(), 1000, RULES);
    assert_eq!(r.not_counted, Some(NotCounted::ClockNotSet));
    assert_eq!(r.inventory.misses("bm_2_0", "2"), Some(2));
}

#[test]
fn a_missing_device_is_never_removed() {
    let only_bm = served(vec![device("bm_2_0", &[("1", switch()), ("2", binary())])]);
    let times: Vec<u64> = (1..10).map(|d| T0 + d * DAY).collect();
    let r = detections(start(), &only_bm, &times);
    assert_eq!(r.missing_devices, ["mm_1"]);
    assert!(r.removed.is_empty());
    assert_eq!(r.inventory.misses("mm_1", "3"), Some(0));
    assert!(r.inventory.tombstones("mm_1").is_empty());
    // when it is back, nothing was lost
    let back = detections(r.inventory, &all(), &[T0 + 20 * DAY]);
    assert!(back.missing_devices.is_empty());
    assert_eq!(back.inventory, start());
}

/// Home Assistant keeps the component of the old platform next to the new one.
#[test]
fn the_old_platform_of_a_changed_entity_is_removed() {
    let changed = served(vec![
        device("bm_2_0", &[("1", switch()), ("2", switch())]),
        device("mm_1", &[("3", binary())]),
    ]);
    let r = start().reconcile(&changed, T0 + 1, RULES);
    assert_eq!(r.inventory.platform("bm_2_0", "2"), Some("switch"));
    assert_eq!(
        r.replaced,
        [(
            "bm_2_0".to_owned(),
            "2".to_owned(),
            "binary_sensor".to_owned()
        )]
    );
    assert_eq!(
        r.inventory.replaced("bm_2_0"),
        [("2".to_owned(), "binary_sensor")]
    );
    // announced until the next complete detection
    let next = r.inventory.reconcile(&changed, T0 + 2, RULES);
    assert!(next.replaced.is_empty());
    assert!(next.inventory.replaced("bm_2_0").is_empty());
}

#[test]
fn round_trips_through_json() {
    let mut refusing = without_2();
    refusing.refused_reads = BTreeSet::from([read(10033), read(2751)]);
    let r = detections(start(), &refusing, &[T0 + 1, T0 + 2]);
    let json = r.inventory.to_json();
    assert_eq!(Inventory::parse(&json).unwrap(), r.inventory);
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["format"], 1);
    assert_eq!(
        value["refused_reads"],
        json!([[8, null, 2751], [8, null, 10033]])
    );
    assert_eq!(
        value["devices"]["bm_2_0"]["2"],
        json!({"platform": "binary_sensor", "misses": 1, "missing_since": T0 + 2})
    );
    assert_eq!(
        value["devices"]["bm_2_0"]["1"],
        json!({"platform": "switch"})
    );
}

#[test]
fn garbage_and_other_formats_are_errors() {
    assert!(Inventory::parse("not json").is_err());
    assert!(Inventory::parse("[]").is_err());
    assert!(Inventory::parse(r#"{"format": 2, "devices": {}}"#).is_err());
    assert!(Inventory::parse(r#"{"devices": {}}"#).is_err());
    assert_eq!(
        Inventory::parse(r#"{"format": 1, "devices": {}}"#).unwrap(),
        Inventory::default()
    );
}
