//! From gateway entries to MQTT payload changes.

use std::collections::{HashMap, HashSet};

use tracing::warn;
use wism_model::convert::Converter;
use wism_model::telegrams::{Source, TelegramCache};
use wism_proto::bundle::{EntryState, ResponseEntry};

/// A published value: where its telegrams come from and how to decode them.
#[derive(Debug, Clone)]
pub struct Point {
    pub device: String,
    pub key: String,
    pub source: Source,
    pub telegrams: Vec<u16>,
    pub converter: Converter,
}

/// A payload to publish; `None` clears the value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub device: String,
    pub key: String,
    pub payload: Option<String>,
}

pub struct ValueTracker {
    points: Vec<Point>,
    by_telegram: HashMap<(Source, u16), Vec<usize>>,
    cache: TelegramCache,
    /// Telegrams the gateway reported without a value.
    missing: HashSet<(Source, u16)>,
    /// Last published payload per point; `None` until the first result of this session.
    published: Vec<Option<Option<String>>>,
}

impl ValueTracker {
    pub fn new(points: Vec<Point>) -> Self {
        let mut by_telegram: HashMap<(Source, u16), Vec<usize>> = HashMap::new();
        for (i, p) in points.iter().enumerate() {
            for &t in &p.telegrams {
                by_telegram.entry((p.source, t)).or_default().push(i);
            }
        }
        Self {
            published: vec![None; points.len()],
            points,
            by_telegram,
            cache: TelegramCache::default(),
            missing: HashSet::new(),
        }
    }

    /// Applies entries from a pull or push; returns the values that changed, in point order.
    pub fn apply(&mut self, entries: &[ResponseEntry]) -> Vec<Change> {
        let mut touched = Vec::new();
        for e in entries {
            // A failed read says nothing about the value; keep the last one.
            if e.state != EntryState::Ok {
                continue;
            }
            let key = ((e.bus_address, e.service), e.infonumber);
            let Some(points) = self.by_telegram.get(&key) else {
                continue;
            };
            let word_changed = self.cache.update(key.0, e.infonumber, e.value);
            let presence_changed = if e.value.is_some() {
                self.missing.remove(&key)
            } else {
                self.missing.insert(key)
            };
            if word_changed || presence_changed {
                touched.extend(points.iter().copied());
            }
        }
        touched.sort_unstable();
        touched.dedup();

        let mut changes = Vec::new();
        for i in touched {
            // An undecodable value says nothing new; keep the last one.
            let Some(payload) = self.decode(i) else {
                continue;
            };
            // The first result always counts, so a retained value of an earlier run is
            // replaced or cleared.
            if self.published[i].as_ref() != Some(&payload) {
                self.published[i] = Some(payload.clone());
                let p = &self.points[i];
                changes.push(Change {
                    device: p.device.clone(),
                    key: p.key.clone(),
                    payload,
                });
            }
        }
        changes
    }

    /// All known values, for publishing again after an MQTT reconnect.
    pub fn current(&self) -> impl Iterator<Item = Change> + '_ {
        self.points
            .iter()
            .zip(&self.published)
            .filter_map(|(p, v)| {
                let payload = v.clone().flatten()?;
                Some(Change {
                    device: p.device.clone(),
                    key: p.key.clone(),
                    payload: Some(payload),
                })
            })
    }

    /// `Some(None)`: no value; `None`: not decodable (yet).
    fn decode(&self, i: usize) -> Option<Option<String>> {
        let p = &self.points[i];
        let Some(bytes) = self.cache.bytes(p.source, &p.telegrams) else {
            // Waiting for the other parts, unless the gateway has no value for one.
            let missing = p
                .telegrams
                .iter()
                .any(|&t| self.missing.contains(&(p.source, t)));
            return missing.then_some(None);
        };
        match p.converter.decode(&bytes) {
            Ok(value) => Some(value.as_ref().map(wism_mqtt::payload::of)),
            Err(e) => {
                warn!(device = %p.device, key = %p.key, error = %e, "cannot decode value");
                None
            }
        }
    }
}
