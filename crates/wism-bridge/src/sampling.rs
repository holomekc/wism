//! How often the gateway samples each value on the bus: three classes, their intervals and
//! per-value overrides.
//!
//! The gateway reads a subscribed value from the bus every interval and pushes it only when
//! it changed. The eBus manages about six reads per second, so the important live values are
//! sampled fast and the rest less often. Which values are important comes from the WOLF data,
//! see `Classifier::classify` and docs/architecture.md.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::str::FromStr;

use wism_analysis::roles;
use wism_model::catalog::{Catalog, DescriptorKind, ParameterDescriptor};
use wism_proto::bundle::RequestEntry;

use crate::entities::{Access, EntityKind};

/// How often a value is sampled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SamplingClass {
    /// Important live values: temperatures, burner, pumps, modulation, operating state.
    Fast,
    /// The other read-only live values.
    Measured,
    /// Settings (writable), counters and static information (firmware, production date).
    Slow,
}

impl SamplingClass {
    /// Every class, fastest first.
    pub const ALL: [Self; 3] = [Self::Fast, Self::Measured, Self::Slow];

    /// `fast`, `measured` or `slow`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Measured => "measured",
            Self::Slow => "slow",
        }
    }
}

impl fmt::Display for SamplingClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SamplingClass {
    type Err = SamplingError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|c| c.as_str() == s.trim())
            .ok_or_else(|| SamplingError::UnknownClass(s.to_owned()))
    }
}

/// The shortest sampling interval allowed, in seconds: shorter ones load the eBus for little
/// gain.
pub const MIN_SECS: u16 = 10;

/// About what the eBus manages through a gateway, in reads per second.
pub const BUS_READS_PER_SEC: f64 = 6.0;

/// Above this bus load (reads per second) the sampling is reported as too fast.
pub const HIGH_LOAD: f64 = 4.0;

/// Sampling intervals per class (seconds, at least [`MIN_SECS`]) and per-value overrides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sampling {
    pub fast_secs: u16,
    pub measured_secs: u16,
    pub slow_secs: u16,
    pub overrides: Overrides,
}

impl Default for Sampling {
    /// Live values every minute, as the official client subscribes; settings, counters and
    /// static information every five minutes.
    fn default() -> Self {
        Self {
            fast_secs: 60,
            measured_secs: 60,
            slow_secs: 300,
            overrides: Overrides::default(),
        }
    }
}

impl Sampling {
    /// The interval of a class, in seconds.
    pub const fn secs(&self, class: SamplingClass) -> u16 {
        match class {
            SamplingClass::Fast => self.fast_secs,
            SamplingClass::Measured => self.measured_secs,
            SamplingClass::Slow => self.slow_secs,
        }
    }

    /// Every interval is at least [`MIN_SECS`].
    pub fn validate(&self) -> Result<(), SamplingError> {
        for class in SamplingClass::ALL {
            let secs = self.secs(class);
            if secs < MIN_SECS {
                return Err(SamplingError::TooShort { class, secs });
            }
        }
        Ok(())
    }
}

/// The class of single values, by (device, key) as in MQTT topics (`cgb_2_1`, `180005`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Overrides(pub BTreeMap<(String, String), SamplingClass>);

