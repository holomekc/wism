//! How a WOLF parameter appears in Home Assistant, and what writing it accepts.

use crate::command::Rule;
use crate::sampling::SamplingClass;
use crate::values::StateKind;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use wism_model::catalog::{Catalog, ConverterSpec, DescriptorKind, ParameterDescriptor};
use wism_model::convert::Converter;

/// A WOLF device as shown in Home Assistant.
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    /// Stable identifier within the installation, e.g. `cgb_2_1`.
    pub slug: String,
    /// Translated name, e.g. "Heat generator 1".
    pub name: String,
    /// The German name `name` is translated from, without the index (`Heizgerät`).
    pub german_name: String,
    /// The index appended to `name` because several devices share it.
    pub name_index: Option<u8>,
    /// Device template, e.g. `CGB-2`.
    pub model: String,
    pub sw_version: Option<String>,
    /// Slug of the device this one is hosted by; `None`: the gateway.
    pub via: Option<String>,
}

/// A WOLF parameter as a Home Assistant entity.
#[derive(Debug, Clone, PartialEq)]
pub struct Entity {
    /// Identifier below the device: the parameter id.
    pub key: String,
    pub unique_id: String,
    /// Translated name.
    pub name: String,
    pub kind: EntityKind,
    pub category: Option<Category>,
    pub enabled_by_default: bool,
    /// How often the value is sampled, as wism classifies it (overrides aside).
    pub sampling: SamplingClass,
}

/// Option key → translated text, in the order of the WOLF data.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Options(pub Vec<(i64, String)>);

/// How an entity appears in Home Assistant; the platform follows from it.
#[derive(Debug, Clone, PartialEq)]
pub enum EntityKind {
    Sensor {
        unit: Option<String>,
        device_class: Option<String>,
        state_class: Option<String>,
        /// Display precision (digits after the decimal point) from the WOLF data.
        decimals: Option<u32>,
    },
    Number {
        unit: Option<String>,
        /// Home Assistant number device class (same names as for sensors).
        device_class: Option<String>,
        min: f64,
        max: f64,
        step: f64,
        /// Display precision (digits after the decimal point) from the WOLF data.
        decimals: Option<u32>,
    },
    /// Read-only option list.
    Enum { options: Options },
    /// Writable option list.
    Select { options: Options },
    /// On/off.
    BinarySensor,
    /// Writable on/off.
    Switch,
}

impl EntityKind {
    /// Home Assistant platform.
    pub fn platform(&self) -> &'static str {
        match self {
            Self::Sensor { .. } | Self::Enum { .. } => "sensor",
            Self::Number { .. } => "number",
            Self::Select { .. } => "select",
            Self::BinarySensor => "binary_sensor",
            Self::Switch => "switch",
        }
    }

    /// A sensor that only counts up: operating hours, energy, burner starts.
    pub fn is_counter(&self) -> bool {
        matches!(self, Self::Sensor { state_class: Some(c), .. } if c == "total_increasing")
    }

    /// The state type an entity of this kind expects.
    pub fn state_kind(&self) -> StateKind {
        match self {
            Self::Sensor { .. } | Self::Number { .. } => StateKind::Number,
            Self::BinarySensor | Self::Switch => StateKind::Bool,
            Self::Enum { .. } | Self::Select { .. } => StateKind::Key,
        }
    }
}

/// Home Assistant entity category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Config,
    Diagnostic,
}

/// What the detected installation allows for a parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Access {
    pub writable: bool,
    /// Installer parameter (`ExpertOnly`).
    pub expert: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Described {
    /// Translated name.
    pub name: String,
    pub kind: EntityKind,
    pub rule: Rule,
    pub converter: Converter,
    /// Telegrams in converter order.
    pub telegrams: Vec<u16>,
    pub read_service: Option<u16>,
    pub write_service: Option<u16>,
    pub category: Option<Category>,
    pub enabled_by_default: bool,
}

/// `None` for parameters the official client does not show or wism cannot decode.
pub fn describe(catalog: &Catalog, ptid: u32, access: Access, language: &str) -> Option<Described> {
    let p = catalog.parameter(ptid)?;
    if matches!(p.control.as_str(), "NO_DISPLAY" | "Client_NO_DISPLAY") || p.no_data_point {
        return None;
    }
    let template = catalog.converter(ptid)?;
    let converter = template.spec.converter()?;
    let telegrams = template.spec.telegrams();
    if telegrams.is_empty() {
        return None;
    }
    let writable = access.writable && can_encode(&converter);
    let tr = |german: &str| catalog.translate(german, language).to_owned();

    let (kind, rule) = if is_text(&converter) {
        (sensor(None, None, None, None), Rule::ReadOnly)
    } else if matches!(converter, Converter::BinaryReadOnly { .. }) || is_off_on(p) {
        if writable {
            (EntityKind::Switch, Rule::OnOff)
        } else {
            (EntityKind::BinarySensor, Rule::ReadOnly)
        }
    } else if p.kind == DescriptorKind::List && !p.options.is_empty() {
        let options = Options(p.options.iter().map(|o| (o.value, tr(&o.text))).collect());
        if writable {
            let names = p
                .options
                .iter()
                .map(|o| (o.value, vec![o.text.clone(), tr(&o.text)]))
                .collect();
            (EntityKind::Select { options }, Rule::Options(names))
        } else {
            (EntityKind::Enum { options }, Rule::ReadOnly)
        }
    } else {
        let unit = Measure::of(p, &template.spec);
        // The precision belongs to the display unit, which solar statistics do not use.
        let decimals = p
            .decimals
            .filter(|_| !matches!(template.spec, ConverterSpec::SolarStatistic { .. }));
        if writable {
            let (min, max, step) = (number(p.min.as_deref()), number(p.max.as_deref()), p.step);
            let (fallback_min, fallback_max) = bounds(&converter);
            (
                EntityKind::Number {
                    unit: unit.unit,
                    device_class: unit.device_class,
                    min: min.and_then(|d| d.to_f64()).unwrap_or(fallback_min),
                    max: max.and_then(|d| d.to_f64()).unwrap_or(fallback_max),
                    step: step
                        .and_then(|d| d.to_f64())
                        .unwrap_or_else(|| default_step(p)),
                    decimals,
                },
                Rule::Range { min, max, step },
            )
        } else {
            let state_class = unit.state_class.or_else(|| {
                // 32-bit values without a unit are counters (burner starts, ...)
                Some(
                    if matches!(converter, Converter::Numeric32) {
                        "total_increasing"
                    } else {
                        "measurement"
                    }
                    .to_owned(),
                )
            });
            (
                sensor(unit.unit, unit.device_class, state_class, decimals),
                Rule::ReadOnly,
            )
        }
    };

    let mut name = tr(&p.name);
    if access.expert
        && let Some(code) = &p.service_code
    {
        name = format!("{name} ({code})");
    }
    let category = access.expert.then_some(if writable {
        Category::Config
    } else {
        Category::Diagnostic
    });
    Some(Described {
        name,
        kind,
        rule,
        converter,
        telegrams,
        read_service: template.service_read,
        write_service: template.service_write,
        category,
        enabled_by_default: !access.expert,
    })
}

