//! Rules: key figures → findings. Thresholds follow docs/heating-check.md.

use crate::kpi::{Run, Window, burner_runs, run_stats, share_while};
use crate::series::{Series, joint};

const MIN: f64 = 60.0;

/// Installation settings the rules need (from the WOLF parameters).
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// Flue-gas dew point: 55 °C natural gas, 52 °C propane.
    pub dew_point: f64,
    /// HG25: boiler overtemperature over the DHW setpoint while charging.
    pub hg25: Option<f64>,
    /// HG40: system configuration.
    pub hg40: Option<i64>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            dew_point: 55.0,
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
    pub dhw_setpoint: Option<Series<f64>>,
    pub settings: Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Info,
    Warning,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub id: &'static str,
    pub severity: Severity,
    /// The numbers the finding is based on.
    pub evidence: Vec<(&'static str, f64)>,
    /// WOLF parameters (service codes) the recommendation is about.
    pub parameters: Vec<&'static str>,
}

impl Finding {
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
    out
}

fn short_cycling(heating: &[Run], window: Window) -> Option<Finding> {
    let s = run_stats(heating, window.end - window.start);
    let median = s.median_run_secs? as f64 / MIN;
    if s.starts < MIN_HEATING_STARTS || !(median < 10.0 || s.starts_per_burner_hour > 3.0) {
        return None;
    }
    Some(Finding {
        id: "short_cycling",
        severity: Severity::Warning,
        evidence: vec![
            ("median_run_min", round1(median)),
            (
                "p10_run_min",
                round1(s.p10_run_secs.unwrap_or(0) as f64 / MIN),
            ),
            ("starts_per_day", round1(s.starts_per_day)),
            ("starts_per_burner_hour", round1(s.starts_per_burner_hour)),
        ],
        parameters: vec!["HG09", "HG04", "HG60", "HG01", "HG33"],
    })
}

fn poor_condensing(heating: &[Run], i: &Inputs) -> Option<Finding> {
    let burner_secs: u64 = heating.iter().map(Run::secs).sum();
    if burner_secs < MIN_HEATING_SECS {
        return None;
    }
    let share = share_while(heating, i.return_temp.as_ref()?, |t| {
        t < i.settings.dew_point
    })?;
    (share < 0.70).then(|| Finding {
        id: "poor_condensing",
        severity: Severity::Warning,
        evidence: vec![
            ("condensing_share_pct", round1(share * 100.0)),
            ("dew_point", i.settings.dew_point),
        ],
        parameters: vec!["MI02", "HG16", "HG17", "HG37", "HG38"],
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
    (spread < 5.0).then(|| Finding {
        id: "spread_too_small",
        severity: Severity::Warning,
        evidence: vec![("spread", round1(spread))],
        parameters: vec!["HG17", "HG37", "HG38"],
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
        out.push(Finding {
            id: "frequent_dhw_charges",
            severity: Severity::Warning,
            evidence: vec![
                ("charges_per_day", round1(per_day)),
                ("median_charge_min", round1(median_min)),
            ],
            parameters: vec!["HG15"],
        });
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
                out.push(Finding {
                    id: "dhw_overheating",
                    severity: Severity::Warning,
                    evidence: vec![("overtemperature", round1(over)), ("hg25", hg25)],
                    parameters: vec!["HG25", "HG22"],
                });
            }
        }
    }
    if hg25 >= 15.0 && median_min < 30.0 {
        out.push(Finding {
            id: "hg25_optimisation",
            severity: Severity::Info,
            evidence: vec![("hg25", hg25), ("median_charge_min", round1(median_min))],
            parameters: vec!["HG25"],
        });
    }
    out
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}
