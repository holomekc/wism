//! The heating check of one device with the user's configuration: the check as a whole,
//! single rules and a minimum severity can be switched off.

#![allow(clippy::unwrap_used)]

use std::collections::{BTreeSet, HashMap};

use wism_analysis::check::{Config, ConfigError, Report, run};
use wism_analysis::kpi::Window;
use wism_analysis::roles::{Roles, Unsupported, resolve};
use wism_analysis::rules::{RULES, RuleGroup, Severity};
use wism_analysis::series::Series;
use wism_model::catalog::Catalog;

/// A heat pump (1), a boiler (2) and a control module with the anti-legionella function (3).
const CATALOG: &str = r#"{
  "format": 1, "source": "test", "views": [], "conditions": {}, "converters": [],
  "devices": [
    { "dtid": 1, "name": "HeatPump", "parameters": [
      { "ptid": 101 }, { "ptid": 102 }, { "ptid": 103 }, { "ptid": 104 } ] },
    { "dtid": 2, "name": "Boiler", "parameters": [ { "ptid": 201 }, { "ptid": 202 } ] },
    { "dtid": 3, "name": "ControlModule", "parameters": [ { "ptid": 301 } ] }
  ],
  "parameters": [
    { "ptid": 101, "kind": "list", "name": "Verdichter", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False",
      "options": [ { "value": 0, "text": "Aus" }, { "value": 1, "text": "Ein" } ] },
    { "ptid": 102, "kind": "list", "name": "3-Wege-Umschaltventil HZ/WW", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False",
      "options": [ { "value": 0, "text": "Heizen" }, { "value": 1, "text": "Warmwasser" } ] },
    { "ptid": 103, "kind": "numeric", "name": "Warmwassertemperatur", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 104, "kind": "numeric", "name": "Warmwassersolltemperatur", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 201, "kind": "list", "name": "Brenner", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False",
      "options": [ { "value": 0, "text": "Aus" }, { "value": 1, "text": "Ein" } ] },
    { "ptid": 202, "kind": "numeric", "name": "Warmwassertemperatur", "unit": "°C", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 301, "kind": "list", "name": "Antilegionellenfunktion", "service_code": "A07", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False",
      "options": [ { "value": 0, "text": "Aus" }, { "value": 7, "text": "Sonntag" } ] }
  ]
}"#;

const HOUR: u64 = 3600;
const DAY: u64 = 86_400;
const DAYS: u64 = 3;

fn roles(dtid: u32) -> Roles {
    let c = Catalog::from_json(CATALOG).unwrap();
    resolve(&c, c.device(dtid).unwrap())
}

/// A heat pump with its control module.
fn heat_pump() -> Roles {
    roles(1).with_dhw_controller(&roles(3))
}

fn window() -> Window {
    Window {
        start: 0,
        end: DAYS * DAY,
    }
}

/// One DHW charge a day to `setpoint`; the storage between 45 °C and `max`; A07 off.
fn heat_pump_samples(setpoint: f64, max: f64) -> HashMap<u32, Series<f64>> {
    let (mut valve, mut temp) = (Series::default(), Series::default());
    for d in 0..DAYS {
        valve.push(d * DAY, 0.0);
        valve.push(d * DAY + 18 * HOUR, 1.0);
        valve.push(d * DAY + 19 * HOUR, 0.0);
        temp.push(d * DAY, 45.0);
        temp.push(d * DAY + 19 * HOUR, max);
    }
    HashMap::from([
        (101, Series::from(vec![(0, 0.0)])),
        (102, valve),
        (103, temp),
        (104, Series::from(vec![(0, setpoint)])),
        (301, Series::from(vec![(0, 0.0)])),
    ])
}

fn ids(r: &Report) -> Vec<&'static str> {
    r.findings.iter().map(|f| f.id).collect()
}

#[test]
fn by_default_every_rule_is_on() {
    let c = Config::default();
    assert!(c.enabled);
    assert_eq!(c.min_severity, Severity::Info);
    assert_eq!(c.active_rules().count(), RULES.len());
    assert_eq!(Config::parse(None, None, None), Ok(c.clone()));
    assert_eq!(Config::parse(Some(""), Some(" "), Some("")), Ok(c));
}

#[test]
fn heat_pumps_get_the_hygiene_rules_but_not_the_boiler_rules() {
    let r = run(
        &Config::default(),
        &heat_pump(),
        window(),
        &heat_pump_samples(45.0, 48.0),
    );
    assert_eq!(ids(&r), ["dhw_temperature_low", "anti_legionella_off"]);
    assert_eq!(r.skipped, [(RuleGroup::Boiler, Unsupported::HeatPump)]);
}

