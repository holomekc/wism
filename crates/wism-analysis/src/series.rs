//! Step-function time series: a value holds until the next sample.

/// Samples `(seconds, value)`, sorted by time.
#[derive(Debug, Clone, PartialEq)]
pub struct Series<T> {
    samples: Vec<(u64, T)>,
}

impl<T> Default for Series<T> {
    fn default() -> Self {
        Self {
            samples: Vec::new(),
        }
    }
}

impl<T: Clone> From<Vec<(u64, T)>> for Series<T> {
    fn from(mut samples: Vec<(u64, T)>) -> Self {
        samples.sort_by_key(|(t, _)| *t);
        Self { samples }
    }
}

impl<T: Clone> Series<T> {
    pub fn push(&mut self, time: u64, value: T) {
        let at = self.samples.partition_point(|(t, _)| *t <= time);
        self.samples.insert(at, (time, value));
    }

    pub fn samples(&self) -> &[(u64, T)] {
        &self.samples
    }

    /// Constant pieces `(start, end, value)` overlapping `[start, end)`, clipped to it. Time
    /// before the first sample is unknown and left out.
    pub fn pieces(&self, start: u64, end: u64) -> Vec<(u64, u64, T)> {
        let mut out = Vec::new();
        for (i, (t, v)) in self.samples.iter().enumerate() {
            let next = self.samples.get(i + 1).map_or(u64::MAX, |(n, _)| *n);
            let (s, e) = ((*t).max(start), next.min(end));
            if s < e {
                out.push((s, e, v.clone()));
            }
        }
        out
    }

    /// Drops samples older than `time`, keeping the one in force at `time`.
    pub fn trim_before(&mut self, time: u64) {
        let keep_from = self
            .samples
            .partition_point(|(t, _)| *t <= time)
            .saturating_sub(1);
        self.samples.drain(..keep_from);
    }
}

impl<T: Clone> Series<T> {
    /// Value in force at `time`; `None` before the first sample.
    pub fn value_at(&self, time: u64) -> Option<T> {
        let at = self.samples.partition_point(|(t, _)| *t <= time);
        at.checked_sub(1).map(|i| self.samples[i].1.clone())
    }
}

/// Pieces of `[start, end)` where every series has a value: `(start, end, values)`.
pub fn joint(series: &[&Series<f64>], start: u64, end: u64) -> Vec<(u64, u64, Vec<f64>)> {
    let mut times: Vec<u64> = series
        .iter()
        .flat_map(|s| s.samples().iter().map(|(t, _)| *t))
        .filter(|t| *t > start && *t < end)
        .chain([start])
        .collect();
    times.sort_unstable();
    times.dedup();
    let mut out = Vec::new();
    for (i, &s) in times.iter().enumerate() {
        let e = times.get(i + 1).copied().unwrap_or(end);
        let values: Option<Vec<f64>> = series.iter().map(|x| x.value_at(s)).collect();
        if let Some(values) = values {
            out.push((s, e, values));
        }
    }
    out
}
