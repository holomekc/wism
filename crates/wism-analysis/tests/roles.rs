//! Roles: which parameter of a device template feeds which input of the heating check. Found
//! from the catalog (names, service codes, units, option texts), never from per-installation
//! tables.

#![allow(clippy::unwrap_used)]

use std::collections::HashMap;

use rust_decimal::Decimal;
use wism_analysis::kpi::Window;
use wism_analysis::roles::{
    GasType, Generator, Roles, Switch, Unsupported, boiler_inputs, hygiene_inputs, numeric, resolve,
};
use wism_analysis::rules::check_boiler;
use wism_analysis::series::Series;
use wism_model::catalog::Catalog;
use wism_model::value::Value;

/// Hand-written, shaped like the WOLF data: a modern condensing boiler (1), an older boiler
/// with other names (2), a heat pump (3), a controller without a burner signal (4), a
/// control module with the anti-legionella function (5), a DHW system view that only refers
/// to values of other devices (6) and an older heat pump with abbreviated names (7).
const CATALOG: &str = r#"{
  "format": 1, "source": "test", "views": [], "conditions": {}, "converters": [],
  "devices": [
    { "dtid": 1, "name": "Boiler", "parameters": [
      { "ptid": 101 }, { "ptid": 102 }, { "ptid": 103 }, { "ptid": 104 }, { "ptid": 105 },
      { "ptid": 106 }, { "ptid": 107 }, { "ptid": 116 }, { "ptid": 108 }, { "ptid": 109 },
      { "ptid": 110 }, { "ptid": 111 }, { "ptid": 112 }, { "ptid": 113 }, { "ptid": 114 },
      { "ptid": 115 }, { "ptid": 117 }, { "ptid": 118 }, { "ptid": 119 }, { "ptid": 120 },
      { "ptid": 121 }, { "ptid": 122 } ] },
    { "dtid": 2, "name": "OldBoiler", "parameters": [
      { "ptid": 201 }, { "ptid": 202 }, { "ptid": 203 }, { "ptid": 204 }, { "ptid": 205 },
      { "ptid": 206 }, { "ptid": 207 }, { "ptid": 208 } ] },
    { "dtid": 3, "name": "HeatPump", "parameters": [
      { "ptid": 301 }, { "ptid": 302 }, { "ptid": 303 }, { "ptid": 304 } ] },
    { "dtid": 4, "name": "Controller", "parameters": [
      { "ptid": 401 }, { "ptid": 402 }, { "ptid": 403 }, { "ptid": 404 }, { "ptid": 405 }, { "ptid": 406 },
      { "ptid": 407 } ] },
    { "dtid": 5, "name": "ControlModule", "parameters": [
      { "ptid": 501 }, { "ptid": 502 } ] },
    { "dtid": 6, "name": "DhwSystem", "parameters": [
      { "ptid": 121, "dependent": true }, { "ptid": 208, "dependent": true } ] },
    { "dtid": 7, "name": "OldHeatPump", "parameters": [
      { "ptid": 701 }, { "ptid": 702 }, { "ptid": 703 } ] }
  ],
  "parameters": [
    { "ptid": 101, "kind": "list", "name": "Brennerstatus", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False",
      "options": [ { "value": 0, "text": "Aus" }, { "value": 5, "text": "Ein" }, { "value": 9, "text": "Taktsperre" } ] },
    { "ptid": 102, "kind": "list", "name": "Brenner", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False",
      "options": [ { "value": 0, "text": "Aus" }, { "value": 1, "text": "Ein" } ] },
    { "ptid": 103, "kind": "numeric", "name": "Vorlauftemperatur", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 104, "kind": "numeric", "name": "Kesseltemperatur", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 105, "kind": "numeric", "name": "Rücklauftemperatur", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 106, "kind": "numeric", "name": "Untere Brennerleistung", "service_code": "HG02", "unit": "%", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False" },
    { "ptid": 107, "kind": "numeric", "name": "Modulationsgrad", "unit": "%", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 108, "kind": "numeric", "name": "Warmwassersolltemperatur", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 109, "kind": "list", "name": "3-Wege-Ventil", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False",
      "options": [ { "value": 0, "text": "Heizung" }, { "value": 1, "text": "Warmwasser" } ] },
    { "ptid": 110, "kind": "list", "name": "Speicherladepumpe", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False",
      "options": [ { "value": 0, "text": "Aus" }, { "value": 1, "text": "Ein" } ] },
    { "ptid": 111, "kind": "numeric", "name": "Nachlaufzeit Speicherladepumpe", "service_code": "HG19", "unit": "min", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False" },
    { "ptid": 112, "kind": "numeric", "name": "Kesselübertemperatur bei Speicherladung", "service_code": "HG25", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False" },
    { "ptid": 113, "kind": "list", "name": "Anlagenkonfiguration", "service_code": "HG40", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False",
      "options": [ { "value": 0, "text": "1" }, { "value": 1, "text": "2" }, { "value": 2, "text": "11" }, { "value": 6, "text": "12" } ] },
    { "ptid": 114, "kind": "list", "name": "Gasart", "service_code": "HG12", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False",
      "options": [ { "value": 0, "text": "Nat. gas" }, { "value": 1, "text": "LPG" } ] },
    { "ptid": 115, "kind": "list", "name": "Gasart", "service_code": "HG12", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False",
      "options": [ { "value": 1, "text": "28KW EG" }, { "value": 2, "text": "28KW FG" } ] },
    { "ptid": 116, "kind": "numeric", "name": "Warmwassersolltemperatur", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False" },
    { "ptid": 117, "kind": "list", "name": "Speicherentladepumpe", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False",
      "options": [ { "value": 0, "text": "Aus" }, { "value": 1, "text": "Ein" } ] },
    { "ptid": 118, "kind": "list", "name": "Solarladepumpe", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False",
      "options": [ { "value": 0, "text": "Aus" }, { "value": 1, "text": "Ein" } ] },
    { "ptid": 119, "kind": "list", "name": "Anforderung", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False",
      "options": [ { "value": 0, "text": "Heizung" }, { "value": 1, "text": "Warmwasser" } ] },
    { "ptid": 120, "kind": "numeric", "name": "Auslauftemperatur Warmwasser", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 121, "kind": "numeric", "name": "Warmwassertemperatur", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 122, "kind": "numeric", "name": "Warmwassermaximaltemperatur", "service_code": "HG23", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },

    { "ptid": 201, "kind": "list", "name": "Flamme", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False",
      "options": [ { "value": 0, "text": "Aus" }, { "value": 1, "text": "Ein" } ] },
    { "ptid": 202, "kind": "numeric", "name": "Vorlauftemperatur 1", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 203, "kind": "numeric", "name": "Aktuelle Brennerleistung", "unit": "%", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 204, "kind": "numeric", "name": "Speichersolltemperatur", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 205, "kind": "list", "name": "Schichtenladepumpe", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False",
      "options": [ { "value": 0, "text": "Aus" }, { "value": 1, "text": "Ein" } ] },
    { "ptid": 206, "kind": "numeric", "name": "Gasart", "service_code": "HG12", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False" },
    { "ptid": 207, "kind": "numeric", "name": "Kesselübertemperatur bei Speicherladung", "service_code": "HG25", "unit": "K", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False" },
    { "ptid": 208, "kind": "numeric", "name": "Speichertemperatur", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },

    { "ptid": 301, "kind": "list", "name": "Verdichter", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False",
      "options": [ { "value": 0, "text": "Aus" }, { "value": 1, "text": "Ein" } ] },
    { "ptid": 302, "kind": "list", "name": "3-Wege-Umschaltventil HZ/K", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False",
      "options": [ { "value": 0, "text": "Heizen" }, { "value": 1, "text": "Kühlen" } ] },
    { "ptid": 303, "kind": "list", "name": "3-Wege-Umschaltventil HZ/WW", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False",
      "options": [ { "value": 0, "text": "Heizen" }, { "value": 1, "text": "Warmwasser" } ] },
    { "ptid": 304, "kind": "numeric", "name": "Warmwassertemperatur", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },

    { "ptid": 401, "kind": "numeric", "name": "Kesseltemperatur", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 402, "kind": "numeric", "name": "Kesselübertemperatur bei Speicherladung", "service_code": "HG25", "unit": "K", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False" },
    { "ptid": 403, "kind": "list", "name": "Geräteleistung", "service_code": "HG12", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False",
      "options": [ { "value": 1, "text": "18 KW" }, { "value": 2, "text": "24 KW" } ] },
    { "ptid": 404, "kind": "list", "name": "Antilegionellenfunktion", "service_code": "A07", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False",
      "options": [ { "value": 1, "text": "Montag" }, { "value": 8, "text": "Täglich" } ] },
    { "ptid": 405, "kind": "numeric", "name": "Warmwassermaximaltemperatur", "service_code": "HG23", "unit": "%", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False" },
    { "ptid": 406, "kind": "numeric", "name": "Speichertemperatur", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 407, "kind": "numeric", "name": "Speichersolltemperatur", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },

    { "ptid": 501, "kind": "list", "name": "Antilegionellenfunktion", "service_code": "A07", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False",
      "options": [ { "value": 0, "text": "Aus" }, { "value": 1, "text": "Montag" }, { "value": 7, "text": "Sonntag" }, { "value": 8, "text": "Täglich" } ] },
    { "ptid": 502, "kind": "other", "name": "Startzeit Antilegionellenfunktion", "service_code": "A23", "unit": "Uhr", "control": "TimeInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },

    { "ptid": 701, "kind": "list", "name": "Status Wärmepumpe", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False",
      "options": [ { "value": 3, "text": "Standby" }, { "value": 5, "text": "Ein" } ] },
    { "ptid": 702, "kind": "numeric", "name": "T_WWasser", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 703, "kind": "numeric", "name": "T_WWasser soll", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" }
  ]
}"#;

fn catalog() -> Catalog {
    Catalog::from_json(CATALOG).unwrap()
}

fn roles(dtid: u32) -> Roles {
    let c = catalog();
    resolve(&c, c.device(dtid).unwrap())
}

fn switch(ptid: u32, on: &[i64]) -> Switch {
    Switch {
        ptid,
        on: on.to_vec(),
    }
}

#[test]
fn modern_boiler_maps_every_role() {
    let r = roles(1);
    assert_eq!(r.generator, Some(Generator::Boiler));
    assert_eq!(
        r.burner,
        Some(switch(102, &[1])),
        "the flame bit, not the state list"
    );
    assert_eq!(
        r.flow,
        Some(104),
        "Kesseltemperatur wins over Vorlauftemperatur"
    );
    assert_eq!(r.return_temp, Some(105));
    assert_eq!(
        r.modulation,
        Some(107),
        "HG02 is a setting, not the modulation"
    );
    assert_eq!(
        r.dhw_setpoint,
        Some(108),
        "the read-only value, not a writable one of the same name"
    );
    assert_eq!(
        r.dhw_charging,
        vec![switch(109, &[1]), switch(110, &[1])],
        "valve and charging pump; not the HG19 overrun setting, discharge or solar pumps or a demand list"
    );
    assert_eq!(r.hg25, Some(112));
    assert_eq!(r.hg40.as_ref().map(|h| h.ptid), Some(113));
    assert_eq!(
        r.dhw_temp,
        Some(121),
        "the storage temperature, not the outlet temperature of a combi boiler"
    );
    assert_eq!(r.hg23, Some(122));
    assert_eq!(r.anti_legionella, None, "lives on the control module");
    assert_eq!(r.anti_legionella_start, None);
    assert_eq!(
        r.gas_type,
        vec![
            GasType {
                ptid: 114,
                lpg: vec![1],
                other: vec![0]
            },
            GasType {
                ptid: 115,
                lpg: vec![2],
                other: vec![1]
            }
        ]
    );
}

#[test]
fn older_boiler_names_are_recognised() {
    let r = roles(2);
    assert_eq!(r.generator, Some(Generator::Boiler));
    assert_eq!(r.burner, Some(switch(201, &[1])));
    assert_eq!(r.flow, Some(202));
    assert_eq!(r.return_temp, None);
    assert_eq!(r.modulation, Some(203));
    assert_eq!(r.dhw_setpoint, Some(204));
    assert_eq!(r.dhw_charging, vec![switch(205, &[1])]);
    assert_eq!(r.hg25, Some(207), "a difference in K is fine");
    assert_eq!(r.dhw_temp, Some(208));
    assert_eq!(r.hg23, None);
    assert_eq!(r.hg40, None);
    assert!(
        r.gas_type.is_empty(),
        "a gas type without option texts tells nothing"
    );
}

#[test]
fn heat_pump_compressor_and_dhw_valve() {
    let r = roles(3);
    assert_eq!(r.generator, Some(Generator::HeatPump));
    assert_eq!(r.burner, Some(switch(301, &[1])));
    assert_eq!(
        r.dhw_charging,
        vec![switch(303, &[1])],
        "the heating/cooling valve is not DHW"
    );
}

#[test]
fn template_without_burner_signal_is_no_heat_generator() {
    let r = roles(4);
    assert_eq!(r.generator, None);
    assert_eq!(r.burner, None);
    assert_eq!(r.flow, Some(401));
    assert_eq!(r.hg25, Some(402));
    assert!(
        r.gas_type.is_empty(),
        "HG12 means device output here, not gas type"
    );
    assert_eq!(r.anti_legionella, None, "no \"Aus\" option: off is unknown");
    assert_eq!(r.hg23, None, "HG23 is a temperature");
}

#[test]
fn control_module_has_the_anti_legionella_function() {
    let r = roles(5);
    assert_eq!(r.generator, None);
    assert_eq!(
        r.anti_legionella,
        Some(switch(501, &[1, 7, 8])),
        "on for every weekday and daily"
    );
    assert_eq!(r.anti_legionella_start, Some(502));
}

#[test]
fn a_heat_generator_takes_the_anti_legionella_roles_of_its_control_module() {
    let boiler = roles(1).with_dhw_controller(&roles(5));
    assert_eq!(boiler.anti_legionella, Some(switch(501, &[1, 7, 8])));
    assert_eq!(boiler.anti_legionella_start, Some(502));
    assert_eq!(boiler.burner, roles(1).burner, "nothing else changes");
    assert_eq!(boiler.hg23, Some(122));
    // a control module without the function changes nothing
    assert_eq!(roles(1).with_dhw_controller(&roles(4)), roles(1));
}

const HOUR: u64 = 3600;
const DAY: u64 = 86_400;

fn window(days: u64) -> Window {
    Window {
        start: 0,
        end: days * DAY,
    }
}

fn samples(entries: &[(u32, &[(u64, f64)])]) -> HashMap<u32, Series<f64>> {
    entries
        .iter()
        .map(|(ptid, s)| (*ptid, Series::from(s.to_vec())))
        .collect()
}

#[test]
fn inputs_translate_raw_values() {
    let r = roles(1);
    let s = samples(&[
        (102, &[(0, 0.0), (HOUR, 1.0), (2 * HOUR, 0.0)]),
        (104, &[(0, 45.0)]),
        (105, &[(0, 35.0)]),
        (107, &[(0, 60.0)]),
        (108, &[(0, 50.0)]),
        (109, &[(0, 0.0), (10 * HOUR, 1.0), (11 * HOUR, 0.0)]),
        (110, &[(0, 0.0), (20 * HOUR, 1.0), (21 * HOUR, 0.0)]),
        (112, &[(0, 10.0)]),
        (113, &[(0, 6.0)]),
        (114, &[(0, 1.0)]),
        (121, &[(0, 52.0), (10 * HOUR, 58.5)]),
        (122, &[(0, 60.0)]),
    ]);
    let i = boiler_inputs(&r, window(1), &s).unwrap();
    assert_eq!(i.window, window(1));
    assert_eq!(
        i.burner.samples(),
        &[(0, false), (HOUR, true), (2 * HOUR, false)]
    );
    assert_eq!(i.flow.unwrap().samples(), &[(0, 45.0)]);
    assert_eq!(i.return_temp.unwrap().samples(), &[(0, 35.0)]);
    assert_eq!(i.modulation.unwrap().samples(), &[(0, 60.0)]);
    assert_eq!(i.dhw_setpoint.unwrap().samples(), &[(0, 50.0)]);
    assert_eq!(
        i.dhw_charging.unwrap().samples(),
        &[
            (0, false),
            (10 * HOUR, true),
            (11 * HOUR, false),
            (20 * HOUR, true),
            (21 * HOUR, false)
        ],
        "on while the valve or the pump is on"
    );
    assert_eq!(i.settings.hg25, Some(10.0));
    assert_eq!(i.settings.hg40, Some(12), "raw 6 is configuration 12");
    assert_eq!(i.settings.dew_point, 52.0, "LPG");

    let h = hygiene_inputs(&r, window(1), &s).unwrap();
    assert_eq!(h.window, window(1));
    assert_eq!(
        h.dhw_temp.unwrap().samples(),
        &[(0, 52.0), (10 * HOUR, 58.5)]
    );
    assert_eq!(h.dhw_setpoint.unwrap().samples(), &[(0, 50.0)]);
    assert_eq!(h.dhw_charging.unwrap().samples().len(), 5, "valve or pump");
    assert_eq!(h.hg23, Some(60.0));
    assert!(h.anti_legionella.is_none(), "on the control module");
}

#[test]
fn anti_legionella_comes_from_the_control_module_samples() {
    let r = roles(1).with_dhw_controller(&roles(5));
    let s = samples(&[
        (121, &[(0, 55.0)]),
        (501, &[(0, 0.0), (HOUR, 7.0), (2 * HOUR, 8.0)]),
    ]);
    let i = hygiene_inputs(&r, window(1), &s).unwrap();
    assert_eq!(
        i.anti_legionella.unwrap().samples(),
        &[(0, false), (HOUR, true), (2 * HOUR, true)]
    );
}

#[test]
fn missing_values_stay_unknown() {
    let r = roles(1);
    let i = boiler_inputs(&r, window(1), &samples(&[(102, &[(0, 0.0)])])).unwrap();
    assert!(i.flow.is_none());
    assert!(i.return_temp.is_none());
    assert!(i.modulation.is_none());
    assert!(i.dhw_setpoint.is_none());
    assert!(i.dhw_charging.is_none());
    assert_eq!(i.settings.hg25, None);
    assert_eq!(i.settings.hg40, None);
    assert_eq!(
        i.settings.dew_point, 55.0,
        "natural gas unless known otherwise"
    );
    let h = hygiene_inputs(&r, window(1), &samples(&[(121, &[(0, 55.0)])])).unwrap();
    assert!(h.dhw_setpoint.is_none());
    assert!(h.dhw_charging.is_none());
    assert!(h.anti_legionella.is_none());
    assert_eq!(h.hg23, None);
}

#[test]
fn settings_use_the_value_in_force_at_the_window_end() {
    let r = roles(1);
    let s = samples(&[
        (102, &[(0, 0.0)]),
        (112, &[(0, 15.0), (DAY / 2, 10.0)]),
        (113, &[(0, 0.0), (DAY / 2, 2.0)]),
        (115, &[(0, 2.0)]),
    ]);
    let i = boiler_inputs(&r, window(1), &s).unwrap();
    assert_eq!(i.settings.hg25, Some(10.0));
    assert_eq!(i.settings.hg40, Some(11));
    assert_eq!(i.settings.dew_point, 52.0, "FG is liquefied gas");
}

#[test]
fn unknown_hg40_raw_value_is_unknown() {
    let r = roles(1);
    let s = samples(&[(102, &[(0, 0.0)]), (113, &[(0, 3.0)])]);
    assert_eq!(
        boiler_inputs(&r, window(1), &s).unwrap().settings.hg40,
        None
    );
}

#[test]
fn only_boilers_feed_the_boiler_rules() {
    let none = HashMap::new();
    assert!(matches!(
        boiler_inputs(&roles(3), window(1), &none),
        Err(Unsupported::HeatPump)
    ));
    assert!(matches!(
        boiler_inputs(&roles(4), window(1), &none),
        Err(Unsupported::NoBurnerSignal)
    ));
}

#[test]
fn decoded_values_become_numbers() {
    assert_eq!(numeric(&Value::Number(Decimal::new(455, 1))), Some(45.5));
    assert_eq!(numeric(&Value::Bool(true)), Some(1.0));
    assert_eq!(numeric(&Value::Bool(false)), Some(0.0));
    assert_eq!(numeric(&Value::Text("12:00".into())), None);
}

/// Burner on 60 min, off 30 min, for `days`; flow/return spread 3 °C at 80 % modulation.
fn small_spread(days: u64, hg40_raw: f64) -> HashMap<u32, Series<f64>> {
    let mut burner = Vec::new();
    let mut t = 0;
    while t < days * DAY {
        burner.push((t, 1.0));
        burner.push((t + HOUR, 0.0));
        t += 90 * 60;
    }
    let mut s = samples(&[
        (104, &[(0, 40.0)]),
        (105, &[(0, 37.0)]),
        (107, &[(0, 80.0)]),
        (113, &[(0, hg40_raw)]),
    ]);
    s.insert(102, Series::from(burner));
    s
}

#[test]
fn hg40_is_decoded_before_the_rules_see_it() {
    let r = roles(1);
    let ids = |hg40_raw| -> Vec<&'static str> {
        check_boiler(&boiler_inputs(&r, window(3), &small_spread(3, hg40_raw)).unwrap())
            .iter()
            .map(|f| f.id)
            .collect()
    };
    assert!(ids(0.0).contains(&"spread_too_small"), "raw 0 is HG40 = 1");
    assert!(
        !ids(2.0).contains(&"spread_too_small"),
        "raw 2 is HG40 = 11"
    );
}

#[test]
fn gas_type_variants_that_disagree_leave_the_default() {
    // Both variants read the same telegram; raw 1 is LPG in one table and natural gas in the
    // other, so the gas type is unknown.
    let s = samples(&[(102, &[(0, 0.0)]), (114, &[(0, 1.0)]), (115, &[(0, 1.0)])]);
    let i = boiler_inputs(&roles(1), window(1), &s).unwrap();
    assert_eq!(i.settings.dew_point, 55.0);
    // A raw value only one variant knows decides.
    let s = samples(&[(102, &[(0, 0.0)]), (114, &[(0, 2.0)]), (115, &[(0, 2.0)])]);
    let i = boiler_inputs(&roles(1), window(1), &s).unwrap();
    assert_eq!(i.settings.dew_point, 52.0);
}

#[test]
fn a_burner_without_samples_is_no_data_not_an_idle_burner() {
    let s = samples(&[(104, &[(0, 45.0)])]);
    assert!(matches!(
        boiler_inputs(&roles(1), window(1), &s),
        Err(Unsupported::NoBurnerSamples)
    ));
}

#[test]
fn dhw_charging_starts_once_every_signal_is_known() {
    // The pump was already on when its first sample arrived.
    let s = samples(&[
        (102, &[(0, 0.0)]),
        (109, &[(0, 0.0), (2 * HOUR, 0.0)]),
        (110, &[(HOUR, 1.0), (2 * HOUR, 0.0)]),
    ]);
    let i = boiler_inputs(&roles(1), window(1), &s).unwrap();
    assert_eq!(
        i.dhw_charging.unwrap().samples(),
        &[(HOUR, true), (2 * HOUR, false)]
    );
}

#[test]
fn every_device_with_a_dhw_storage_feeds_the_hygiene_rules() {
    let t = samples(&[
        (121, &[(0, 50.0)]),
        (208, &[(0, 50.0)]),
        (304, &[(0, 50.0)]),
        (406, &[(0, 50.0)]),
        (702, &[(0, 50.0)]),
    ]);
    for (dtid, ptid) in [(1, 121), (2, 208), (3, 304), (4, 406), (7, 702)] {
        let i = hygiene_inputs(&roles(dtid), window(1), &t).unwrap();
        assert_eq!(
            i.dhw_temp.unwrap().samples(),
            &[(0, 50.0)],
            "{dtid}: {ptid}"
        );
    }
    // the heat pump charges with its DHW valve, the controller has no charging signal
    let s = samples(&[(304, &[(0, 50.0)]), (303, &[(0, 0.0), (HOUR, 1.0)])]);
    let i = hygiene_inputs(&roles(3), window(1), &s).unwrap();
    assert_eq!(
        i.dhw_charging.unwrap().samples(),
        &[(0, false), (HOUR, true)]
    );
    let i = hygiene_inputs(&roles(4), window(1), &t).unwrap();
    assert!(i.dhw_charging.is_none());
}

#[test]
fn hygiene_needs_a_storage_temperature_with_samples() {
    assert!(matches!(
        hygiene_inputs(&roles(5), window(1), &HashMap::new()),
        Err(Unsupported::NoDhwTemperature)
    ));
    // no data is not a storage that is fine
    let s = samples(&[(102, &[(0, 0.0)]), (108, &[(0, 45.0)])]);
    assert!(matches!(
        hygiene_inputs(&roles(1), window(1), &s),
        Err(Unsupported::NoDhwSamples)
    ));
    let s = samples(&[(121, &[])]);
    assert!(matches!(
        hygiene_inputs(&roles(1), window(1), &s),
        Err(Unsupported::NoDhwSamples)
    ));
}

#[test]
fn older_heat_pump_names_and_controller_storage() {
    let r = roles(7);
    assert_eq!(r.generator, None, "only a state list, no on/off signal");
    assert_eq!((r.dhw_temp, r.dhw_setpoint), (Some(702), Some(703)));
    let r = roles(4);
    assert_eq!((r.dhw_temp, r.dhw_setpoint), (Some(406), Some(407)));
}

#[test]
fn values_of_other_devices_are_not_roles() {
    // A DHW system view refers to the storage temperatures of the heat generators; checking
    // it would report every storage twice.
    let r = roles(6);
    assert_eq!(r, Roles::default());
}
