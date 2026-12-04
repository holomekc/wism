//! Roles: which parameter of a device template feeds which input of the heating check.
//!
//! The roles are found from the catalog (names, service codes, units and option texts of the
//! official WOLF data), not from per-installation tables, so a template that follows the WOLF
//! naming is covered without code changes. The rules and the coverage per template are in
//! docs/heating-check.md.

use std::collections::HashMap;

use rust_decimal::prelude::ToPrimitive;
use wism_model::catalog::{Catalog, DescriptorKind, DeviceTemplate, ParameterDescriptor};
use wism_model::value::Value;

use crate::kpi::Window;
use crate::rules::{BoilerInputs, HygieneInputs, Settings};
use crate::series::Series;

/// Flue-gas dew point with liquefied petroleum gas (propane), see docs/heating-check.md.
pub const DEW_POINT_LPG: f64 = 52.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Generator {
    Boiler,
    HeatPump,
}

/// A list parameter read as on/off: on while its raw value is one of `on`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Switch {
    pub ptid: u32,
    pub on: Vec<i64>,
}

impl Switch {
    fn is_on(&self, raw: f64) -> bool {
        raw_value(raw).is_some_and(|v| self.on.contains(&v))
    }
}

/// A list parameter whose option texts are numbers, e.g. HG40 (raw 6 shows "12").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Coded {
    pub ptid: u32,
    /// Raw value → number in the option text.
    pub codes: Vec<(i64, i64)>,
}

impl Coded {
    fn decode(&self, raw: f64) -> Option<i64> {
        let raw = raw_value(raw)?;
        self.codes.iter().find(|(r, _)| *r == raw).map(|(_, c)| *c)
    }
}

/// The parameters (ptids) of one device template that feed the heating check.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Roles {
    /// What the on/off signal in `burner` switches; `None` without such a signal.
    pub generator: Option<Generator>,
    /// Burner (boiler) or compressor (heat pump) on/off.
    pub burner: Option<Switch>,
    /// On while any of them is on: 3-way valve in the DHW position, storage charging pumps.
    pub dhw_charging: Vec<Switch>,
    /// Boiler flow temperature.
    pub flow: Option<u32>,
    pub return_temp: Option<u32>,
    /// Modulation in percent.
    pub modulation: Option<u32>,
    pub dhw_setpoint: Option<u32>,
    /// Measured DHW (storage) temperature.
    pub dhw_temp: Option<u32>,
    /// HG23: maximum DHW temperature.
    pub hg23: Option<u32>,
    /// HG25: boiler overtemperature during DHW charging.
    pub hg25: Option<u32>,
    /// HG40: system configuration.
    pub hg40: Option<Coded>,
    /// HG12 gas type, one per device variant (all read the same value).
    pub gas_type: Vec<GasType>,
    /// A07 anti-legionella function: on for every option but `Aus` (a weekday or daily). On
    /// the control module (BM, BM-2), see [`Roles::with_dhw_controller`].
    pub anti_legionella: Option<Switch>,
    /// A23 start time of the anti-legionella function (a time of day, not a sample: for
    /// showing the current setting with a finding).
    pub anti_legionella_start: Option<u32>,
}

impl Roles {
    /// The parameters whose time series the rules analyse (not the settings), ascending.
    pub fn series(&self) -> Vec<u32> {
        let switches = self.burner.iter().chain(&self.dhw_charging).map(|s| s.ptid);
        let values = [
            self.flow,
            self.return_temp,
            self.modulation,
            self.dhw_setpoint,
            self.dhw_temp,
        ];
        let mut out: Vec<u32> = switches.chain(values.into_iter().flatten()).collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Takes the DHW roles that live on the control module (A07, A23) from `controller`
    /// where this template has none. A heat generator and its control module are separate
    /// devices; their samples go into the same map for [`hygiene_inputs`] (ptids are unique).
    #[must_use]
    pub fn with_dhw_controller(mut self, controller: &Roles) -> Self {
        if self.anti_legionella.is_none() {
            self.anti_legionella.clone_from(&controller.anti_legionella);
        }
        if self.anti_legionella_start.is_none() {
            self.anti_legionella_start = controller.anti_legionella_start;
        }
        self
    }
}

/// A gas type list: which raw values mean liquefied petroleum gas, which another gas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GasType {
    pub ptid: u32,
    pub lpg: Vec<i64>,
    pub other: Vec<i64>,
}

