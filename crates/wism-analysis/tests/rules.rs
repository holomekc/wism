//! Rules turn key figures into findings. Every finding carries its evidence so it can be
//! checked; rules stay silent without enough data.

use wism_analysis::kpi::Window;
use wism_analysis::rules::{Inputs, Settings, Severity, check};
use wism_analysis::series::Series;

const MIN: u64 = 60;
const HOUR: u64 = 3600;
const DAY: u64 = 86_400;

/// Burner pattern repeated over `days`: `on` minutes on, `off` minutes off.
fn cycling(days: u64, on: u64, off: u64) -> Series<bool> {
    let mut s = Series::default();
    let mut t = 0;
    while t < days * DAY {
        s.push(t, true);
        s.push(t + on * MIN, false);
        t += (on + off) * MIN;
    }
    s
}

fn constant(v: f64) -> Series<f64> {
    Series::from(vec![(0, v)])
}

fn inputs(burner: Series<bool>, days: u64) -> Inputs {
    Inputs {
        window: Window {
            start: 0,
            end: days * DAY,
        },
        burner,
        dhw_charging: None,
        flow: Some(constant(45.0)),
        return_temp: Some(constant(35.0)),
        modulation: Some(constant(60.0)),
        dhw_setpoint: None,
        settings: Settings::default(),
    }
}

fn ids(i: &Inputs) -> Vec<&'static str> {
    check(i).iter().map(|f| f.id).collect()
}

#[test]
fn a_well_running_boiler_has_no_findings() {
    assert!(check(&inputs(cycling(3, 60, 120), 3)).is_empty());
}

#[test]
fn short_cycling() {
    let i = inputs(cycling(3, 5, 25), 3);
    let findings = check(&i);
    let f = findings
        .iter()
        .find(|f| f.id == "short_cycling")
        .expect("short cycling");
    assert_eq!(f.severity, Severity::Warning);
    assert_eq!(f.evidence("median_run_min"), Some(5.0));
    assert_eq!(f.evidence("starts_per_burner_hour"), Some(12.0));
    assert!(f.parameters.contains(&"HG09"));
}

#[test]
fn too_few_starts_are_not_judged() {
    // two short runs only
    let b = Series::from(vec![
        (0, true),
        (5 * MIN, false),
        (HOUR, true),
        (HOUR + 5 * MIN, false),
    ]);
    assert!(!ids(&inputs(b, 1)).contains(&"short_cycling"));
}

#[test]
fn dhw_charges_are_not_counted_as_heating_cycles() {
    let mut i = inputs(cycling(3, 5, 25), 3);
    // every run is a DHW charge
    i.dhw_charging = Some(i.burner.clone());
    assert!(!ids(&i).contains(&"short_cycling"));
}

#[test]
fn poor_condensing() {
    let mut i = inputs(cycling(3, 60, 120), 3);
    i.return_temp = Some(constant(58.0));
    let findings = check(&i);
    let f = findings
        .iter()
        .find(|f| f.id == "poor_condensing")
        .expect("poor condensing");
    assert_eq!(f.evidence("condensing_share_pct"), Some(0.0));
    // the dew point depends on the gas: 53 °C condenses with natural gas, not with propane
    i.return_temp = Some(constant(53.0));
    assert!(!ids(&i).contains(&"poor_condensing"));
    i.settings.dew_point = 52.0;
    assert!(ids(&i).contains(&"poor_condensing"));
}

#[test]
fn spread_too_small_unless_the_hydraulics_explain_it() {
    let mut i = inputs(cycling(3, 60, 120), 3);
    i.return_temp = Some(constant(42.0));
    assert!(ids(&i).contains(&"spread_too_small"));
    for hg40 in [2, 11, 12] {
        i.settings.hg40 = Some(hg40);
        assert!(!ids(&i).contains(&"spread_too_small"), "HG40 = {hg40}");
    }
    // low modulation does not count
    i.settings.hg40 = None;
    i.modulation = Some(constant(30.0));
    assert!(!ids(&i).contains(&"spread_too_small"));
}

#[test]
fn dhw_overheating_is_relative_to_hg25() {
    // 4 charges of 20 min a day; boiler 30 °C above the DHW setpoint while charging
    let mut i = inputs(cycling(3, 20, 340), 3);
    i.dhw_charging = Some(i.burner.clone());
    i.dhw_setpoint = Some(constant(50.0));
    i.flow = Some(constant(80.0));
    i.settings.hg25 = Some(15.0);
    let findings = check(&i);
    let f = findings
        .iter()
        .find(|f| f.id == "dhw_overheating")
        .expect("overheating");
    assert_eq!(f.evidence("overtemperature"), Some(30.0));
    assert_eq!(f.evidence("hg25"), Some(15.0));
    // within HG25 + 3 °C is what the boiler is told to do
    i.flow = Some(constant(67.0));
    assert!(!ids(&i).contains(&"dhw_overheating"));
}

#[test]
fn hg25_optimisation_hint_for_short_charges() {
    let mut i = inputs(cycling(3, 20, 340), 3);
    i.dhw_charging = Some(i.burner.clone());
    i.dhw_setpoint = Some(constant(50.0));
    i.flow = Some(constant(64.0));
    i.settings.hg25 = Some(15.0);
    let findings = check(&i);
    let f = findings
        .iter()
        .find(|f| f.id == "hg25_optimisation")
        .expect("hint");
    assert_eq!(f.severity, Severity::Info);
    i.settings.hg25 = Some(10.0);
    assert!(!ids(&i).contains(&"hg25_optimisation"));
}

#[test]
fn frequent_dhw_charges() {
    // 8 charges of 10 min a day
    let mut i = inputs(cycling(3, 10, 170), 3);
    i.dhw_charging = Some(i.burner.clone());
    let findings = check(&i);
    let f = findings
        .iter()
        .find(|f| f.id == "frequent_dhw_charges")
        .expect("frequent charges");
    assert_eq!(f.evidence("charges_per_day"), Some(8.0));
    assert!(f.parameters.contains(&"HG15"));
}
