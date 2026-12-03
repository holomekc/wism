//! Rules: key figures → findings. Thresholds follow docs/heating-check.md; the sections named
//! in the comments (TAKT-01, WW-01, …) are in docs/research/heating-tuning.md.
//!
//! Findings are information. They never change a setting, and every one carries
//! [`Notice::NoWarranty`]: a qualified heating installer and local regulations take
//! precedence.

use std::fmt;

use crate::kpi::{
    Run, Window, burner_runs, known_secs, longest_at_or_above, max_over, run_stats, share_while,
};
use crate::series::{Series, joint};

const MIN: f64 = 60.0;

/// Installation settings the rules need (from the WOLF parameters).
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// Flue-gas dew point: 55 °C natural gas, 52 °C propane.
    pub dew_point: f64,
    /// HG23: maximum DHW temperature.
    pub hg23: Option<f64>,
    /// HG25: boiler overtemperature over the DHW setpoint while charging.
    pub hg25: Option<f64>,
    /// HG40: system configuration.
    pub hg40: Option<i64>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            dew_point: 55.0,
            hg23: None,
            hg25: None,
            hg40: None,
        }
    }
}

/// Series of one heat generator over the analysis window.
#[derive(Debug, Clone, Default)]
pub struct Inputs {
    pub window: Window,
    pub burner: Series<bool>,
    /// True while the boiler charges the DHW storage.
    pub dhw_charging: Option<Series<bool>>,
    pub flow: Option<Series<f64>>,
    pub return_temp: Option<Series<f64>>,
    /// Modulation in percent.
    pub modulation: Option<Series<f64>>,
    /// Effective DHW setpoint (raised by the anti-legionella function while it runs).
    pub dhw_setpoint: Option<Series<f64>>,
    /// Measured DHW storage temperature.
    pub dhw_temp: Option<Series<f64>>,
    /// True while the anti-legionella function (A07) is enabled (any weekday or daily).
    pub anti_legionella: Option<Series<bool>>,
    pub settings: Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Info,
    Warning,
}

/// A note a client shows with a finding. Typed, so clients translate it by [`Notice::key`];
/// [`fmt::Display`] gives the English text. See docs/heating-check.md, "Notices".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Notice {
    /// On every finding: information without warranty; a qualified heating installer decides;
    /// settings are changed at the user's own risk.
    NoWarranty,
    /// Drinking-water hygiene: the rules for the building (e.g. DVGW W 551, the German
    /// Trinkwasserverordnung for rented or large systems) and the installer take precedence.
    Hygiene,
    /// Water at 60 °C and above scalds; people in the household need to know when it is hot.
    Scalding,
}

impl Notice {
    /// Stable key for translations and machine-readable output.
    pub const fn key(self) -> &'static str {
        match self {
            Self::NoWarranty => "no_warranty",
            Self::Hygiene => "hygiene",
            Self::Scalding => "scalding",
        }
    }
}

impl fmt::Display for Notice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoWarranty => {
                "Information only, without warranty. It does not replace a qualified heating \
                 installer; you change settings at your own risk."
            }
            Self::Hygiene => {
                "Drinking-water hygiene rules for your building (e.g. DVGW W 551, the \
                 Trinkwasserverordnung for rented or large systems) and your installer take \
                 precedence."
            }
            Self::Scalding => {
                "Water at 60 °C and above scalds within seconds. Tell everyone in the \
                 household when the water is this hot."
            }
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub id: &'static str,
    pub severity: Severity,
    /// The numbers the finding is based on.
    pub evidence: Vec<(&'static str, f64)>,
    /// WOLF parameters (service codes) the finding is about. User-level settings such as the
    /// DHW setpoint have no service code; a finding that only reports (Tier X) names none.
    pub parameters: Vec<&'static str>,
    /// Notes to show with the finding; always starts with [`Notice::NoWarranty`].
    pub notices: Vec<Notice>,
}

impl Finding {
    fn new(
        id: &'static str,
        severity: Severity,
        evidence: Vec<(&'static str, f64)>,
        parameters: Vec<&'static str>,
    ) -> Self {
        Self {
            id,
            severity,
            evidence,
            parameters,
            notices: vec![Notice::NoWarranty],
        }
    }

    fn with(mut self, notice: Notice) -> Self {
        self.notices.push(notice);
        self
    }

    pub fn evidence(&self, name: &str) -> Option<f64> {
        self.evidence
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| *v)
    }
}

