//! Rules turn key figures into findings. Every finding carries its evidence so it can be
//! checked; rules stay silent without enough data.

use wism_analysis::kpi::Window;
use wism_analysis::rules::{
    BoilerInputs, Finding, HygieneInputs, Notice, RULES, RuleGroup, Severity, check_boiler,
    check_hygiene, rule_by_id,
};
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

fn inputs(burner: Series<bool>, days: u64) -> BoilerInputs {
    BoilerInputs {
        window: Window {
            start: 0,
            end: days * DAY,
        },
        burner,
        flow: Some(constant(45.0)),
        return_temp: Some(constant(35.0)),
        modulation: Some(constant(60.0)),
        ..BoilerInputs::default()
    }
}

/// Both rule groups, so the tests read the same.
trait Check {
    fn findings(&self) -> Vec<Finding>;
}

impl Check for BoilerInputs {
    fn findings(&self) -> Vec<Finding> {
        check_boiler(self)
    }
}

impl Check for HygieneInputs {
    fn findings(&self) -> Vec<Finding> {
        check_hygiene(self)
    }
}

fn check(i: &impl Check) -> Vec<Finding> {
    i.findings()
}

fn ids(i: &impl Check) -> Vec<&'static str> {
    check(i).iter().map(|f| f.id).collect()
}

fn find(i: &impl Check, id: &str) -> Option<Finding> {
    check(i).into_iter().find(|f| f.id == id)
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

#[test]
fn every_finding_carries_the_no_warranty_notice_and_its_rule() {
    let mut b = inputs(cycling(3, 5, 25), 3);
    b.return_temp = Some(constant(58.0));
    let mut h = dhw(3);
    h.dhw_setpoint = Some(constant(45.0));
    h.anti_legionella = on(false);
    let boiler = check(&b);
    let hygiene = check(&h);
    assert!(
        boiler.len() >= 2 && hygiene.len() >= 2,
        "{boiler:?} {hygiene:?}"
    );
    for (group, findings) in [
        (RuleGroup::Boiler, boiler),
        (RuleGroup::DhwHygiene, hygiene),
    ] {
        for f in findings {
            assert_eq!(f.notices.first(), Some(&Notice::NoWarranty), "{}", f.id);
            let rule = rule_by_id(f.id).expect("a rule of the table");
            assert_eq!((rule.group, rule.severity), (group, f.severity), "{}", f.id);
        }
    }
}

#[test]
fn rules_have_unique_stable_ids() {
    let mut ids: Vec<&str> = RULES.iter().map(|r| r.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), RULES.len());
    assert_eq!(
        rule_by_id("anti_legionella_off").map(|r| r.severity),
        Some(Severity::Info)
    );
    assert_eq!(
        rule_by_id("short_cycling").map(|r| r.group),
        Some(RuleGroup::Boiler)
    );
    assert!(rule_by_id("unknown").is_none());
    assert!(Severity::Info < Severity::Warning);
    assert_eq!(Severity::Warning.key(), "warning");
    assert_eq!(RuleGroup::DhwHygiene.key(), "dhw_hygiene");
}

#[test]
fn notices_have_stable_keys() {
    assert_eq!(Notice::NoWarranty.key(), "no_warranty");
    assert_eq!(Notice::Hygiene.key(), "hygiene");
    assert_eq!(Notice::Scalding.key(), "scalding");
    assert!(Notice::Hygiene.to_string().contains("W 551"));
}

// --- DHW hygiene (research WW-01, WW-02) ---

/// Storage temperature between `low` and `high`: one charge a day, 18:00–19:00, then
/// `high` until 21:00.
fn daily(days: u64, low: f64, high: f64) -> Series<f64> {
    let mut s = Series::default();
    for d in 0..days {
        s.push(d * DAY, low);
        s.push(d * DAY + 19 * HOUR, high);
        s.push(d * DAY + 21 * HOUR, low);
    }
    s
}

/// One DHW charge a day, 18:00–19:00.
fn daily_charge(days: u64) -> Series<bool> {
    let mut s = Series::default();
    for d in 0..days {
        s.push(d * DAY, false);
        s.push(d * DAY + 18 * HOUR, true);
        s.push(d * DAY + 19 * HOUR, false);
    }
    s
}