#[test]
fn a_boiler_without_storage_data_skips_the_hygiene_rules() {
    let s = HashMap::from([(201, Series::from(vec![(0, 0.0)]))]);
    let r = run(&Config::default(), &roles(2), window(), &s);
    assert!(r.findings.is_empty());
    assert_eq!(
        r.skipped,
        [(RuleGroup::DhwHygiene, Unsupported::NoDhwSamples)]
    );
}

#[test]
fn switched_off_rules_give_no_findings() {
    let s = heat_pump_samples(45.0, 48.0);
    let mut c = Config::default();
    c.disabled_rules.insert("dhw_temperature_low".into());
    assert_eq!(
        ids(&run(&c, &heat_pump(), window(), &s)),
        ["anti_legionella_off"]
    );
    assert_eq!(c.active_rules().count(), RULES.len() - 1);
    assert!(c.active_rules().all(|r| r.id != "dhw_temperature_low"));
}

#[test]
fn a_minimum_severity_leaves_out_lower_findings() {
    let c = Config {
        min_severity: Severity::Warning,
        ..Config::default()
    };
    let r = run(&c, &heat_pump(), window(), &heat_pump_samples(45.0, 48.0));
    assert_eq!(ids(&r), ["dhw_temperature_low"]);
    assert!(c.active_rules().all(|r| r.severity == Severity::Warning));
    assert!(!c.active_rules().any(|r| r.id == "anti_legionella_off"));
}

#[test]
fn the_check_switched_off_gives_nothing() {
    let c = Config {
        enabled: false,
        ..Config::default()
    };
    let r = run(&c, &heat_pump(), window(), &heat_pump_samples(45.0, 48.0));
    assert_eq!(r, Report::default());
    assert_eq!(c.active_rules().count(), 0);
}

#[test]
fn a_group_without_active_rules_is_not_run() {
    let boiler: BTreeSet<String> = RULES
        .iter()
        .filter(|r| r.group == RuleGroup::Boiler)
        .map(|r| r.id.to_owned())
        .collect();
    let c = Config {
        disabled_rules: boiler,
        ..Config::default()
    };
    let r = run(&c, &heat_pump(), window(), &heat_pump_samples(45.0, 48.0));
    assert!(r.skipped.is_empty(), "{:?}", r.skipped);
    assert_eq!(r.findings.len(), 2);
}

#[test]
fn the_bridge_settings_are_parsed() {
    let c = Config::parse(
        Some(" On "),
        Some("short_cycling, anti_legionella_off,,"),
        Some("WARNING"),
    )
    .unwrap();
    assert!(c.enabled);
    assert_eq!(
        c.disabled_rules,
        BTreeSet::from(["anti_legionella_off".into(), "short_cycling".into()])
    );
    assert_eq!(c.min_severity, Severity::Warning);
    for (text, on) in [
        ("off", false),
        ("false", false),
        ("no", false),
        ("0", false),
        ("true", true),
        ("yes", true),
        ("1", true),
    ] {
        assert_eq!(Config::parse(Some(text), None, None).unwrap().enabled, on);
    }
    assert_eq!(
        Config::parse(Some("maybe"), None, None),
        Err(ConfigError::Switch("maybe".into()))
    );
    assert_eq!(
        Config::parse(None, None, Some("error")),
        Err(ConfigError::Severity("error".into()))
    );
}

#[test]
fn unknown_rule_ids_are_kept_and_reported() {
    let c = Config::parse(None, Some("short_cycling,short_cylcing"), None).unwrap();
    assert_eq!(c.unknown_rules().collect::<Vec<_>>(), ["short_cylcing"]);
    assert_eq!(c.active_rules().count(), RULES.len() - 1);
}

#[test]
fn skip_reasons_have_stable_keys() {
    let keys = [
        Unsupported::NoBurnerSignal,
        Unsupported::HeatPump,
        Unsupported::NoBurnerSamples,
        Unsupported::NoDhwTemperature,
        Unsupported::NoDhwSamples,
    ]
    .map(Unsupported::key);
    assert_eq!(
        keys,
        [
            "no_burner_signal",
            "heat_pump",
            "no_burner_samples",
            "no_dhw_temperature",
            "no_dhw_samples"
        ]
    );
}
