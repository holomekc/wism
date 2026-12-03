//! The inventory of announced entities, and when an entity that is no longer served is
//! removed from Home Assistant.

use wism_bridge::entities::{Device, Entity, EntityKind};
use wism_bridge::serve::ServedDevice;
use wism_mqtt::inventory::{Inventory, Reconciled};

const MISSES: u32 = 3;

fn device(slug: &str, entities: &[(&str, EntityKind)]) -> ServedDevice {
    ServedDevice {
        device: Device {
            slug: slug.into(),
            name: slug.into(),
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
            })
            .collect(),
    }
}

fn switch() -> EntityKind {
    EntityKind::Switch
}

fn binary() -> EntityKind {
    EntityKind::BinarySensor
}

/// `bm_2_0` with the entities `1` (switch) and `2` (binary sensor), `mm_1` with `3`.
fn all() -> Vec<ServedDevice> {
    vec![
        device("bm_2_0", &[("1", switch()), ("2", binary())]),
        device("mm_1", &[("3", binary())]),
    ]
}

/// `bm_2_0` without its entity `2`.
fn without_2() -> Vec<ServedDevice> {
    vec![
        device("bm_2_0", &[("1", switch())]),
        device("mm_1", &[("3", binary())]),
    ]
}

fn complete(inventory: &Inventory, served: &[ServedDevice]) -> Reconciled {
    inventory.reconcile(served, true, MISSES)
}

/// Runs complete detections of `served` and returns the last result.
fn detections(inventory: Inventory, served: &[ServedDevice], times: usize) -> Reconciled {
    let mut r = complete(&inventory, served);
    for _ in 1..times {
        r = complete(&r.inventory, served);
    }
    r
}

#[test]
fn records_what_is_served() {
    let r = complete(&Inventory::default(), &all());
    assert!(r.removed.is_empty() && r.missing_devices.is_empty());
    assert_eq!(r.inventory.platform("bm_2_0", "1"), Some("switch"));
    assert_eq!(r.inventory.platform("bm_2_0", "2"), Some("binary_sensor"));
    assert_eq!(r.inventory.platform("mm_1", "3"), Some("binary_sensor"));
    assert!(r.inventory.tombstones("bm_2_0").is_empty());
}

#[test]
fn an_entity_is_removed_after_three_complete_detections_without_it() {
    let start = complete(&Inventory::default(), &all()).inventory;

    let r = detections(start.clone(), &without_2(), 2);
    assert!(r.removed.is_empty());
    assert_eq!(r.inventory.misses("bm_2_0", "2"), Some(2));
    assert!(r.inventory.tombstones("bm_2_0").is_empty());

    let r = detections(start, &without_2(), 3);
    assert_eq!(r.removed, [("bm_2_0".to_owned(), "2".to_owned())]);
    // announced with its platform only, which makes Home Assistant remove it
    assert_eq!(
        r.inventory.tombstones("bm_2_0"),
        [("2".to_owned(), "binary_sensor")]
    );

    // at the next complete detection the removal is done and the entity forgotten
    let next = complete(&r.inventory, &without_2());
    assert!(next.removed.is_empty());
    assert!(next.inventory.tombstones("bm_2_0").is_empty());
    assert_eq!(next.inventory.platform("bm_2_0", "2"), None);
    assert_eq!(next.inventory.platform("bm_2_0", "1"), Some("switch"));
}

#[test]
fn the_number_of_misses_is_configurable() {
    let start = complete(&Inventory::default(), &all()).inventory;
    let r = start.reconcile(&without_2(), true, 1);
    assert_eq!(r.removed, [("bm_2_0".to_owned(), "2".to_owned())]);
}

#[test]
fn reappearing_resets_the_count() {
    let start = complete(&Inventory::default(), &all()).inventory;
    let missed_twice = detections(start, &without_2(), 2).inventory;
    let back = complete(&missed_twice, &all()).inventory;
    assert_eq!(back.misses("bm_2_0", "2"), Some(0));
    let r = detections(back, &without_2(), 2);
    assert!(r.removed.is_empty(), "the misses start again");
}

#[test]
fn a_removed_entity_that_reappears_is_announced_again() {
    let start = complete(&Inventory::default(), &all()).inventory;
    let removed = detections(start, &without_2(), 3).inventory;
    let back = complete(&removed, &all()).inventory;
    assert!(back.tombstones("bm_2_0").is_empty());
    assert_eq!(back.misses("bm_2_0", "2"), Some(0));
}

#[test]
fn an_incomplete_detection_neither_counts_nor_removes() {
    let start = complete(&Inventory::default(), &all()).inventory;
    let missed_twice = detections(start, &without_2(), 2).inventory;
    let mut r = missed_twice.reconcile(&without_2(), false, MISSES);
    for _ in 0..5 {
        r = r.inventory.reconcile(&without_2(), false, MISSES);
    }
    assert!(r.removed.is_empty());
    assert_eq!(r.inventory.misses("bm_2_0", "2"), Some(2));
    // what is served is still recorded
    let new = vec![device("bm_2_0", &[("1", switch()), ("9", binary())])];
    let r = missed_twice.reconcile(&new, false, MISSES);
    assert_eq!(r.inventory.platform("bm_2_0", "9"), Some("binary_sensor"));
}

#[test]
fn an_incomplete_detection_keeps_a_removal_announced() {
    let start = complete(&Inventory::default(), &all()).inventory;
    let removed = detections(start, &without_2(), 3).inventory;
    let r = removed.reconcile(&without_2(), false, MISSES);
    assert_eq!(
        r.inventory.tombstones("bm_2_0"),
        [("2".to_owned(), "binary_sensor")]
    );
}

#[test]
fn a_missing_device_is_never_removed() {
    let start = complete(&Inventory::default(), &all()).inventory;
    let only_bm = vec![device("bm_2_0", &[("1", switch()), ("2", binary())])];
    let r = detections(start.clone(), &only_bm, 10);
    assert_eq!(r.missing_devices, ["mm_1"]);
    assert!(r.removed.is_empty());
    assert_eq!(r.inventory.misses("mm_1", "3"), Some(0));
    assert!(r.inventory.tombstones("mm_1").is_empty());
    // when it is back, nothing was lost
    let back = complete(&r.inventory, &all());
    assert!(back.missing_devices.is_empty());
    assert_eq!(back.inventory, start);
}

#[test]
fn a_changed_platform_is_recorded() {
    let start = complete(&Inventory::default(), &all()).inventory;
    let changed = vec![
        device("bm_2_0", &[("1", switch()), ("2", switch())]),
        device("mm_1", &[("3", binary())]),
    ];
    let r = complete(&start, &changed);
    assert_eq!(r.inventory.platform("bm_2_0", "2"), Some("switch"));
}

#[test]
fn round_trips_through_json() {
    let start = complete(&Inventory::default(), &all()).inventory;
    let r = detections(start, &without_2(), 3);
    let missed = complete(&r.inventory, &[device("bm_2_0", &[]), device("mm_1", &[])]);
    let json = missed.inventory.to_json();
    assert_eq!(Inventory::parse(&json).unwrap(), missed.inventory);
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["format"], 1);
    assert_eq!(
        value["devices"]["bm_2_0"]["1"],
        serde_json::json!({"platform": "switch", "misses": 1})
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