/// Minimum data before a rule speaks.
const MIN_HEATING_STARTS: usize = 10;
const MIN_HEATING_SECS: u64 = 5 * 3600;
const MIN_SPREAD_SECS: u64 = 2 * 3600;
const MIN_CHARGES: usize = 3;

pub fn check(i: &Inputs) -> Vec<Finding> {
    let runs = burner_runs(&i.burner, i.window);
    let heating: Vec<Run> = runs
        .iter()
        .copied()
        .filter(|r| {
            !i.dhw_charging
                .as_ref()
                .is_some_and(|d| d.pieces(r.start, r.end).iter().any(|p| p.2))
        })
        .collect();
    let charges: Vec<Run> = i
        .dhw_charging
        .as_ref()
        .map(|d| burner_runs(d, i.window))
        .unwrap_or_default();

    let mut out = Vec::new();
    out.extend(short_cycling(&heating, i.window));
    out.extend(poor_condensing(&heating, i));
    out.extend(spread_too_small(&heating, i));
    out.extend(dhw_rules(&charges, i));
    out.extend(dhw_hygiene(&charges, i));
    out
}

fn short_cycling(heating: &[Run], window: Window) -> Option<Finding> {
    let s = run_stats(heating, window.end - window.start);
    let median = s.median_run_secs? as f64 / MIN;
    if s.starts < MIN_HEATING_STARTS || !(median < 10.0 || s.starts_per_burner_hour > 3.0) {
        return None;
    }
    Some(Finding::new(
        "short_cycling",
        Severity::Warning,
        vec![
            ("median_run_min", round1(median)),
            (
                "p10_run_min",
                round1(s.p10_run_secs.unwrap_or(0) as f64 / MIN),
            ),
            ("starts_per_day", round1(s.starts_per_day)),
            ("starts_per_burner_hour", round1(s.starts_per_burner_hour)),
        ],
        vec!["HG09", "HG04", "HG60", "HG01", "HG33"],
    ))
}

fn poor_condensing(heating: &[Run], i: &Inputs) -> Option<Finding> {
    let burner_secs: u64 = heating.iter().map(Run::secs).sum();
    if burner_secs < MIN_HEATING_SECS {
        return None;
    }
    let share = share_while(heating, i.return_temp.as_ref()?, |t| {
        t < i.settings.dew_point
    })?;
    (share < 0.70).then(|| {
        Finding::new(
            "poor_condensing",
            Severity::Warning,
            vec![
                ("condensing_share_pct", round1(share * 100.0)),
                ("dew_point", i.settings.dew_point),
            ],
            vec!["MI02", "HG16", "HG17", "HG37", "HG38"],
        )
    })
}

fn spread_too_small(heating: &[Run], i: &Inputs) -> Option<Finding> {
    // With these system configurations the boiler spread reflects the primary loop.
    if matches!(i.settings.hg40, Some(2 | 11 | 12)) {
        return None;
    }
    let (flow, ret, modulation) = (
        i.flow.as_ref()?,
        i.return_temp.as_ref()?,
        i.modulation.as_ref()?,
    );
    let (mut sum, mut secs) = (0.0, 0u64);
    for r in heating {
        for (s, e, v) in joint(&[flow, ret, modulation], r.start, r.end) {
            if v[2] > 50.0 {
                sum += (v[0] - v[1]) * (e - s) as f64;
                secs += e - s;
            }
        }
    }
    if secs < MIN_SPREAD_SECS {
        return None;
    }
    let spread = sum / secs as f64;
    (spread < 5.0).then(|| {
        Finding::new(
            "spread_too_small",
            Severity::Warning,
            vec![("spread", round1(spread))],
            vec!["HG17", "HG37", "HG38"],
        )
    })
}