/// A boiler that runs well with a DHW storage at 50–62 °C.
/// A DHW storage at 50–62 °C, charged once a day.
fn dhw(days: u64) -> HygieneInputs {
    HygieneInputs {
        window: Window {
            start: 0,
            end: days * DAY,
        },
        dhw_charging: Some(daily_charge(days)),
        dhw_temp: Some(daily(days, 50.0, 62.0)),
        ..HygieneInputs::default()
    }
}

#[expect(clippy::unnecessary_wraps, reason = "an optional input")]
fn on(v: bool) -> Option<Series<bool>> {
    Some(Series::from(vec![(0, v)]))
}

#[test]
fn a_healthy_dhw_storage_has_no_findings() {
    let mut i = dhw(7);
    i.dhw_setpoint = Some(constant(60.0));
    i.anti_legionella = on(false);
    assert!(check(&i).is_empty(), "{:?}", ids(&i));
    i.dhw_setpoint = Some(constant(55.0));
    i.anti_legionella = on(true);
    i.hg23 = Some(65.0);
    assert!(check(&i).is_empty(), "{:?}", ids(&i));
}

#[test]
fn dhw_setpoint_below_50_is_a_hygiene_warning() {
    let mut i = dhw(3);
    i.dhw_setpoint = Some(constant(48.0));
    let f = find(&i, "dhw_temperature_low").expect("warning");
    assert_eq!(f.severity, Severity::Warning);
    assert_eq!(f.evidence("dhw_setpoint"), Some(48.0));
    assert_eq!(f.evidence("dhw_max"), Some(62.0));
    assert_eq!(
        f.notices,
        [Notice::NoWarranty, Notice::Hygiene, Notice::Scalding],
        "it recommends 60 °C"
    );
    assert_eq!(f.parameters, ["A07"]);
    i.dhw_setpoint = Some(constant(50.0));
    assert!(find(&i, "dhw_temperature_low").is_none(), "50 °C is enough");
}

#[test]
fn dhw_that_never_reaches_50_is_a_hygiene_warning() {
    let mut i = dhw(3);
    i.dhw_setpoint = Some(constant(55.0));
    i.dhw_temp = Some(daily(3, 42.0, 49.5));
    let f = find(&i, "dhw_temperature_low").expect("warning");
    assert_eq!(f.evidence("dhw_max"), Some(49.5));
    assert_eq!(f.evidence("dhw_setpoint"), Some(55.0));
    i.dhw_temp = Some(daily(3, 42.0, 50.0));
    assert!(find(&i, "dhw_temperature_low").is_none());
    // without a setpoint the measurement alone decides
    i.dhw_setpoint = None;
    i.dhw_temp = Some(daily(3, 42.0, 49.5));
    assert!(find(&i, "dhw_temperature_low").is_some());
}

#[test]
fn the_dhw_setpoint_is_the_one_the_storage_is_charged_to() {
    let mut i = dhw(7);
    // 45 °C from 06:00 to 22:00, 10 °C at night (time programme), 65 °C on one afternoon
    // (anti-legionella)
    let mut s = Series::default();
    let mut charges = daily_charge(7);
    for d in 0..7 {
        s.push(d * DAY, 10.0);
        s.push(d * DAY + 6 * HOUR, 45.0);
        s.push(d * DAY + 22 * HOUR, 10.0);
    }
    s.push(6 * DAY + 14 * HOUR, 65.0);
    s.push(6 * DAY + 16 * HOUR, 45.0);
    charges.push(6 * DAY + 14 * HOUR, true);
    charges.push(6 * DAY + 16 * HOUR, false);
    i.dhw_setpoint = Some(s.clone());
    i.dhw_charging = Some(charges.clone());
    let f = find(&i, "dhw_temperature_low").expect("warning");
    assert_eq!(f.evidence("dhw_setpoint"), Some(45.0));

    // DHW only 06–08 and 18–20 at 55 °C, 10 °C otherwise: 55 °C, not 10 °C
    let mut s = Series::default();
    for d in 0..7 {
        s.push(d * DAY, 10.0);
        s.push(d * DAY + 6 * HOUR, 55.0);
        s.push(d * DAY + 8 * HOUR, 10.0);
        s.push(d * DAY + 18 * HOUR, 55.0);
        s.push(d * DAY + 20 * HOUR, 10.0);
    }
    i.dhw_setpoint = Some(s);
    i.dhw_charging = Some(daily_charge(7));
    i.anti_legionella = on(false);
    let f = find(&i, "anti_legionella_off").expect("info");
    assert_eq!(f.evidence("dhw_setpoint"), Some(55.0));
    assert!(find(&i, "dhw_temperature_low").is_none());
}