/// Status names of the on/off signal, by generator.
const BURNER: [&str; 2] = ["Brenner", "Flamme"];
const COMPRESSOR: [&str; 1] = ["Verdichter"];
/// Status names in order of preference.
const FLOW: [&str; 3] = [
    "Kesseltemperatur",
    "Vorlauftemperatur",
    "Vorlauftemperatur 1",
];
const RETURN: [&str; 1] = ["Rücklauftemperatur"];
const MODULATION: [&str; 4] = [
    "Modulationsgrad",
    "Aktuelle Brennerleistung",
    "Aktuelle Leistungsvorgabe Verdichter",
    "Aktuelle angeforderte Geräteleistung",
];
/// `T_WWasser …`: the older heat pumps (BWS-1, BWL-1, BWW-1).
const DHW_SETPOINT: [&str; 3] = [
    "Warmwassersolltemperatur",
    "Speichersolltemperatur",
    "T_WWasser soll",
];
/// Measured storage temperature. Not `Auslauftemperatur Warmwasser` (combi boiler outlet).
const DHW_TEMP: [&str; 3] = ["Warmwassertemperatur", "Speichertemperatur", "T_WWasser"];
/// DHW storage charging pumps. Not a suffix match: `Speicherentladepumpe` (discharge) and
/// solar or buffer charging pumps also end in "ladepumpe".
const CHARGING_PUMP: [&str; 4] = [
    "Speicherladepumpe",
    "Ladepumpe",
    "Schichtladepumpe",
    "Schichtenladepumpe",
];
/// Part of the name of the 3-way diverter valve.
const VALVE: &str = "ventil";
const ON: &str = "Ein";
const OFF: &str = "Aus";
const DHW: &str = "Warmwasser";

pub fn resolve(catalog: &Catalog, device: &DeviceTemplate) -> Roles {
    // Dependent references are values of other devices that a template shows (the DHW system
    // views list the storage temperatures of every heat generator); they are not its own.
    let params: Vec<&ParameterDescriptor> = device
        .parameters
        .iter()
        .filter(|r| !r.dependent)
        .filter_map(|r| catalog.parameter(r.ptid))
        .collect();
    // Live values are read-only and carry no service code; service codes mark settings.
    let status: Vec<&ParameterDescriptor> = params
        .iter()
        .copied()
        .filter(|p| p.service_code.is_none() && p.read_only_condition == "True")
        .collect();
    let setting = |code: &'static str| {
        params
            .iter()
            .copied()
            .filter(move |p| p.service_code.as_deref() == Some(code))
    };

    let (generator, burner) = match on_off(&status, &BURNER) {
        Some(s) => (Some(Generator::Boiler), Some(s)),
        None => match on_off(&status, &COMPRESSOR) {
            Some(s) => (Some(Generator::HeatPump), Some(s)),
            None => (None, None),
        },
    };
    Roles {
        generator,
        burner,
        dhw_charging: status
            .iter()
            .filter_map(|p| dhw_valve(p).or_else(|| charging_pump(p)))
            .collect(),
        flow: named(&status, &FLOW, "°C"),
        return_temp: named(&status, &RETURN, "°C"),
        modulation: named(&status, &MODULATION, "%"),
        dhw_setpoint: named(&status, &DHW_SETPOINT, "°C"),
        dhw_temp: named(&status, &DHW_TEMP, "°C"),
        // Service codes are reused with other meanings (HG12 is the device output on some
        // templates), so each setting is also checked for its expected shape.
        hg25: setting("HG25")
            .find(|p| matches!(p.unit.as_deref(), Some("°C" | "K")))
            .map(|p| p.ptid),
        hg23: setting("HG23")
            .find(|p| p.unit.as_deref() == Some("°C"))
            .map(|p| p.ptid),
        hg40: setting("HG40").find_map(coded),
        gas_type: setting("HG12")
            .filter(|p| p.name == "Gasart")
            .filter_map(gas_type)
            .collect(),
        anti_legionella: setting("A07").find_map(off_switch),
        anti_legionella_start: setting("A23")
            .find(|p| p.control == "TimeInput")
            .map(|p| p.ptid),
    }
}

/// A list with an `Aus` option, on for every other option; `None` without `Aus`, as off
/// would be unknown.
fn off_switch(p: &ParameterDescriptor) -> Option<Switch> {
    if !p.options.iter().any(|o| o.text == OFF) {
        return None;
    }
    switch(p, |t| t != OFF)
}

/// First list parameter (by name preference) with an "Ein" option.
fn on_off(params: &[&ParameterDescriptor], names: &[&str]) -> Option<Switch> {
    names.iter().find_map(|name| {
        params
            .iter()
            .filter(|p| p.name == *name)
            .find_map(|p| switch(p, |t| t == ON))
    })
}

/// First parameter (by name preference) with the unit.
fn named(params: &[&ParameterDescriptor], names: &[&str], unit: &str) -> Option<u32> {
    names.iter().find_map(|name| {
        params
            .iter()
            .find(|p| p.name == *name && p.unit.as_deref() == Some(unit))
            .map(|p| p.ptid)
    })
}