fn dhw_rules(charges: &[Run], i: &Inputs) -> Vec<Finding> {
    let mut out = Vec::new();
    if charges.len() < MIN_CHARGES {
        return out;
    }
    let days = (i.window.end - i.window.start) as f64 / 86_400.0;
    let mut durations: Vec<u64> = charges.iter().map(Run::secs).collect();
    durations.sort_unstable();
    let median_min = durations[durations.len() / 2] as f64 / MIN;
    let per_day = charges.len() as f64 / days;

    if per_day > 4.0 && median_min < 20.0 {
        out.push(Finding::new(
            "frequent_dhw_charges",
            Severity::Warning,
            vec![
                ("charges_per_day", round1(per_day)),
                ("median_charge_min", round1(median_min)),
            ],
            vec!["HG15"],
        ));
    }

    let Some(hg25) = i.settings.hg25 else {
        return out;
    };
    if let (Some(flow), Some(setpoint)) = (&i.flow, &i.dhw_setpoint) {
        // Boiler temperature above the DHW setpoint in the second half of each charge.
        let mut per_charge: Vec<f64> = charges
            .iter()
            .filter_map(|c| {
                let mid = c.start + c.secs() / 2;
                let pieces = joint(&[flow, setpoint], mid, c.end);
                let secs: u64 = pieces.iter().map(|(s, e, _)| e - s).sum();
                (secs > 0).then(|| {
                    pieces
                        .iter()
                        .map(|(s, e, v)| (v[0] - v[1]) * (e - s) as f64)
                        .sum::<f64>()
                        / secs as f64
                })
            })
            .collect();
        if per_charge.len() >= MIN_CHARGES {
            per_charge.sort_by(f64::total_cmp);
            let over = per_charge[per_charge.len() / 2];
            if over > hg25 + 3.0 {
                out.push(Finding::new(
                    "dhw_overheating",
                    Severity::Warning,
                    vec![("overtemperature", round1(over)), ("hg25", hg25)],
                    vec!["HG25", "HG22"],
                ));
            }
        }
    }
    if hg25 >= 15.0 && median_min < 30.0 {
        out.push(Finding::new(
            "hg25_optimisation",
            Severity::Info,
            vec![("hg25", hg25), ("median_charge_min", round1(median_min))],
            vec!["HG25"],
        ));
    }
    out
}

// Drinking-water hygiene (research WW-01, WW-02, OT-07). Information only: every finding
// also carries Notice::Hygiene or Notice::Scalding, because the rules for the building and the
// installer take precedence over wism.

/// WW-01: W 551 for small systems, "temperatures below 50 °C should be avoided"; the WOLF
/// manual (CGB-2 p. 15) calls 50 °C the lower acceptable value.
const DHW_MIN: f64 = 50.0;
/// WW-01/WW-02: UBA, at least 60 °C at the heater outlet; below it suggest A07.
const DHW_LEGIONELLA: f64 = 60.0;
/// WW-02: the anti-legionella function heats to 65 °C, which needs HG23 ≥ 65 °C (CGB-2
/// manual, HG23). WW-01: BM-2 §12.2.5, do not set the DHW above 65 °C (scalding).
const DHW_ALF: f64 = 65.0;
/// Data needed before a DHW temperature or setpoint is judged (research §0.5).
const DHW_MIN_SECS: u64 = 3 * 86_400;
/// The anti-legionella function runs at least weekly and is done once the storage has been
/// at 60 °C for an hour (BM-2 §12.2.5).
const ALF_WEEK: u64 = 7 * 86_400;
const ALF_HOLD_SECS: u64 = 3600;

