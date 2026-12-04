//! Sampling classes: which values the gateway samples fast, which less often.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

use wism_bridge::entities::Access;
use wism_bridge::plan::{DetectedDevice, DetectedParameter, plan};
use wism_bridge::sampling::{Overrides, Sampling, SamplingClass, SamplingError, bus_load};
use wism_model::catalog::Catalog;
use wism_proto::bundle::RequestEntry;

use SamplingClass::{Fast, Measured, Slow};

/// A boiler with a plant schematic and values recorded in the history (`protocol`), and a
/// remote control without either.
const CATALOG: &str = r#"{
  "format": 1, "source": "test", "views": [], "conditions": {},
  "devices": [
    { "dtid": 1000, "name": "CGB-2", "parameters": [
      { "ptid": 1, "expert_only": false },
      { "ptid": 2, "expert_only": false },
      { "ptid": 3, "schematic": true },
      { "ptid": 4, "expert_only": false },
      { "ptid": 5 },
      { "ptid": 6, "expert_only": false },
      { "ptid": 7, "expert_only": false },
      { "ptid": 8 },
      { "ptid": 9, "expert_only": false },
      { "ptid": 10, "expert_only": false },
      { "ptid": 11, "expert_only": false },
      { "ptid": 12, "expert_only": false, "schematic": true }
    ] },
    { "dtid": 2000, "name": "DFB", "parameters": [
      { "ptid": 20, "expert_only": false },
      { "ptid": 21 },
      { "ptid": 22, "expert_only": false },
      { "ptid": 23, "expert_only": false }
    ] }
  ],
  "parameters": [
    { "ptid": 1, "kind": "numeric", "name": "Kesseltemperatur", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False", "protocol": true },
    { "ptid": 2, "kind": "numeric", "name": "Tagtemperatur", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False",
      "min": "5", "max": "30", "protocol": true },
    { "ptid": 3, "kind": "numeric", "name": "Abgastemperatur", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 4, "kind": "numeric", "name": "Anlagendruck", "unit": "bar", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 5, "kind": "numeric", "name": "Eingang E3", "unit": "%", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False", "protocol": true },
    { "ptid": 6, "kind": "numeric", "name": "Brennerstarts", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 7, "kind": "numeric", "name": "Firmware", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 8, "kind": "numeric", "name": "IO-Istwert", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False", "protocol": true },
    { "ptid": 9, "kind": "numeric", "name": "Modulationsgrad", "unit": "%", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 10, "kind": "numeric", "name": "Warmwassersolltemperatur", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False", "protocol": true },
    { "ptid": 11, "kind": "numeric", "name": "Gemittelte Außentemperatur", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False", "protocol": true },
    { "ptid": 12, "kind": "numeric", "name": "Anlagendruck", "unit": "bar", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False", "protocol": true },
    { "ptid": 20, "kind": "numeric", "name": "Raumtemperatur", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 21, "kind": "numeric", "name": "Raumtemperatur Fühler", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 22, "kind": "list", "name": "Status", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False",
      "options": [ { "value": 0, "text": "Aus" }, { "value": 1, "text": "Ein" } ] },
    { "ptid": 23, "kind": "list", "name": "Programm", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False",
      "options": [ { "value": 0, "text": "Standby" }, { "value": 1, "text": "Auto" } ] }
  ],
  "converters": [
    { "ctid": 1, "kind": "numeric16", "telegram": 1, "format": "SS10" },
    { "ctid": 2, "kind": "numeric16", "telegram": 2, "format": "SS10" },
    { "ctid": 3, "kind": "numeric16", "telegram": 3, "format": "SS10" },
    { "ctid": 4, "kind": "numeric16", "telegram": 4, "format": "SS10" },
    { "ctid": 5, "kind": "numeric16", "telegram": 5, "format": "US" },
    { "ctid": 6, "kind": "numeric32", "low": 61, "high": 60 },
    { "ctid": 7, "kind": "numeric16", "telegram": 7, "format": "SS100" },
    { "ctid": 8, "kind": "numeric16", "telegram": 8, "format": "US" },
    { "ctid": 9, "kind": "numeric16", "telegram": 9, "format": "US" },
    { "ctid": 10, "kind": "numeric16", "telegram": 10, "format": "SS10" },
    { "ctid": 11, "kind": "numeric16", "telegram": 11, "format": "SS10" },
    { "ctid": 12, "kind": "numeric16", "telegram": 12, "format": "SS100" },
    { "ctid": 20, "kind": "numeric16", "telegram": 20, "format": "SS10" },
    { "ctid": 21, "kind": "numeric16", "telegram": 21, "format": "SS10" },
    { "ctid": 22, "kind": "numeric16", "telegram": 22, "format": "US" },
    { "ctid": 23, "kind": "numeric16", "telegram": 23, "format": "US" }
  ],
  "texts": {}
}"#;

fn device(template: &str, parameters: &[(u32, bool, bool)]) -> DetectedDevice {
    DetectedDevice {
        template: template.into(),
        name: template.into(),
        index: 0,
        read_address: 0x08,
        write_address: 0x08,
        sw_version: None,
        host: None,
        parameters: parameters
            .iter()
            .map(|&(ptid, writable, expert)| DetectedParameter {
                ptid,
                access: Access { writable, expert },
            })
            .collect(),
    }
}

/// Class per key of every entity, and the same for the points.
fn classes(devices: &[DetectedDevice]) -> BTreeMap<String, SamplingClass> {
    let catalog = Catalog::from_json(CATALOG).unwrap();
    let served = plan(&catalog, devices, "x", "de", serde_json::json!({}));
    let entities: BTreeMap<String, SamplingClass> = served
        .devices
        .iter()
        .flat_map(|d| &d.entities)
        .map(|e| (e.key.clone(), e.sampling))
        .collect();
    let points: BTreeMap<String, SamplingClass> = served
        .points
        .iter()
        .map(|p| (p.key.clone(), p.sampling))
        .collect();
    assert_eq!(entities, points);
    entities
}

#[test]
fn classifies_by_the_wolf_data() {
    let boiler = device(
        "CGB-2",
        &[
            (1, false, false),
            (2, true, false),
            (3, false, true),
            (4, false, false),
            (5, false, true),
            (6, false, false),
            (7, false, true),
            (8, false, true),
            (9, false, false),
            (10, false, false),
            (11, false, false),
            (12, false, false),
        ],
    );
    let expected: BTreeMap<String, SamplingClass> = [
        // recorded in the history and shown to users
        (1, Fast),
        // a setting
        (2, Slow),
        // in the plant schematic, though installer-only
        (3, Fast),
        // a live value that is not recorded
        (4, Measured),
        // recorded, but installer-only
        (5, Measured),
        // a counter
        (6, Slow),
        // a number without a unit that is not recorded: static information
        (7, Slow),
        // recorded numbers without a unit are live
        (8, Measured),
        // a time series of the heating check (modulation)
        (9, Fast),
        // set points, averaged values and pressure follow other values or move slowly, even
        // when recorded, in the schematic or a time series of the heating check
        (10, Measured),
        (11, Measured),
        (12, Measured),
    ]
    .into_iter()
    .map(|(k, c)| (k.to_string(), c))
    .collect();
    assert_eq!(classes(&[boiler]), expected);
}

/// A template without a plant schematic and without recorded values: the temperatures,
/// percentages and on/off states users see are fast.
#[test]
fn templates_without_live_data_fall_back_to_temperatures_and_states() {
    let remote = device(
        "DFB",
        &[
            (20, false, false),
            (21, false, true),
            (22, false, false),
            (23, false, false),
        ],
    );
    let classes: Vec<(String, SamplingClass)> = classes(&[remote]).into_iter().collect();
    assert_eq!(
        classes,
        [
            ("20".into(), Fast),
            ("21".into(), Measured),
            ("22".into(), Fast),
            ("23".into(), Measured),
        ]
    );
}

#[test]
fn overrides_name_device_key_and_class() {
    let overrides: Overrides = " cgb_2_1/180005=fast, mm_1/40027 = slow ,".parse().unwrap();
    assert_eq!(
        overrides.0.into_iter().collect::<Vec<_>>(),
        [
            (("cgb_2_1".into(), "180005".into()), Fast),
            (("mm_1".into(), "40027".into()), Slow),
        ]
    );
    assert!("".parse::<Overrides>().unwrap().is_empty());
    assert_eq!(
        "cgb_2_1/180005=quick".parse::<Overrides>(),
        Err(SamplingError::UnknownClass("quick".into()))
    );
    for bad in ["cgb_2_1/180005", "180005=fast", "/1=fast", "a/b/c=fast"] {
        assert!(bad.parse::<Overrides>().is_err(), "{bad}");
    }
}

#[test]
fn intervals_are_at_least_ten_seconds() {
    let sampling = Sampling {
        fast_secs: 10,
        measured_secs: 30,
        ..Sampling::default()
    };
    assert_eq!(sampling.validate(), Ok(()));
    let too_fast = Sampling {
        fast_secs: 9,
        ..sampling
    };
    assert_eq!(
        too_fast.validate(),
        Err(SamplingError::TooShort {
            class: Fast,
            secs: 9
        })
    );
    let default = Sampling::default();
    assert_eq!(
        (default.fast_secs, default.measured_secs, default.slow_secs),
        (60, 60, 300)
    );
}

/// Each subscribed telegram is one bus read per interval.
#[test]
fn bus_load_is_reads_per_second() {
    let read = |secs| RequestEntry::Read {
        seq: "A;0".into(),
        bus_address: 8,
        infonumbers: vec![1],
        sampling_secs: secs,
        service: None,
    };
    let entries = [read(Some(10)), read(Some(10)), read(Some(300)), read(None)];
    assert!((bus_load(&entries) - (0.2 + 1.0 / 300.0)).abs() < 1e-9);
}
