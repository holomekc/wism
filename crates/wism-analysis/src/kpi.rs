//! Key figures.

use crate::series::Series;

/// `[start, end)` in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Window {
    pub start: u64,
    pub end: u64,
}

/// A burner run `[start, end)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run {
    pub start: u64,
    pub end: u64,
}

impl Run {
    pub fn secs(&self) -> u64 {
        self.end - self.start
    }
}

/// The periods the burner is on within the window.
pub fn burner_runs(burner: &Series<bool>, window: Window) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    for (start, end, on) in burner.pieces(window.start, window.end) {
        if !on {
            continue;
        }
        match runs.last_mut() {
            Some(last) if last.end == start => last.end = end,
            _ => runs.push(Run { start, end }),
        }
    }
    runs
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunStats {
    pub starts: usize,
    pub burner_secs: u64,
    pub starts_per_day: f64,
    pub starts_per_burner_hour: f64,
    pub median_run_secs: Option<u64>,
    pub p10_run_secs: Option<u64>,
}

pub fn run_stats(runs: &[Run], window_secs: u64) -> RunStats {
    let mut lengths: Vec<u64> = runs.iter().map(Run::secs).collect();
    lengths.sort_unstable();
    let burner_secs: u64 = lengths.iter().sum();
    let starts = runs.len();
    RunStats {
        starts,
        burner_secs,
        starts_per_day: if window_secs == 0 {
            0.0
        } else {
            starts as f64 * 86_400.0 / window_secs as f64
        },
        starts_per_burner_hour: if burner_secs == 0 {
            0.0
        } else {
            starts as f64 * 3600.0 / burner_secs as f64
        },
        median_run_secs: median(&lengths),
        p10_run_secs: (!lengths.is_empty()).then(|| lengths[(lengths.len() - 1) / 10]),
    }
}

fn median(sorted: &[u64]) -> Option<u64> {
    let n = sorted.len();
    match n {
        0 => None,
        _ if n % 2 == 1 => Some(sorted[n / 2]),
        _ => Some(u64::midpoint(sorted[n / 2 - 1], sorted[n / 2])),
    }
}

/// Share of the (known) run time during which `condition` holds for `values`.
pub fn share_while(
    runs: &[Run],
    values: &Series<f64>,
    condition: impl Fn(f64) -> bool,
) -> Option<f64> {
    let (mut hit, mut known) = (0u64, 0u64);
    for run in runs {
        for (s, e, v) in values.pieces(run.start, run.end) {
            known += e - s;
            if condition(v) {
                hit += e - s;
            }
        }
    }
    (known > 0).then(|| hit as f64 / known as f64)
}

/// Time-weighted mean of `values` during the runs.
pub fn mean_while(runs: &[Run], values: &Series<f64>) -> Option<f64> {
    let (mut sum, mut known) = (0.0, 0u64);
    for run in runs {
        for (s, e, v) in values.pieces(run.start, run.end) {
            sum += v * (e - s) as f64;
            known += e - s;
        }
    }
    (known > 0).then(|| sum / known as f64)
}

/// Seconds of the window in which `values` is known.
pub fn known_secs(values: &Series<f64>, window: Window) -> u64 {
    values
        .pieces(window.start, window.end)
        .iter()
        .map(|(s, e, _)| e - s)
        .sum()
}

/// Highest value inside the window; `None` without data. Values that are not numbers do not
/// count.
pub fn max_over(values: &Series<f64>, window: Window) -> Option<f64> {
    values
        .pieces(window.start, window.end)
        .into_iter()
        .map(|(_, _, v)| v)
        .filter(|v| v.is_finite())
        .max_by(f64::total_cmp)
}

/// Longest uninterrupted time in the window during which `values` is at least `level`.
pub fn longest_at_or_above(values: &Series<f64>, window: Window, level: f64) -> u64 {
    // The pieces of a step series follow each other without gaps.
    let (mut longest, mut current) = (0, 0);
    for (s, e, v) in values.pieces(window.start, window.end) {
        current = if v >= level { current + (e - s) } else { 0 };
        longest = longest.max(current);
    }
    longest
}