impl Overrides {
    /// Adds `device/key` → `class` (`fast`, `measured` or `slow`).
    pub fn insert(&mut self, value: &str, class: &str) -> Result<(), SamplingError> {
        let (device, key) = value
            .trim()
            .split_once('/')
            .filter(|(d, k)| !d.is_empty() && !k.is_empty() && !k.contains('/'))
            .ok_or_else(|| SamplingError::InvalidValue(value.to_owned()))?;
        self.0
            .insert((device.to_owned(), key.to_owned()), class.parse()?);
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl FromStr for Overrides {
    type Err = SamplingError;

    /// `device/key=class`, separated by commas: `cgb_2_1/180005=fast,mm_1/40027=slow`.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut overrides = Self::default();
        for entry in s.split(',').filter(|e| !e.trim().is_empty()) {
            let (value, class) = entry
                .split_once('=')
                .ok_or_else(|| SamplingError::InvalidOverride(entry.trim().to_owned()))?;
            overrides.insert(value, class)?;
        }
        Ok(overrides)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SamplingError {
    #[error("unknown sampling class {0:?} (fast, measured or slow)")]
    UnknownClass(String),
    #[error("sampling override {0:?} is not device/key=class")]
    InvalidOverride(String),
    #[error("{0:?} is not device/key")]
    InvalidValue(String),
    #[error("{class} sampling of {secs} s is below the minimum of {MIN_SECS} s")]
    TooShort { class: SamplingClass, secs: u16 },
}

/// Bus reads per second of a subscription: each entry is one telegram read every interval.
pub fn bus_load(entries: &[RequestEntry]) -> f64 {
    entries
        .iter()
        .filter_map(|e| match e {
            RequestEntry::Read {
                sampling_secs: Some(secs),
                ..
            } if *secs > 0 => Some(1.0 / f64::from(*secs)),
            _ => None,
        })
        .sum()
}

/// What the WOLF data tells about the live values of one device template.
#[derive(Debug, Default)]
pub(crate) struct Classifier {
    /// Parameters at the ports of the plant schematic.
    schematic: HashSet<u32>,
    /// Time series of the heating check.
    series: HashSet<u32>,
    /// The template has a schematic or values recorded in the history; otherwise the
    /// fallback rule applies.
    has_live_data: bool,
}

impl Classifier {
    pub(crate) fn new(catalog: &Catalog, template: &str) -> Self {
        let Some(device) = catalog.device_by_name(template) else {
            return Self::default();
        };
        let own = || device.parameters.iter().filter(|r| !r.dependent);
        let schematic: HashSet<u32> = own().filter(|r| r.schematic).map(|r| r.ptid).collect();
        let recorded = own().any(|r| catalog.parameter(r.ptid).is_some_and(|p| p.protocol));
        Self {
            has_live_data: recorded || !schematic.is_empty(),
            schematic,
            series: roles::resolve(catalog, device)
                .series()
                .into_iter()
                .collect(),
        }
    }

    /// The class of a served parameter:
    ///
    /// - slow: writable settings, counters, and read-only numbers without a unit that the
    ///   official client does not record in its history (firmware, production date, bus
    ///   address);
    /// - fast: read-only values in the plant schematic, the time series of the heating check,
    ///   and the values the official client records in its history that users see (not
    ///   installer-only). A template without a schematic or recorded values falls back to the
    ///   temperatures, percentages and on/off states users see. Set points, averaged values
    ///   and pressures are never fast (see [`follows_slowly`]);
    /// - measured: the other read-only values.
    pub(crate) fn classify(
        &self,
        p: &ParameterDescriptor,
        access: Access,
        kind: &EntityKind,
    ) -> SamplingClass {
        if access.writable || kind.is_counter() {
            return SamplingClass::Slow;
        }
        let user = !access.expert;
        let fallback = !self.has_live_data
            && user
            && (matches!(p.unit.as_deref(), Some("°C" | "%"))
                || matches!(kind, EntityKind::BinarySensor));
        let live = self.schematic.contains(&p.ptid)
            || self.series.contains(&p.ptid)
            || (p.protocol && user)
            || fallback;
        if live && !follows_slowly(p) {
            return SamplingClass::Fast;
        }
        let unitless_number = p.kind == DescriptorKind::Numeric
            && p.unit.is_none()
            && matches!(kind, EntityKind::Sensor { .. });
        if unitless_number && !p.protocol {
            return SamplingClass::Slow;
        }
        SamplingClass::Measured
    }
}

/// Read-only values that follow others or move slowly, so they are not fast even when the
/// WOLF data marks them as live: set points (`…soll…`, `Sollwert …`), averaged values
/// (`Gemittelte …`, `… gemittelt`) and pressures (bar). The WOLF data has no flag for them;
/// its parameter names (German) are consistent across templates.
fn follows_slowly(p: &ParameterDescriptor) -> bool {
    let name = p.name.to_lowercase();
    name.contains("soll") || name.contains("gemittelt") || p.unit.as_deref() == Some("bar")
}