#[test]
fn dhw_setpoint_needs_three_charges() {
    let mut i = dhw(3);
    i.dhw_setpoint = Some(constant(45.0));
    i.dhw_charging = Some(Series::from(vec![
        (0, false),
        (HOUR, true),
        (2 * HOUR, false),
        (DAY, true),
        (DAY + HOUR, false),
    ]));
    assert!(find(&i, "dhw_temperature_low").is_none(), "two charges");
    i.dhw_charging = None;
    assert!(find(&i, "dhw_temperature_low").is_none(), "unknown");
}

#[test]
fn dhw_hygiene_needs_three_days_of_data() {
    let mut i = dhw(3);
    i.dhw_setpoint = Some(Series::from(vec![(DAY + 1, 40.0)]));
    i.anti_legionella = on(false);
    assert!(check(&i).is_empty(), "{:?}", ids(&i));
    let mut i = dhw(2);
    i.dhw_setpoint = Some(constant(40.0));
    i.dhw_temp = Some(daily(2, 40.0, 45.0));
    i.anti_legionella = on(false);
    assert!(check(&i).is_empty(), "{:?}", ids(&i));
}

#[test]
fn dhw_hygiene_needs_a_storage_temperature() {
    // A combi boiler: no storage, the DHW setpoint is an outlet temperature.
    let mut i = dhw(7);
    i.dhw_temp = None;
    i.dhw_setpoint = Some(constant(45.0));
    i.anti_legionella = on(false);
    assert!(check(&i).is_empty(), "{:?}", ids(&i));
    i.anti_legionella = on(true);
    i.hg23 = Some(55.0);
    assert!(check(&i).is_empty(), "{:?}", ids(&i));
}

#[test]
fn dhw_hygiene_is_silent_without_dhw_values() {
    let mut i = dhw(7);
    i.dhw_charging = None;
    i.dhw_temp = None;
    i.anti_legionella = on(false);
    i.hg23 = Some(55.0);
    assert!(check(&i).is_empty(), "{:?}", ids(&i));
}

#[test]
fn dhw_setpoint_above_65_is_reported_for_scalding() {
    let mut i = dhw(3);
    i.dhw_setpoint = Some(constant(70.0));
    let f = find(&i, "dhw_temperature_high").expect("warning");
    assert_eq!(f.severity, Severity::Warning);
    assert_eq!(f.evidence("dhw_setpoint"), Some(70.0));
    assert!(f.parameters.is_empty(), "report only");
    assert_eq!(f.notices, [Notice::NoWarranty, Notice::Scalding]);
    i.dhw_setpoint = Some(constant(65.0));
    assert!(find(&i, "dhw_temperature_high").is_none());
}

#[test]
fn anti_legionella_suggested_below_60() {
    let mut i = dhw(3);
    i.dhw_setpoint = Some(constant(55.0));
    i.anti_legionella = on(false);
    let f = find(&i, "anti_legionella_off").expect("info");
    assert_eq!(f.severity, Severity::Info);
    assert_eq!(f.evidence("dhw_setpoint"), Some(55.0));
    assert_eq!(f.parameters, ["A07", "A23"]);
    assert_eq!(
        f.notices,
        [Notice::NoWarranty, Notice::Hygiene, Notice::Scalding]
    );
    i.dhw_setpoint = Some(constant(60.0));
    assert!(find(&i, "anti_legionella_off").is_none(), "60 °C is enough");
    i.dhw_setpoint = Some(constant(55.0));
    i.anti_legionella = on(true);
    assert!(find(&i, "anti_legionella_off").is_none(), "already on");
    i.anti_legionella = None;
    assert!(find(&i, "anti_legionella_off").is_none(), "unknown");
    i.anti_legionella = on(false);
    i.dhw_setpoint = None;
    assert!(find(&i, "anti_legionella_off").is_none(), "no setpoint");
}

