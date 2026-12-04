//! Home Assistant MQTT discovery: one device-based discovery message per WOLF device, with
//! one component per parameter. State topics carry language-neutral values (numbers, option
//! keys); names and option texts in discovery are translated.

use serde_json::{Value, json};
use wism_bridge::entities::{Category, Device, Entity, EntityKind, Options};
use wism_bridge::sampling::SamplingClass;
use wism_mqtt::topics::Topics;

fn topics() -> Topics {
    Topics::new("wism", "homeassistant", "ism7")
}

fn boiler() -> Device {
    Device {
        slug: "cgb_2_1".into(),
        name: "Heat generator 1".into(),
        german_name: String::new(),
        name_index: None,
        model: "CGB-2".into(),
        sw_version: Some("1.1".into()),
        via: None,
    }
}

fn entity(key: &str, kind: EntityKind) -> Entity {
    Entity {
        key: key.into(),
        unique_id: format!("wism_ism7_cgb_2_1_{key}"),
        name: format!("Parameter {key}"),
        kind,
        category: None,
        enabled_by_default: true,
        sampling: SamplingClass::Measured,
    }
}

fn component<'a>(msg: &'a Value, key: &str) -> &'a Value {
    &msg["components"][key]
}

#[test]
fn topics_follow_the_schema() {
    let t = topics();
    assert_eq!(t.bridge_state(), "wism/bridge/state");
    assert_eq!(t.state("cgb_2_1", "180012"), "wism/cgb_2_1/180012");
    assert_eq!(t.command("cgb_2_1", "180012"), "wism/cgb_2_1/180012/set");
    assert_eq!(
        t.discovery("cgb_2_1"),
        "homeassistant/device/wism_ism7_cgb_2_1/config"
    );
    assert_eq!(t.command_subscription(), "wism/+/+/set");
    // per bridge: two bridges on one prefix must not count each other's entities
    assert_eq!(t.bridge_inventory(), "wism/bridge/ism7/inventory");
    assert_eq!(
        t.parse_command("wism/cgb_2_1/180012/set"),
        Some(("cgb_2_1", "180012"))
    );
    assert_eq!(t.parse_command("wism/cgb_2_1/180012"), None);
    assert_eq!(t.parse_command("other/cgb_2_1/180012/set"), None);
}

#[test]
fn device_block_origin_and_availability() {
    let msg = topics().device_discovery(&boiler(), &[], "0.2.0");
    assert_eq!(
        msg["device"],
        json!({
            "identifiers": ["wism_ism7_cgb_2_1"],
            "name": "Heat generator 1",
            "manufacturer": "WOLF",
            "model": "CGB-2",
            "sw_version": "1.1",
            "via_device": "wism_ism7"
        })
    );
    assert_eq!(msg["origin"]["name"], "wism");
    assert_eq!(msg["origin"]["sw_version"], "0.2.0");
    assert_eq!(msg["availability_topic"], "wism/bridge/state");
    assert_eq!(msg["components"], json!({}));
}

#[test]
fn hosted_devices_point_to_their_host() {
    let mut mixer = boiler();
    mixer.slug = "mk_bm_2_1".into();
    mixer.via = Some("mm_1".into());
    let msg = topics().device_discovery(&mixer, &[], "0.2.0");
    assert_eq!(msg["device"]["via_device"], "wism_ism7_mm_1");
}

#[test]
fn read_only_numbers_are_sensors() {
    let e = entity(
        "180012",
        EntityKind::Sensor {
            unit: Some("°C".into()),
            device_class: Some("temperature".into()),
            state_class: Some("measurement".into()),
            decimals: Some(1),
        },
    );
    let msg = topics().device_discovery(&boiler(), &[e], "0.2.0");
    assert_eq!(
        component(&msg, "180012"),
        &json!({
            "platform": "sensor",
            "unique_id": "wism_ism7_cgb_2_1_180012",
            "name": "Parameter 180012",
            "state_topic": "wism/cgb_2_1/180012",
            "value_template": "{{ 'None' if value == '' else value }}",
            "unit_of_measurement": "°C",
            "device_class": "temperature",
            "state_class": "measurement",
            "suggested_display_precision": 1
        })
    );
}

#[test]
fn whole_numbers_have_precision_zero_and_unknown_precision_is_left_out() {
    let sensor = |decimals| {
        entity(
            "1",
            EntityKind::Sensor {
                unit: None,
                device_class: None,
                state_class: None,
                decimals,
            },
        )
    };
    let msg = topics().device_discovery(&boiler(), &[sensor(Some(0))], "0.2.0");
    assert_eq!(component(&msg, "1")["suggested_display_precision"], 0);
    let msg = topics().device_discovery(&boiler(), &[sensor(None)], "0.2.0");
    assert!(
        component(&msg, "1")
            .get("suggested_display_precision")
            .is_none()
    );
}

#[test]
fn writable_numbers_are_numbers() {
    let e = entity(
        "10000",
        EntityKind::Number {
            unit: Some("°C".into()),
            device_class: Some("temperature".into()),
            min: 5.0,
            max: 30.0,
            step: 0.5,
            decimals: Some(1),
        },
    );
    let msg = topics().device_discovery(&boiler(), &[e], "0.2.0");
    let c = component(&msg, "10000");
    assert_eq!(c["platform"], "number");
    assert_eq!(c["command_topic"], "wism/cgb_2_1/10000/set");
    assert_eq!(
        (c["min"].as_f64(), c["max"].as_f64(), c["step"].as_f64()),
        (Some(5.0), Some(30.0), Some(0.5))
    );
    assert_eq!(c["mode"], "box");
    assert_eq!(c["unit_of_measurement"], "°C");
    // No device class: Home Assistant would convert the value to the user's unit system
    // (21.5 °C shown as 70.7 °F, 70 °F written back as 21.11 °C), and wism refuses values off
    // the step.
    assert!(c.get("device_class").is_none());
    // MQTT numbers have no display precision option (Home Assistant drops unknown options);
    // their step sets the precision shown
    assert!(c.get("suggested_display_precision").is_none());
}

