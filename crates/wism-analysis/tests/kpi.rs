//! Key figures over time series. A series is a list of `(time in seconds, value)` samples; a
//! value holds until the next sample (step function), as values arrive as changes.

use wism_analysis::kpi::{
    Run, Window, burner_runs, known_secs, longest_at_or_above, max_over, mean_while, run_stats,
    share_while,
};
use wism_analysis::series::Series;

const MIN: u64 = 60;
const HOUR: u64 = 3600;

fn burner(samples: &[(u64, bool)]) -> Series<bool> {
    Series::from(samples.to_vec())
}

#[test]
fn runs_are_the_on_periods_inside_the_window() {
    let b = burner(&[
        (0, false),
        (10 * MIN, true),
        (25 * MIN, false),
        (40 * MIN, true),
        (50 * MIN, false),
    ]);
    let runs = burner_runs(
        &b,
        Window {
            start: 0,
            end: HOUR,
        },
    );
    assert_eq!(
        runs,
        vec![
            Run {
                start: 10 * MIN,
                end: 25 * MIN
            },
            Run {
                start: 40 * MIN,
                end: 50 * MIN
            }
        ]
    );
}

#[test]
fn runs_are_clipped_to_the_window_and_open_runs_end_at_its_end() {
    let b = burner(&[(0, true), (20 * MIN, false), (50 * MIN, true)]);
    let runs = burner_runs(
        &b,
        Window {
            start: 10 * MIN,
            end: HOUR,
        },
    );
    assert_eq!(
        runs,
        vec![
            Run {
                start: 10 * MIN,
                end: 20 * MIN
            },
            Run {
                start: 50 * MIN,
                end: HOUR
            }
        ]
    );
}

#[test]
fn repeated_samples_do_not_split_runs() {
    let b = burner(&[
        (0, true),
        (5 * MIN, true),
        (10 * MIN, false),
        (12 * MIN, false),
    ]);
    assert_eq!(
        burner_runs(
            &b,
            Window {
                start: 0,
                end: HOUR
            }
        ),
        vec![Run {
            start: 0,
            end: 10 * MIN
        }]
    );
}

#[test]
fn nothing_is_known_before_the_first_sample() {
    let b = burner(&[(30 * MIN, true), (40 * MIN, false)]);
    assert_eq!(
        burner_runs(
            &b,
            Window {
                start: 0,
                end: HOUR
            }
        ),
        vec![Run {
            start: 30 * MIN,
            end: 40 * MIN
        }]
    );
    assert!(
        burner_runs(
            &Series::default(),
            Window {
                start: 0,
                end: HOUR
            }
        )
        .is_empty()
    );
}

#[test]
fn run_statistics() {
    // 6 runs of 4, 6, 8, 10, 12, 20 minutes within 24 h
    let mut samples = vec![];
    let mut t = 0;
    for len in [4, 6, 8, 10, 12, 20] {
        samples.push((t, true));
        samples.push((t + len * MIN, false));
        t += 2 * HOUR;
    }
    let s = run_stats(
        &burner_runs(
            &burner(&samples),
            Window {
                start: 0,
                end: 24 * HOUR,
            },
        ),
        24 * HOUR,
    );
    assert_eq!(s.starts, 6);
    assert_eq!(s.burner_secs, 60 * MIN);
    assert_eq!(s.starts_per_day, 6.0);
    assert_eq!(s.starts_per_burner_hour, 6.0);
    assert_eq!(s.median_run_secs, Some(9 * MIN)); // between 8 and 10
    assert_eq!(s.p10_run_secs, Some(4 * MIN));
}

#[test]
fn run_statistics_without_runs() {
    let s = run_stats(&[], 24 * HOUR);
    assert_eq!(
        (s.starts, s.median_run_secs, s.starts_per_burner_hour),
        (0, None, 0.0)
    );
}

#[test]
fn share_of_time_a_condition_holds_while_the_burner_runs() {
    // burner on 0..60 min; return temperature 50 °C for 0..45, 60 °C afterwards
    let b = burner(&[(0, true), (HOUR, false)]);
    let ret = Series::from(vec![(0, 50.0), (45 * MIN, 60.0)]);
    let runs = burner_runs(
        &b,
        Window {
            start: 0,
            end: 2 * HOUR,
        },
    );
    let share = share_while(&runs, &ret, |t| t < 55.0).unwrap();
    assert!((share - 0.75).abs() < 1e-9, "{share}");
    // no value known for part of the runs: only the known part counts
    let late = Series::from(vec![(30 * MIN, 50.0)]);
    assert_eq!(share_while(&runs, &late, |t| t < 55.0), Some(1.0));
    assert_eq!(share_while(&[], &ret, |t| t < 55.0), None);
}

#[test]
fn time_weighted_mean_while_running() {
    let b = burner(&[
        (0, true),
        (HOUR, false),
        (2 * HOUR, true),
        (3 * HOUR, false),
    ]);
    let modulation = Series::from(vec![(0, 20.0), (30 * MIN, 40.0), (2 * HOUR, 100.0)]);
    let runs = burner_runs(
        &b,
        Window {
            start: 0,
            end: 4 * HOUR,
        },
    );
    // (30 min × 20 + 30 min × 40 + 60 min × 100) / 120 min = 65
    assert_eq!(mean_while(&runs, &modulation), Some(65.0));
}

fn temps(samples: &[(u64, f64)]) -> Series<f64> {
    Series::from(samples.to_vec())
}

const DAY: Window = Window {
    start: 0,
    end: 24 * HOUR,
};

#[test]
fn known_time_starts_with_the_first_sample() {
    assert_eq!(known_secs(&temps(&[(6 * HOUR, 50.0)]), DAY), 18 * HOUR);
    assert_eq!(known_secs(&Series::default(), DAY), 0);
}

#[test]
fn maximum_inside_the_window() {
    let t = temps(&[(0, 50.0), (HOUR, 62.0), (2 * HOUR, 48.0), (25 * HOUR, 70.0)]);
    assert_eq!(max_over(&t, DAY), Some(62.0));
    assert_eq!(max_over(&Series::default(), DAY), None);
}

#[test]
fn values_that_are_not_numbers_are_ignored() {
    let t = temps(&[(0, 50.0), (HOUR, f64::NAN), (2 * HOUR, 48.0)]);
    assert_eq!(max_over(&t, DAY), Some(50.0));
    assert_eq!(longest_at_or_above(&t, DAY, 49.0), HOUR);
}

#[test]
fn longest_stretch_at_or_above_a_level() {
    // 62 °C for 30 min, then 60, 61 °C for 50 min in all, then 59 °C
    let t = temps(&[
        (0, 50.0),
        (HOUR, 62.0),
        (HOUR + 30 * MIN, 50.0),
        (5 * HOUR, 60.0),
        (5 * HOUR + 20 * MIN, 61.0),
        (5 * HOUR + 50 * MIN, 59.0),
    ]);
    assert_eq!(longest_at_or_above(&t, DAY, 60.0), 50 * MIN);
    assert_eq!(longest_at_or_above(&t, DAY, 63.0), 0);
    // clipped to the window
    let late = Window {
        start: 5 * HOUR + 30 * MIN,
        end: DAY.end,
    };
    assert_eq!(longest_at_or_above(&t, late, 60.0), 20 * MIN);
}
