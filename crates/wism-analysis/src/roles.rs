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
use crate::rules::{Inputs, Settings};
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
    /// HG25: boiler overtemperature during DHW charging.
    pub hg25: Option<u32>,
    /// HG40: system configuration.
    pub hg40: Option<Coded>,
    /// HG12 gas type (one per device variant); on means liquefied petroleum gas.
    pub lpg: Vec<Switch>,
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
const DHW_SETPOINT: [&str; 2] = ["Warmwassersolltemperatur", "Speichersolltemperatur"];
/// Suffix of storage charging pumps (Speicher-, Schicht-, Schichtenladepumpe, Ladepumpe).
const CHARGING_PUMP: &str = "ladepumpe";
const ON: &str = "Ein";
const DHW: &str = "Warmwasser";

pub fn resolve(catalog: &Catalog, device: &DeviceTemplate) -> Roles {
    let params: Vec<&ParameterDescriptor> = device
        .parameters
        .iter()
        .filter_map(|r| catalog.parameter(r.ptid))
        .collect();
    // Live values carry no service code; service codes mark settings.
    let status: Vec<&ParameterDescriptor> = params
        .iter()
        .copied()
        .filter(|p| p.service_code.is_none())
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
        // Service codes are reused with other meanings (HG12 is the device output on some
        // templates), so each setting is also checked for its expected shape.
        hg25: setting("HG25")
            .find(|p| matches!(p.unit.as_deref(), Some("°C" | "K")))
            .map(|p| p.ptid),
        hg40: setting("HG40").find_map(coded),
        lpg: setting("HG12")
            .filter(|p| p.name == "Gasart")
            .filter_map(|p| switch(p, is_lpg))
            .collect(),
    }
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

/// A two-way choice with a "Warmwasser" (DHW) position: the 3-way diverter valve.
fn dhw_valve(p: &ParameterDescriptor) -> Option<Switch> {
    if p.options.len() != 2 {
        return None;
    }
    switch(p, |t| t == DHW)
}

fn charging_pump(p: &ParameterDescriptor) -> Option<Switch> {
    if !p.name.to_lowercase().ends_with(CHARGING_PUMP) {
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

/// Gas type texts for liquefied petroleum gas: "LPG", or "FG" (Flüssiggas) as in "28KW FG".
fn is_lpg(text: &str) -> bool {
    text.contains("LPG")
        || text.contains("Flüssiggas")
        || text.contains("Propan")
        || text.split_whitespace().any(|w| w == "FG")
}

/// Why a device cannot feed the heating check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Unsupported {
    #[error("the device has no burner on/off signal")]
    NoBurnerSignal,
    #[error("the heating check rules are calibrated for boilers, not heat pumps")]
    HeatPump,
}

/// Builds the check inputs from numeric samples per ptid (raw list values for lists, see
/// [`numeric`]). Settings take the value in force at the end of the window.
pub fn inputs(
    roles: &Roles,
    window: Window,
    samples: &HashMap<u32, Series<f64>>,
) -> Result<Inputs, Unsupported> {
    let burner = match (roles.generator, &roles.burner) {
        (Some(Generator::Boiler), Some(burner)) => burner,
        (Some(Generator::HeatPump), _) => return Err(Unsupported::HeatPump),
        _ => return Err(Unsupported::NoBurnerSignal),
    };
    let series = |ptid: Option<u32>| ptid.and_then(|p| samples.get(&p)).cloned();
    let last = |ptid: u32| {
        let s = samples.get(&ptid)?;
        window.end.checked_sub(1).and_then(|t| s.value_at(t))
    };
    let charging: Vec<Series<bool>> = roles
        .dhw_charging
        .iter()
        .filter_map(|s| switched(s, samples))
        .collect();
    let lpg = roles
        .lpg
        .iter()
        .any(|s| last(s.ptid).is_some_and(|v| s.is_on(v)));
    let defaults = Settings::default();
    Ok(Inputs {
        window,
        burner: switched(burner, samples).unwrap_or_default(),
        dhw_charging: any_on(&charging),
        flow: series(roles.flow),
        return_temp: series(roles.return_temp),
        modulation: series(roles.modulation),
        dhw_setpoint: series(roles.dhw_setpoint),
        settings: Settings {
            dew_point: if lpg {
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

/// A decoded value as a number: list and on/off values are their raw numbers.
pub fn numeric(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.to_f64(),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        Value::Text(_) => None,
    }
}

fn switched(s: &Switch, samples: &HashMap<u32, Series<f64>>) -> Option<Series<bool>> {
    let raw = samples.get(&s.ptid)?;
    Some(Series::from(
        raw.samples()
            .iter()
            .map(|(t, v)| (*t, s.is_on(*v)))
            .collect::<Vec<_>>(),
    ))
}

/// On while any series is on; `None` without any series. Unknown counts as off once at least
/// one series has a value.
fn any_on(series: &[Series<bool>]) -> Option<Series<bool>> {
    if series.is_empty() {
        return None;
    }
    let mut times: Vec<u64> = series
        .iter()
        .flat_map(|s| s.samples().iter().map(|(t, _)| *t))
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
    (raw.is_finite() && raw.fract() == 0.0).then_some(raw as i64)
}