#[test]
fn option_lists_map_keys_to_translated_texts() {
    let options = Options(vec![
        (0, "Off".into()),
        (1, "On".into()),
        (2, "Auto".into()),
    ]);
    let sensor = topics().device_discovery(
        &boiler(),
        &[entity(
            "1",
            EntityKind::Enum {
                options: options.clone(),
            },
        )],
        "0.2.0",
    );
    let c = component(&sensor, "1");
    assert_eq!(c["platform"], "sensor");
    assert_eq!(c["device_class"], "enum");
    assert_eq!(c["options"], json!(["Off", "On", "Auto"]));
    assert_eq!(
        c["value_template"],
        r#"{{ 'None' if value == '' else {"0": "Off", "1": "On", "2": "Auto"}.get(value, value) }}"#
    );

    let select = topics().device_discovery(
        &boiler(),
        &[entity("2", EntityKind::Select { options })],
        "0.2.0",
    );
    let c = component(&select, "2");
    assert_eq!(c["platform"], "select");
    assert_eq!(c["command_topic"], "wism/cgb_2_1/2/set");
    assert_eq!(
        c["command_template"],
        r#"{{ {"Off": "0", "On": "1", "Auto": "2"}.get(value, value) }}"#
    );
}

#[test]
fn quotes_in_option_texts_are_escaped() {
    let options = Options(vec![(0, "VL/RL \"Max\"".into())]);
    let msg = topics().device_discovery(
        &boiler(),
        &[entity("1", EntityKind::Enum { options })],
        "0.2.0",
    );
    assert_eq!(
        component(&msg, "1")["value_template"],
        r#"{{ 'None' if value == '' else {"0": "VL/RL \"Max\""}.get(value, value) }}"#
    );
}

/// A value that is not known clears its retained topic: Home Assistant gets an empty payload.
/// It would keep the last state (or show an empty text), so every entity turns an empty
/// payload into `None`, which Home Assistant shows as unknown.
#[test]
fn an_empty_payload_is_unknown() {
    let options = Options(vec![(0, "Off".into())]);
    let number = EntityKind::Number {
        unit: None,
        device_class: None,
        min: 0.0,
        max: 1.0,
        step: 1.0,
        decimals: None,
    };
    let sensor = EntityKind::Sensor {
        unit: None,
        device_class: None,
        state_class: None,
        decimals: None,
    };
    let entities = [
        entity("1", sensor),
        entity("2", number),
        entity("3", EntityKind::BinarySensor),
        entity("4", EntityKind::Switch),
        entity(
            "5",
            EntityKind::Enum {
                options: options.clone(),
            },
        ),
        entity("6", EntityKind::Select { options }),
    ];
    let msg = topics().device_discovery(&boiler(), &entities, "0.2.0");
    for key in ["1", "2", "3", "4"] {
        assert_eq!(
            component(&msg, key)["value_template"],
            "{{ 'None' if value == '' else value }}",
            "{key}"
        );
    }
    for key in ["5", "6"] {
        let template = component(&msg, key)["value_template"].as_str().unwrap();
        assert!(
            template.starts_with("{{ 'None' if value == '' else {"),
            "{template}"
        );
    }
}

#[test]
fn binary_values() {
    let msg =
        topics().device_discovery(&boiler(), &[entity("3", EntityKind::BinarySensor)], "0.2.0");
    let c = component(&msg, "3");
    assert_eq!(
        (&c["platform"], &c["payload_on"], &c["payload_off"]),
        (&json!("binary_sensor"), &json!("1"), &json!("0"))
    );
    let msg = topics().device_discovery(&boiler(), &[entity("4", EntityKind::Switch)], "0.2.0");
    let c = component(&msg, "4");
    assert_eq!(
        (&c["platform"], &c["command_topic"]),
        (&json!("switch"), &json!("wism/cgb_2_1/4/set"))
    );
    assert_eq!(
        (
            &c["payload_on"],
            &c["payload_off"],
            &c["state_on"],
            &c["state_off"]
        ),
        (&json!("1"), &json!("0"), &json!("1"), &json!("0"))
    );
}

#[test]
fn expert_parameters_are_hidden_by_default() {
    let mut e = entity(
        "5",
        EntityKind::Sensor {
            unit: None,
            device_class: None,
            state_class: None,
            decimals: None,
        },
    );
    e.category = Some(Category::Diagnostic);
    e.enabled_by_default = false;
    let msg = topics().device_discovery(&boiler(), &[e], "0.2.0");
    let c = component(&msg, "5");
    assert_eq!(
        (&c["entity_category"], &c["enabled_by_default"]),
        (&json!("diagnostic"), &json!(false))
    );
    assert!(
        c.get("unit_of_measurement").is_none(),
        "absent fields are left out"
    );
}

#[test]
fn removed_entities_keep_only_their_platform() {
    let mut msg = topics().device_discovery(&boiler(), &[], "0.2.0");
    wism_mqtt::discovery::mark_removed(&mut msg, &[("7".to_owned(), "sensor")]);
    assert_eq!(msg["components"], json!({"7": {"platform": "sensor"}}));
    assert_eq!(msg["device"]["identifiers"], json!(["wism_ism7_cgb_2_1"]));
}