/// WW-01 and WW-02 for a DHW storage: DHW below 50 °C or above 65 °C, A07 off below 60 °C,
/// A07 with HG23 below 65 °C, A07 without effect.
///
/// A storage is assumed when its temperature (`dhw_temp`) is known for 3 days: on a combi
/// boiler the WOLF data has no storage temperature and the DHW setpoint is an outlet
/// temperature, which W 551 and A07 are not about.
fn dhw_hygiene(charges: &[Run], i: &Inputs) -> Vec<Finding> {
    let w = i.window;
    let Some(dhw_max) = i
        .dhw_temp
        .as_ref()
        .filter(|s| known_secs(s, w) >= DHW_MIN_SECS)
        .and_then(|s| max_over(s, w))
    else {
        return Vec::new();
    };
    let setpoint = i
        .dhw_setpoint
        .as_ref()
        .filter(|s| known_secs(s, w) >= DHW_MIN_SECS)
        .and_then(|s| charged_to(charges, s));
    let alf = i
        .anti_legionella
        .as_ref()
        .and_then(|s| w.end.checked_sub(1).and_then(|t| s.value_at(t)));

    let mut out = Vec::new();
    if dhw_max < DHW_MIN || setpoint.is_some_and(|sp| sp < DHW_MIN) {
        let mut evidence = vec![("dhw_max", round1(dhw_max))];
        evidence.extend(setpoint.map(|sp| ("dhw_setpoint", round1(sp))));
        out.push(
            Finding::new(
                "dhw_temperature_low",
                Severity::Warning,
                evidence,
                vec!["A07"],
            )
            .with(Notice::Hygiene)
            .with(Notice::Scalding),
        );
    }
    // Tier X: reported, never a value to set.
    if let Some(sp) = setpoint.filter(|sp| *sp > DHW_ALF) {
        out.push(
            Finding::new(
                "dhw_temperature_high",
                Severity::Warning,
                vec![("dhw_setpoint", round1(sp))],
                vec![],
            )
            .with(Notice::Scalding),
        );
    }
    if let (Some(false), Some(sp)) = (alf, setpoint.filter(|sp| *sp < DHW_LEGIONELLA)) {
        out.push(
            Finding::new(
                "anti_legionella_off",
                Severity::Info,
                vec![("dhw_setpoint", round1(sp))],
                vec!["A07", "A23"],
            )
            .with(Notice::Hygiene)
            .with(Notice::Scalding),
        );
    }
    if let (Some(true), Some(hg23)) = (alf, i.settings.hg23.filter(|t| *t < DHW_ALF)) {
        out.push(
            Finding::new(
                "anti_legionella_hg23",
                Severity::Warning,
                vec![("hg23", hg23)],
                vec!["HG23", "A07", "A23"],
            )
            .with(Notice::Hygiene)
            .with(Notice::Scalding),
        );
    }
    out.extend(anti_legionella_not_reached(i));
    out
}

/// The DHW setpoint the storage is charged to: the median over the charges of the highest
/// setpoint during each charge. The setback of a time programme (no charges) and the 65 °C
/// of a weekly anti-legionella run (one charge of many) do not move it. `None` with fewer
/// than three charges with a known setpoint.
fn charged_to(charges: &[Run], setpoint: &Series<f64>) -> Option<f64> {
    let mut per_charge: Vec<f64> = charges
        .iter()
        .filter_map(|c| {
            max_over(
                setpoint,
                Window {
                    start: c.start,
                    end: c.end,
                },
            )
        })
        .collect();
    if per_charge.len() < MIN_CHARGES {
        return None;
    }
    per_charge.sort_by(f64::total_cmp);
    Some(per_charge[per_charge.len() / 2])
}

/// WW-02: the function holds 65 °C until the storage has been at 60 °C for an hour (BM-2
/// §12.2.5). Judged only on a full week in which the function was on throughout and the
/// storage temperature was known throughout.
fn anti_legionella_not_reached(i: &Inputs) -> Option<Finding> {
    let week = Window {
        start: i.window.end.checked_sub(ALF_WEEK)?,
        end: i.window.end,
    };
    if week.start < i.window.start {
        return None;
    }
    let alf = i.anti_legionella.as_ref()?.pieces(week.start, week.end);
    let alf_secs: u64 = alf.iter().map(|(s, e, _)| e - s).sum();
    if alf_secs < ALF_WEEK || !alf.iter().all(|p| p.2) {
        return None;
    }
    let dhw = i.dhw_temp.as_ref()?;
    if known_secs(dhw, week) < ALF_WEEK {
        return None;
    }
    let max = max_over(dhw, week)?;
    let held = longest_at_or_above(dhw, week, DHW_LEGIONELLA);
    (held < ALF_HOLD_SECS).then(|| {
        Finding::new(
            "anti_legionella_not_reached",
            Severity::Warning,
            vec![
                ("dhw_max_7d", round1(max)),
                ("longest_at_60_min", round1(held as f64 / MIN)),
            ],
            vec!["A07", "A23", "HG23"],
        )
        .with(Notice::Hygiene)
        .with(Notice::Scalding)
    })
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}
