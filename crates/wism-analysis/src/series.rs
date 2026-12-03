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
