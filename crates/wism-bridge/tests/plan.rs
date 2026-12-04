//! From detected devices to what the bridge serves.

#![allow(clippy::unwrap_used)]

use wism_bridge::command::Rule;
use wism_bridge::entities::Access;
use wism_bridge::entities::EntityKind;
use wism_bridge::plan::{DetectedDevice, DetectedParameter, plan};
use wism_bridge::sampling::SamplingClass;
use wism_gateway::plan::ReadItem;
use wism_model::catalog::Catalog;

const CATALOG: &str = r#"{
  "format": 1, "source": "test", "devices": [], "views": [], "conditions": {},
  "parameters": [
    { "ptid": 1, "kind": "numeric", "name": "Kesseltemperatur", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False", "decimals": 1 },
    { "ptid": 2, "kind": "numeric", "name": "Tagtemperatur", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False",
      "min": "5", "max": "30", "step": "0.5", "decimals": 1 },
    { "ptid": 5, "kind": "other", "name": "Intern", "control": "NO_DISPLAY",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 10, "kind": "numeric", "name": "Modbus", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 12, "kind": "numeric", "name": "Volumenstrom", "unit": "l/min", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 14, "kind": "numeric", "name": "Brennerstarts", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 15, "kind": "numeric", "name": "Energiemenge", "unit": "kWh", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" }
  ],
  "converters": [
    { "ctid": 1, "kind": "numeric16", "telegram": 5, "format": "SS10" },
    { "ctid": 2, "kind": "numeric16", "telegram": 8, "format": "SS10" },
    { "ctid": 5, "kind": "numeric16", "telegram": 11, "format": "US" },
    { "ctid": 10, "kind": "unsupported", "template": "ModbusNumericConverterTemplate" },
    { "ctid": 12, "kind": "numeric16", "telegram": 7, "format": "US", "service_read": 42 },
    { "ctid": 14, "kind": "numeric32", "low": 21, "high": 20 },
    { "ctid": 15, "kind": "numeric16", "telegram": 30, "format": "US" }
  ],
  "texts": {
    "Kesseltemperatur": { "en": "Boiler temperature" },
    "Tagtemperatur": { "en": "Day temperature" },
    "Heizgerät": { "en": "Heat generator" },
    "Mischerkreis": { "en": "Mixer circuit" }
  }
}"#;

fn catalog() -> Catalog {
    Catalog::from_json(CATALOG).unwrap()
}

fn param(ptid: u32, writable: bool, expert: bool) -> DetectedParameter {
    DetectedParameter {
        ptid,
        access: Access { writable, expert },
    }
}

fn boiler() -> DetectedDevice {
    DetectedDevice {
        template: "CGB-2".into(),
        name: "Heizgerät".into(),
        index: 0,
        read_address: 0x08,
        write_address: 0x08,
        sw_version: Some("1.40".into()),
        host: None,
        parameters: vec![
            param(1, false, false),
            param(2, true, false),
            param(5, false, false),
            param(10, false, false),
            param(12, false, true),
            param(14, false, true),
            param(15, false, false),
            param(1, false, false),
        ],
    }
}

fn mixer(index: u8) -> DetectedDevice {
    DetectedDevice {
        template: "MM".into(),
        name: "Mischerkreis".into(),
        index,
        read_address: 0x51 + index,
        write_address: 0x41 + index,
        sw_version: None,
        host: None,
        parameters: vec![param(2, true, false)],
    }
}

#[test]
fn hosted_devices_are_served_via_their_host() {
    let circuit = |host: (&str, u8)| DetectedDevice {
        template: "MK_MM".into(),
        index: host.1,
        host: Some((host.0.into(), host.1)),
        ..mixer(host.1)
    };
    // the second circuit's host is not served; a module may name itself as host
    let mut module = mixer(2);
    module.host = Some(("MM".into(), 2));
    let devices = [boiler(), circuit(("CGB-2", 0)), circuit(("MM", 1)), module];
    let served = plan(
        &catalog(),
        &devices,
        "wism_ism7",
        "en",
        serde_json::json!({}),
    );
    let via: Vec<_> = served
        .devices
        .iter()
        .map(|d| (d.device.slug.as_str(), d.device.via.as_deref()))
        .collect();
    assert_eq!(
        via,
        [
            ("cgb_2_0", None),
            ("mk_mm_0", Some("cgb_2_0")),
            ("mk_mm_1", None),
            ("mm_2", None)
        ]
    );
}

#[test]
fn describes_devices_and_their_displayable_parameters() {
    let served = plan(
        &catalog(),
        &[boiler()],
        "wism_ism7",
        "en",
        serde_json::json!({}),
    );
    assert_eq!(served.devices.len(), 1);
    let d = &served.devices[0];
    assert_eq!(d.device.slug, "cgb_2_0");
    assert_eq!(d.device.name, "Heat generator");
    assert_eq!(d.device.model, "CGB-2");
    assert_eq!(d.device.sw_version.as_deref(), Some("1.40"));

    // NO_DISPLAY and undecodable parameters are left out, duplicates appear once
    let keys: Vec<&str> = d.entities.iter().map(|e| e.key.as_str()).collect();
    assert_eq!(keys, ["1", "2", "12", "14", "15"]);
    assert_eq!(d.entities[0].unique_id, "wism_ism7_cgb_2_0_1");
    assert_eq!(d.entities[0].name, "Boiler temperature");
    assert!(matches!(d.entities[1].kind, EntityKind::Number { .. }));
    // expert parameters are there, but disabled
    assert!(!d.entities[2].enabled_by_default);
}

/// Everything is read from the read address, in sampling classes (see `tests/sampling.rs`):
/// settings and counters, which change seldom, are slow.
#[test]
fn reads_from_the_read_address_and_samples_settings_and_counters_less_often() {
    let served = plan(
        &catalog(),
        &[boiler()],
        "wism_ism7",
        "en",
        serde_json::json!({}),
    );
    assert_eq!(served.points.len(), 5);
    let p = served.points.iter().find(|p| p.key == "12").unwrap();
    assert_eq!(
        (p.device.as_str(), p.source, p.telegrams.clone()),
        ("cgb_2_0", (0x08, Some(42)), vec![7])
    );

    let item = |telegrams: &[u16], service| ReadItem {
        bus_address: 0x08,
        telegrams: telegrams.to_vec(),
        service,
    };
    // without WOLF data on the template, a temperature users see is fast
    assert_eq!(served.reads(SamplingClass::Fast), [item(&[5], None)]);
    assert_eq!(
        served.reads(SamplingClass::Measured),
        [item(&[7], Some(42))]
    );
    assert_eq!(
        served.reads(SamplingClass::Slow),
        [item(&[8], None), item(&[20, 21], None), item(&[30], None)]
    );
}

#[test]
fn writes_go_to_the_write_address_of_writable_parameters_only() {
    let served = plan(
        &catalog(),
        &[mixer(0), mixer(1)],
        "wism_ism7",
        "en",
        serde_json::json!({}),
    );
    assert_eq!(served.targets.len(), 2);
    let t = &served.targets[&("mm_1".to_owned(), "2".to_owned())];
    assert_eq!(t.bus_address, 0x42);
    assert_eq!(t.telegrams, [8]);
    assert!(matches!(t.rule, Rule::Range { .. }));

    let boiler = plan(
        &catalog(),
        &[boiler()],
        "wism_ism7",
        "en",
        serde_json::json!({}),
    );
    let writable: Vec<_> = boiler.targets.keys().map(|(_, k)| k.as_str()).collect();
    assert_eq!(writable, ["2"]);
}

#[test]
fn numbers_devices_that_share_a_name() {
    let served = plan(
        &catalog(),
        &[boiler(), mixer(1), mixer(2)],
        "wism_ism7",
        "en",
        serde_json::json!({}),
    );
    let names: Vec<_> = served
        .devices
        .iter()
        .map(|d| (d.device.slug.as_str(), d.device.name.as_str()))
        .collect();
    assert_eq!(
        names,
        [
            ("cgb_2_0", "Heat generator"),
            ("mm_1", "Mixer circuit 1"),
            ("mm_2", "Mixer circuit 2"),
        ]
    );
    // For translation keys: the German name, and the index only where it is appended.
    let sources: Vec<_> = served
        .devices
        .iter()
        .map(|d| (d.device.german_name.as_str(), d.device.name_index))
        .collect();
    assert_eq!(
        sources,
        [
            ("Heizgerät", None),
            ("Mischerkreis", Some(1)),
            ("Mischerkreis", Some(2))
        ]
    );
}

#[test]
fn leaves_out_devices_without_parameters_to_show() {
    let mut empty = boiler();
    empty.parameters = vec![param(5, false, false)];
    let served = plan(
        &catalog(),
        &[empty],
        "wism_ism7",
        "en",
        serde_json::json!({}),
    );
    assert!(served.devices.is_empty());
}

#[test]
fn unique_ids_start_with_the_given_prefix() {
    // the native integration uses its config entry's unique id
    let served = plan(
        &catalog(),
        &[boiler()],
        "entry42",
        "en",
        serde_json::json!({}),
    );
    let ids: Vec<_> = served.devices[0]
        .entities
        .iter()
        .map(|e| e.unique_id.as_str())
        .collect();
    assert_eq!(
        ids,
        [
            "entry42_cgb_2_0_1",
            "entry42_cgb_2_0_2",
            "entry42_cgb_2_0_12",
            "entry42_cgb_2_0_14",
            "entry42_cgb_2_0_15"
        ]
    );
}