fn sensor(
    unit: Option<String>,
    device_class: Option<String>,
    state_class: Option<String>,
    decimals: Option<u32>,
) -> EntityKind {
    EntityKind::Sensor {
        unit,
        device_class,
        state_class,
        decimals,
    }
}

fn can_encode(c: &Converter) -> bool {
    !matches!(
        c,
        Converter::BinaryReadOnly { .. }
            | Converter::MixerState
            | Converter::LowNibble
            | Converter::HighNibble
            | Converter::Null
    )
}

/// Values published as formatted text (dates, times, programs).
fn is_text(c: &Converter) -> bool {
    matches!(
        c,
        Converter::Bm2Date
            | Converter::Bm2Time
            | Converter::DateTime(_)
            | Converter::Timespan
            | Converter::Timeprog
            | Converter::UnicodeText { .. }
    )
}

/// Two-option lists `0 = Aus`, `1 = Ein`.
fn is_off_on(p: &ParameterDescriptor) -> bool {
    matches!(
        p.options.as_slice(),
        [a, b] if a.value == 0 && b.value == 1 && a.text == "Aus" && b.text == "Ein"
    )
}

fn number(s: Option<&str>) -> Option<Decimal> {
    s?.trim().parse().ok()
}

fn default_step(p: &ParameterDescriptor) -> f64 {
    10f64.powi(-p.decimals.unwrap_or(0).cast_signed())
}

/// Widest range a converter can write, for numbers without bounds in the data.
fn bounds(c: &Converter) -> (f64, f64) {
    match c {
        Converter::Numeric32 => (0.0, f64::from(u32::MAX)),
        _ => (-32767.0, 65534.0),
    }
}

struct Measure {
    unit: Option<String>,
    device_class: Option<String>,
    state_class: Option<String>,
}

impl Measure {
    fn of(p: &ParameterDescriptor, spec: &ConverterSpec) -> Self {
        // Solar statistics are decoded in Wh whatever the display unit says.
        let wolf = if matches!(spec, ConverterSpec::SolarStatistic { .. }) {
            "Wh"
        } else {
            match p.unit.as_deref() {
                Some(u) => u,
                None => {
                    return Self {
                        unit: None,
                        device_class: None,
                        state_class: None,
                    };
                }
            }
        };
        let (unit, class, state) = match wolf {
            "°C" => ("°C", Some("temperature"), "measurement"),
            // Temperature differences: shown in °C, but not as a temperature (no conversion).
            "K" => ("°C", None, "measurement"),
            "%r.H." | "%rH" => ("%", Some("humidity"), "measurement"),
            "bar" => ("bar", Some("pressure"), "measurement"),
            "Pa" => ("Pa", Some("pressure"), "measurement"),
            "kW" => ("kW", Some("power"), "measurement"),
            "Wh" | "kWh" | "MWh" | "GWh" => (wolf, Some("energy"), "total_increasing"),
            "Std" | "h" => ("h", Some("duration"), "total_increasing"),
            "min" => ("min", Some("duration"), "measurement"),
            "s" | "sec" => ("s", Some("duration"), "measurement"),
            "Tage" => ("d", Some("duration"), "measurement"),
            "l/min" | "L/min" => ("L/min", Some("volume_flow_rate"), "measurement"),
            "m³/h" | "m3/h" => ("m³/h", Some("volume_flow_rate"), "measurement"),
            "V" => ("V", Some("voltage"), "measurement"),
            "A" => ("A", Some("current"), "measurement"),
            "mA" => ("mA", Some("current"), "measurement"),
            "Hz" => ("Hz", Some("frequency"), "measurement"),
            "kVA" => ("kVA", Some("apparent_power"), "measurement"),
            "kVAr" => ("kvar", Some("reactive_power"), "measurement"),
            "U/min" => ("rpm", None, "measurement"),
            // Clock times are text, not a unit.
            "Uhr" => {
                return Self {
                    unit: None,
                    device_class: None,
                    state_class: None,
                };
            }
            other => (other, None, "measurement"),
        };
        Self {
            unit: Some(unit.to_owned()),
            device_class: class.map(str::to_owned),
            state_class: Some(state.to_owned()),
        }
    }
}