/// A valve with two positions, one of them "Warmwasser" (DHW): the 3-way diverter valve.
fn dhw_valve(p: &ParameterDescriptor) -> Option<Switch> {
    if p.options.len() != 2 || !p.name.to_lowercase().contains(VALVE) {
        return None;
    }
    switch(p, |t| t == DHW)
}

fn charging_pump(p: &ParameterDescriptor) -> Option<Switch> {
    if !CHARGING_PUMP.contains(&p.name.as_str()) {
        return None;
    }
    switch(p, |t| t == ON)
}

/// A list parameter that is on for the options whose text matches; `None` if none does.
fn switch(p: &ParameterDescriptor, on: impl Fn(&str) -> bool) -> Option<Switch> {
    if p.kind != DescriptorKind::List {
        return None;
    }
    let on: Vec<i64> = p
        .options
        .iter()
        .filter(|o| on(&o.text))
        .map(|o| o.value)
        .collect();
    (!on.is_empty()).then_some(Switch { ptid: p.ptid, on })
}

/// A list parameter whose option texts are all numbers.
fn coded(p: &ParameterDescriptor) -> Option<Coded> {
    if p.kind != DescriptorKind::List || p.options.is_empty() {
        return None;
    }
    let codes: Option<Vec<(i64, i64)>> = p
        .options
        .iter()
        .map(|o| o.text.trim().parse().ok().map(|c| (o.value, c)))
        .collect();
    Some(Coded {
        ptid: p.ptid,
        codes: codes?,
    })
}

/// A gas type list with at least one LPG option.
fn gas_type(p: &ParameterDescriptor) -> Option<GasType> {
    if p.kind != DescriptorKind::List {
        return None;
    }
    let (lpg, other): (Vec<_>, Vec<_>) = p.options.iter().partition(|o| is_lpg(&o.text));
    (!lpg.is_empty()).then(|| GasType {
        ptid: p.ptid,
        lpg: lpg.iter().map(|o| o.value).collect(),
        other: other.iter().map(|o| o.value).collect(),
    })
}

/// Gas type texts for liquefied petroleum gas: "LPG", or "FG" (Flüssiggas) as in "28KW FG".
fn is_lpg(text: &str) -> bool {
    text.contains("LPG")
        || text.contains("Flüssiggas")
        || text.contains("Propan")
        || text.split_whitespace().any(|w| w == "FG")
}

/// Why a device cannot feed a rule group of the heating check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Unsupported {
    /// Boiler rules: no burner on/off signal.
    #[error("the device has no burner on/off signal")]
    NoBurnerSignal,
    /// Boiler rules: their thresholds are for boilers (research §6).
    #[error("the boiler rules are calibrated for boilers, not heat pumps")]
    HeatPump,
    /// Boiler rules: no data rather than an idle burner (e.g. an expert-only burner signal
    /// that is not served).
    #[error("no samples of the burner signal")]
    NoBurnerSamples,
    /// Hygiene rules: the template has no DHW storage temperature (control modules, solar
    /// and ventilation modules, …).
    #[error("the device has no DHW storage temperature")]
    NoDhwTemperature,
    /// Hygiene rules: no data rather than a storage that is fine.
    #[error("no samples of the DHW storage temperature")]
    NoDhwSamples,
}

impl Unsupported {
    /// Stable key for machine-readable output.
    pub const fn key(self) -> &'static str {
        match self {
            Self::NoBurnerSignal => "no_burner_signal",
            Self::HeatPump => "heat_pump",
            Self::NoBurnerSamples => "no_burner_samples",
            Self::NoDhwTemperature => "no_dhw_temperature",
            Self::NoDhwSamples => "no_dhw_samples",
        }
    }
}

