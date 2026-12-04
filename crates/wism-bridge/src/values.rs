//! From gateway entries to typed state changes.

use std::collections::{HashMap, HashSet};
use std::fmt;

use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use tracing::warn;
use wism_gateway::plan::ReadItem;
use wism_model::convert::Converter;
use wism_model::telegrams::{Source, TelegramCache};
use wism_model::value::Value;
use wism_proto::bundle::{EntryState, ResponseEntry};

use crate::sampling::SamplingClass;

/// A served value: where its telegrams come from, how to decode them, and what state type
/// its entity expects.
#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    pub device: String,
    pub key: String,
    pub source: Source,
    pub telegrams: Vec<u16>,
    pub converter: Converter,
    pub kind: StateKind,
    /// How often the gateway samples it.
    pub sampling: SamplingClass,
}

impl Point {
    /// What to read for this value.
    pub fn read_item(&self) -> ReadItem {
        ReadItem {
            bus_address: self.source.0,
            telegrams: self.telegrams.clone(),
            service: self.source.1,
        }
    }
}

/// The current state of a value, typed for its entity.
///
/// `Display` renders the language-neutral text published on MQTT: numbers without trailing
/// zeros, on/off as `1`/`0`, option keys, text as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Exact, as the official client computes it; normalized (no trailing zeros).
    Number(Decimal),
    Bool(bool),
    /// Option key of an option list.
    Key(i64),
    /// Dates, times, time programs and other formatted values.
    Text(String),
}

/// What state type an entity expects; text values stay text whatever the entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateKind {
    /// Sensors and numbers.
    Number,
    /// Binary sensors and switches.
    Bool,
    /// Option lists.
    Key,
}

impl State {
    /// The state of a decoded value for an entity of the given kind.
    ///
    /// An on/off entity whose device reports neither 0 nor 1, and an option list whose value
    /// is no whole number, keep the number: it is passed on as reported, not guessed.
    pub fn of(kind: StateKind, value: Value) -> Self {
        match (kind, value) {
            (_, Value::Text(t)) => Self::Text(t),
            (StateKind::Bool, Value::Bool(b)) => Self::Bool(b),
            (StateKind::Bool, Value::Number(n)) if n.is_zero() => Self::Bool(false),
            (StateKind::Bool, Value::Number(n)) if n == Decimal::ONE => Self::Bool(true),
            // Option lists and numbers stored in a boolean telegram.
            (StateKind::Key, Value::Bool(b)) => Self::Key(i64::from(b)),
            (StateKind::Number, Value::Bool(b)) => Self::Number(u8::from(b).into()),
            (StateKind::Key, Value::Number(n)) if n.fract().is_zero() => match n.to_i64() {
                Some(key) => Self::Key(key),
                None => Self::Number(n.normalize()),
            },
            (_, Value::Number(n)) => Self::Number(n.normalize()),
        }
    }
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Number(n) => write!(f, "{}", n.normalize()),
            Self::Bool(b) => f.write_str(if *b { "1" } else { "0" }),
            Self::Key(k) => write!(f, "{k}"),
            Self::Text(t) => f.write_str(t),
        }
    }
}

/// A changed value; `state: None` clears it (the device has no value).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub device: String,
    pub key: String,
    pub state: Option<State>,
}

#[derive(Debug)]
pub struct ValueTracker {
    points: Vec<Point>,
    by_telegram: HashMap<(Source, u16), Vec<usize>>,
    cache: TelegramCache,
    /// Telegrams the gateway reported without a value.
    missing: HashSet<(Source, u16)>,
    /// Last emitted state per point; `None` until the first result of this session.
    #[expect(clippy::option_option, reason = "not emitted yet / no value / a value")]
    published: Vec<Option<Option<State>>>,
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
            let Some(state) = self.decode(i) else {
                continue;
            };
            // The first result always counts, so a retained value of an earlier run is
            // replaced or cleared.
            if self.published[i].as_ref() != Some(&state) {
                self.published[i] = Some(state.clone());
                let p = &self.points[i];
                changes.push(Change {
                    device: p.device.clone(),
                    key: p.key.clone(),
                    state,
                });
            }
        }
        changes
    }

    /// All known values, for announcing them again (e.g. after an MQTT reconnect).
    pub fn current(&self) -> impl Iterator<Item = Change> + '_ {
        self.points
            .iter()
            .zip(&self.published)
            .filter_map(|(p, v)| {
                let state = v.clone().flatten()?;
                Some(Change {
                    device: p.device.clone(),
                    key: p.key.clone(),
                    state: Some(state),
                })
            })
    }

    /// The current state of a value: `None` if unknown (not served or not read yet),
    /// `Some(None)` if the device has no value.
    pub fn state(&self, device: &str, key: &str) -> Option<Option<State>> {
        self.points
            .iter()
            .zip(&self.published)
            .find(|(p, _)| p.device == device && p.key == key)
            .and_then(|(_, v)| v.clone())
    }

    /// `Some(None)`: no value; `None`: not decodable (yet).
    #[expect(clippy::option_option, reason = "not decodable / no value / a value")]
    fn decode(&self, i: usize) -> Option<Option<State>> {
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
            Ok(value) => Some(value.map(|v| State::of(p.kind, v))),
            Err(e) => {
                warn!(device = %p.device, key = %p.key, error = %e, "cannot decode value");
                None
            }
        }
    }
}