#[test]
fn anti_legionella_uses_the_function_state_at_the_window_end() {
    let mut i = dhw(3);
    i.dhw_setpoint = Some(constant(55.0));
    i.anti_legionella = Some(Series::from(vec![(0, true), (2 * DAY, false)]));
    assert!(find(&i, "anti_legionella_off").is_some());
}

#[test]
fn anti_legionella_cannot_reach_65_below_hg23_65() {
    let mut i = dhw(3);
    i.anti_legionella = on(true);
    i.hg23 = Some(60.0);
    let f = find(&i, "anti_legionella_hg23").expect("warning");
    assert_eq!(f.severity, Severity::Warning);
    assert_eq!(f.evidence("hg23"), Some(60.0));
    assert_eq!(f.parameters, ["HG23", "A07", "A23"]);
    assert_eq!(
        f.notices,
        [Notice::NoWarranty, Notice::Hygiene, Notice::Scalding]
    );
    i.hg23 = Some(65.0);
    assert!(find(&i, "anti_legionella_hg23").is_none());
    i.hg23 = Some(60.0);
    i.anti_legionella = on(false);
    assert!(find(&i, "anti_legionella_hg23").is_none(), "function off");
    i.anti_legionella = None;
    assert!(find(&i, "anti_legionella_hg23").is_none(), "unknown");
    i.anti_legionella = on(true);
    i.hg23 = None;
    assert!(find(&i, "anti_legionella_hg23").is_none(), "unknown");
}

#[test]
fn anti_legionella_that_never_holds_60_for_an_hour_in_a_week() {
    let mut i = dhw(7);
    i.anti_legionella = on(true);
    i.dhw_temp = Some(daily(7, 45.0, 58.0));
    let f = find(&i, "anti_legionella_not_reached").expect("warning");
    assert_eq!(f.severity, Severity::Warning);
    assert_eq!(f.evidence("dhw_max_7d"), Some(58.0));
    assert_eq!(f.evidence("longest_at_60_min"), Some(0.0));
    assert_eq!(f.parameters, ["A07", "A23", "HG23"]);
    assert_eq!(
        f.notices,
        [Notice::NoWarranty, Notice::Hygiene, Notice::Scalding]
    );
    // 60 °C for 59 min is not enough, for 60 min it is
    let with_run = |minutes: u64| {
        let mut t = daily(7, 45.0, 58.0);
        t.push(5 * DAY + 14 * HOUR, 61.0);
        t.push(5 * DAY + 14 * HOUR + minutes * MIN, 45.0);
        Some(t)
    };
    i.dhw_temp = with_run(59);
    let f = find(&i, "anti_legionella_not_reached").expect("warning");
    assert_eq!(f.evidence("longest_at_60_min"), Some(59.0));
    i.dhw_temp = with_run(60);
    assert!(find(&i, "anti_legionella_not_reached").is_none());
}

#[test]
fn anti_legionella_effect_needs_a_full_week_with_the_function_on() {
    let mut i = dhw(6);
    i.anti_legionella = on(true);
    i.dhw_temp = Some(daily(6, 45.0, 58.0));
    assert!(find(&i, "anti_legionella_not_reached").is_none(), "6 days");

    let mut i = dhw(8);
    i.dhw_temp = Some(daily(8, 45.0, 58.0));
    i.anti_legionella = Some(Series::from(vec![(0, false), (2 * DAY, true)]));
    assert!(
        find(&i, "anti_legionella_not_reached").is_none(),
        "switched on 6 days ago"
    );
    i.anti_legionella = on(true);
    assert!(
        find(&i, "anti_legionella_not_reached").is_some(),
        "8 days on"
    );
    let mut t = Series::from(vec![(2 * DAY, 45.0)]);
    t.push(3 * DAY, 58.0);
    i.dhw_temp = Some(t);
    assert!(
        find(&i, "anti_legionella_not_reached").is_none(),
        "temperature known for 6 days only"
    );
}