/// Builds the inputs of the boiler rules from numeric samples per ptid (raw list values for
/// lists, see [`numeric`]). Settings take the value in force at the end of the window. Only
/// boilers with samples of their burner signal feed these rules.
pub fn boiler_inputs(
    roles: &Roles,
    window: Window,
    samples: &HashMap<u32, Series<f64>>,
) -> Result<BoilerInputs, Unsupported> {
    let burner = match (roles.generator, &roles.burner) {
        (Some(Generator::Boiler), Some(burner)) => burner,
        (Some(Generator::HeatPump), _) => return Err(Unsupported::HeatPump),
        _ => return Err(Unsupported::NoBurnerSignal),
    };
    let burner = switched(burner, samples).ok_or(Unsupported::NoBurnerSamples)?;
    let last = |ptid: u32| last(samples, window, ptid);
    // Variants read the same value; one that does not know it has no say, and variants that
    // disagree leave the gas type unknown.
    let (mut lpg, mut other) = (false, false);
    for g in &roles.gas_type {
        if let Some(raw) = last(g.ptid).and_then(raw_value) {
            lpg |= g.lpg.contains(&raw);
            other |= g.other.contains(&raw);
        }
    }
    let defaults = Settings::default();
    Ok(BoilerInputs {
        window,
        burner,
        dhw_charging: dhw_charging(roles, samples),
        flow: series(samples, roles.flow),
        return_temp: series(samples, roles.return_temp),
        modulation: series(samples, roles.modulation),
        dhw_setpoint: series(samples, roles.dhw_setpoint),
        settings: Settings {
            dew_point: if lpg && !other {
                DEW_POINT_LPG
            } else {
                defaults.dew_point
            },
            hg25: roles.hg25.and_then(last),
            hg40: roles
                .hg40
                .as_ref()
                .and_then(|h| last(h.ptid).and_then(|v| h.decode(v))),
        },
    })
}

/// Builds the inputs of the drinking-water hygiene rules, like [`boiler_inputs`]. Every
/// device with a DHW storage temperature feeds them, whatever heats the storage: boilers,
/// heat pumps, boiler controllers and modules that charge a storage.
pub fn hygiene_inputs(
    roles: &Roles,
    window: Window,
    samples: &HashMap<u32, Series<f64>>,
) -> Result<HygieneInputs, Unsupported> {
    let ptid = roles.dhw_temp.ok_or(Unsupported::NoDhwTemperature)?;
    let dhw_temp = samples
        .get(&ptid)
        .filter(|s| !s.samples().is_empty())
        .cloned()
        .ok_or(Unsupported::NoDhwSamples)?;
    Ok(HygieneInputs {
        window,
        dhw_charging: dhw_charging(roles, samples),
        dhw_setpoint: series(samples, roles.dhw_setpoint),
        dhw_temp: Some(dhw_temp),
        anti_legionella: roles
            .anti_legionella
            .as_ref()
            .and_then(|s| switched(s, samples)),
        hg23: roles.hg23.and_then(|p| last(samples, window, p)),
    })
}

fn series(samples: &HashMap<u32, Series<f64>>, ptid: Option<u32>) -> Option<Series<f64>> {
    ptid.and_then(|p| samples.get(&p)).cloned()
}

/// The value in force at the end of the window.
fn last(samples: &HashMap<u32, Series<f64>>, window: Window, ptid: u32) -> Option<f64> {
    let s = samples.get(&ptid)?;
    window.end.checked_sub(1).and_then(|t| s.value_at(t))
}

fn dhw_charging(roles: &Roles, samples: &HashMap<u32, Series<f64>>) -> Option<Series<bool>> {
    let charging: Vec<Series<bool>> = roles
        .dhw_charging
        .iter()
        .filter_map(|s| switched(s, samples))
        .collect();
    any_on(&charging)
}

/// A decoded value as a number: list and on/off values are their raw numbers.
pub fn numeric(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.to_f64(),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        Value::Text(_) => None,
    }
}

/// The on/off series of a switch; `None` without samples.
fn switched(s: &Switch, samples: &HashMap<u32, Series<f64>>) -> Option<Series<bool>> {
    let raw = samples.get(&s.ptid)?;
    if raw.samples().is_empty() {
        return None;
    }
    Some(Series::from(
        raw.samples()
            .iter()
            .map(|(t, v)| (*t, s.is_on(*v)))
            .collect::<Vec<_>>(),
    ))
}

/// On while any series is on, from the time every series has a value; `None` without data.
fn any_on(series: &[Series<bool>]) -> Option<Series<bool>> {
    let start = series
        .iter()
        .map(|s| s.samples().first().map(|(t, _)| *t))
        .collect::<Option<Vec<u64>>>()?
        .into_iter()
        .max()?;
    let mut times: Vec<u64> = series
        .iter()
        .flat_map(|s| s.samples().iter().map(|(t, _)| *t))
        .filter(|t| *t >= start)
        .collect();
    times.sort_unstable();
    times.dedup();
    let mut out: Vec<(u64, bool)> = Vec::new();
    for t in times {
        let on = series.iter().any(|s| s.value_at(t) == Some(true));
        if out.last().is_none_or(|(_, last)| *last != on) {
            out.push((t, on));
        }
    }
    Some(Series::from(out))
}

/// A raw list value; samples of list parameters are whole numbers.
fn raw_value(raw: f64) -> Option<i64> {
    let whole = raw.is_finite() && raw.fract() == 0.0;
    #[expect(clippy::cast_possible_truncation, reason = "used only when whole")]
    let value = raw as i64;
    whole.then_some(value)
}
