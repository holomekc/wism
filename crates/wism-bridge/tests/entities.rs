//! How WOLF parameters appear in Home Assistant.

#![allow(clippy::unwrap_used)]

use rust_decimal::Decimal;
use wism_bridge::command::Rule;
use wism_bridge::entities::{Access, describe};
use wism_bridge::entities::{Category, EntityKind, Options};
use wism_model::catalog::Catalog;

const CATALOG: &str = r#"{
  "format": 1, "source": "test", "devices": [], "views": [], "conditions": {},
  "parameters": [
    { "ptid": 1, "kind": "numeric", "name": "Kesseltemperatur", "service_code": "HG01", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False", "decimals": 1 },
    { "ptid": 2, "kind": "numeric", "name": "Tagtemperatur", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False",
      "min": "5", "max": "30", "step": "0.5", "decimals": 1 },
    { "ptid": 3, "kind": "list", "name": "Betriebsart", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False",
      "options": [ { "value": 0, "text": "Standby" }, { "value": 2, "text": "Automatik" } ] },
    { "ptid": 4, "kind": "list", "name": "Brenner", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False",
      "options": [ { "value": 0, "text": "Aus" }, { "value": 1, "text": "Ein" } ] },
    { "ptid": 5, "kind": "other", "name": "Intern", "control": "NO_DISPLAY",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 6, "kind": "numeric", "name": "Spreizung", "unit": "K", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False", "decimals": 1 },
    { "ptid": 7, "kind": "numeric", "name": "Brennerstarts", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 8, "kind": "numeric", "name": "Solarertrag", "unit": "kWh", "internal_unit": "Wh;kWh;MWh", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False", "decimals": 1 },
    { "ptid": 9, "kind": "numeric", "name": "Anlagendruck", "unit": "bar", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 10, "kind": "numeric", "name": "Modbus", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 11, "kind": "numeric", "name": "Pumpe", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" }
  ],
  "converters": [
    { "ctid": 1, "kind": "numeric16", "telegram": 5, "format": "SS10" },
    { "ctid": 2, "kind": "numeric16", "telegram": 8, "format": "SS10" },
    { "ctid": 3, "kind": "numeric16", "telegram": 9, "format": "US" },
    { "ctid": 4, "kind": "numeric16", "telegram": 10, "format": "US" },
    { "ctid": 5, "kind": "numeric16", "telegram": 11, "format": "US" },
    { "ctid": 6, "kind": "numeric16", "telegram": 12, "format": "SS10" },
    { "ctid": 7, "kind": "numeric32", "low": 552, "high": 553 },
    { "ctid": 8, "kind": "solar_statistic", "telegrams": [133, 134, 135] },
    { "ctid": 9, "kind": "numeric16", "telegram": 13, "format": "SS10" },
    { "ctid": 10, "kind": "unsupported", "template": "ModbusNumericConverterTemplate" },
    { "ctid": 11, "kind": "bit", "telegram": 370, "bit": 3, "on_value": 1, "format": "US" }
  ],
  "texts": {
    "Kesseltemperatur": { "en": "Boiler temperature" },
    "Betriebsart": { "en": "Operating mode" },
    "Automatik": { "en": "Automatic" },
    "Aus": { "en": "Off" }, "Ein": { "en": "On" }
  }
}"#;

fn catalog() -> Catalog {
    Catalog::from_json(CATALOG).unwrap()
}

const USER_READ: Access = Access {
    writable: false,
    expert: false,
};
const USER_WRITE: Access = Access {
    writable: true,
    expert: false,
};

#[test]
fn read_only_temperature() {
    let c = catalog();
    let d = describe(&c, 1, USER_READ, "en").unwrap();
    assert_eq!(d.name, "Boiler temperature");
    assert_eq!(
        d.kind,
        EntityKind::Sensor {
            unit: Some("°C".into()),
            device_class: Some("temperature".into()),
            state_class: Some("measurement".into()),
            decimals: Some(1),
        }
    );
    assert_eq!(d.rule, Rule::ReadOnly);
    assert_eq!(d.telegrams, vec![5]);
    assert_eq!((d.category, d.enabled_by_default), (None, true));
    // German, the default language of the data
    assert_eq!(
        describe(&c, 1, USER_READ, "de").unwrap().name,
        "Kesseltemperatur"
    );
}

#[test]
fn writable_setpoint() {
    let d = describe(&catalog(), 2, USER_WRITE, "en").unwrap();
    assert_eq!(
        d.kind,
        EntityKind::Number {
            unit: Some("°C".into()),
            device_class: Some("temperature".into()),
            min: 5.0,
            max: 30.0,
            step: 0.5,
            decimals: Some(1),
        }
    );
    assert_eq!(
        d.rule,
        Rule::Range {
            min: Some(Decimal::new(5, 0)),
            max: Some(Decimal::new(30, 0)),
            step: Some(Decimal::new(5, 1))
        }
    );
}

#[test]
fn writable_option_list_is_a_select_with_translated_texts() {
    let d = describe(&catalog(), 3, USER_WRITE, "en").unwrap();
    assert_eq!(
        d.kind,
        EntityKind::Select {
            options: Options(vec![(0, "Standby".into()), (2, "Automatic".into())])
        }
    );
    assert_eq!(
        d.rule,
        Rule::Options(vec![
            (0, vec!["Standby".into(), "Standby".into()]),
            (2, vec!["Automatik".into(), "Automatic".into()])
        ])
    );
}

#[test]
fn off_on_lists_are_binary() {
    let c = catalog();
    assert_eq!(
        describe(&c, 4, USER_READ, "en").unwrap().kind,
        EntityKind::BinarySensor
    );
    let d = describe(&c, 4, USER_WRITE, "en").unwrap();
    assert_eq!((d.kind, d.rule), (EntityKind::Switch, Rule::OnOff));
    // bits of a status word
    assert_eq!(
        describe(&c, 11, USER_READ, "en").unwrap().kind,
        EntityKind::BinarySensor
    );
}

#[test]
fn hidden_and_unsupported_parameters_are_not_exposed() {
    let c = catalog();
    assert!(describe(&c, 5, USER_READ, "en").is_none(), "NO_DISPLAY");
    assert!(
        describe(&c, 10, USER_READ, "en").is_none(),
        "unsupported converter"
    );
    assert!(
        describe(&c, 99, USER_READ, "en").is_none(),
        "unknown parameter"
    );
}

#[test]
fn temperature_differences_are_shown_in_celsius() {
    let d = describe(&catalog(), 6, USER_READ, "en").unwrap();
    assert_eq!(
        d.kind,
        EntityKind::Sensor {
            unit: Some("°C".into()),
            device_class: None,
            state_class: Some("measurement".into()),
            decimals: Some(1),
        }
    );
}

#[test]
fn counters_and_energy_increase() {
    let c = catalog();
    assert_eq!(
        describe(&c, 7, USER_READ, "en").unwrap().kind,
        EntityKind::Sensor {
            unit: None,
            device_class: None,
            state_class: Some("total_increasing".into()),
            decimals: None,
        }
    );
    // solar statistics are decoded in Wh whatever the display unit says
    assert_eq!(
        describe(&c, 8, USER_READ, "en").unwrap().kind,
        EntityKind::Sensor {
            unit: Some("Wh".into()),
            device_class: Some("energy".into()),
            state_class: Some("total_increasing".into()),
            // the precision of the display unit does not apply to Wh
            decimals: None,
        }
    );
    assert_eq!(
        describe(&c, 9, USER_READ, "en").unwrap().kind,
        EntityKind::Sensor {
            unit: Some("bar".into()),
            device_class: Some("pressure".into()),
            state_class: Some("measurement".into()),
            decimals: None,
        }
    );
}

#[test]
fn expert_parameters_are_categorized_disabled_and_carry_their_code() {
    let c = catalog();
    let d = describe(
        &c,
        1,
        Access {
            writable: false,
            expert: true,
        },
        "en",
    )
    .unwrap();
    assert_eq!(
        (d.category, d.enabled_by_default),
        (Some(Category::Diagnostic), false)
    );
    assert_eq!(d.name, "Boiler temperature (HG01)");
    let d = describe(
        &c,
        2,
        Access {
            writable: true,
            expert: true,
        },
        "en",
    )
    .unwrap();
    assert_eq!(d.category, Some(Category::Config));
}

#[test]
fn values_that_cannot_be_encoded_are_read_only() {
    // a bit of a status word cannot be written even if the data says writable
    let d = describe(&catalog(), 11, USER_WRITE, "en").unwrap();
    assert_eq!((d.kind, d.rule), (EntityKind::BinarySensor, Rule::ReadOnly));
}

#[test]
fn writable_numbers_carry_a_device_class_unless_it_is_a_difference() {
    let c = catalog();
    let d = describe(&c, 6, USER_WRITE, "en").unwrap();
    assert!(
        matches!(&d.kind, EntityKind::Number { unit: Some(u), device_class: None, decimals: Some(1), .. } if u == "°C"),
        "{:?}",
        d.kind
    );
}
