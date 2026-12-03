//! The WOLF catalog and how its parameters appear in Home Assistant.

use std::path::PathBuf;
use std::sync::Arc;

use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict};
use wism_bridge::command::{Rule, Target};
use wism_bridge::entities::{Access, Described, describe};
use wism_model::value::Value;
use wism_mqtt::discovery::{Category, EntityKind, Options};
use wism_proto::bundle::RequestEntry;

use crate::errors::{CatalogError, CommandError, ConvertError};

/// The WOLF data set generated from the official client (`wism-datagen`).
#[pyclass(frozen, module = "wism")]
pub struct Catalog {
    inner: Arc<wism_model::catalog::Catalog>,
}

#[pymethods]
impl Catalog {
    #[staticmethod]
    fn from_json(py: Python<'_>, json: &str) -> PyResult<Self> {
        let inner = py
            .detach(|| wism_model::catalog::Catalog::from_json(json))
            .map_err(|e| CatalogError::new_err(e.to_string()))?;
        Ok(Self {
            inner: Arc::new(inner),
        })
    }

    /// Reads and indexes a catalog file. Blocking: call it in an executor.
    #[staticmethod]
    fn load(py: Python<'_>, path: PathBuf) -> PyResult<Self> {
        let json = py.detach(|| std::fs::read_to_string(path))?;
        Self::from_json(py, &json)
    }

    /// The catalog built into wism, generated from the official WOLF client (see
    /// `data/README.md`). Blocking: call it in an executor.
    #[staticmethod]
    fn default(py: Python<'_>) -> PyResult<Self> {
        let inner = py
            .detach(wism_data::catalog)
            .map_err(|e| CatalogError::new_err(e.to_string()))?;
        Ok(Self {
            inner: Arc::new(inner),
        })
    }

    /// Where the data comes from, e.g. `WOLF Smartset 4.0.7`.
    #[getter]
    fn source(&self) -> &str {
        self.inner.source()
    }

    /// Languages (ISO 639-1) with translations, plus German.
    #[getter]
    fn languages(&self) -> Vec<&str> {
        self.inner.languages()
    }

    /// Translation of a German catalog text; falls back to German.
    fn translate(&self, german: &str, language: &str) -> String {
        self.inner.translate(german, language).to_owned()
    }

    /// How a parameter appears in Home Assistant; `None` if the official client hides it or
    /// wism cannot decode it.
    #[pyo3(signature = (ptid, *, writable = false, expert = false, language = "de"))]
    fn describe(&self, ptid: u32, writable: bool, expert: bool, language: &str) -> Option<Entity> {
        let access = Access { writable, expert };
        describe(&self.inner, ptid, access, language).map(|described| Entity { described })
    }
}

/// A WOLF parameter as a Home Assistant entity, with its decoder and write rules.
#[pyclass(frozen, module = "wism")]
pub struct Entity {
    described: Described,
}

#[pymethods]
impl Entity {
    /// Home Assistant platform: `sensor`, `binary_sensor`, `number`, `select` or `switch`.
    #[getter]
    fn platform(&self) -> &'static str {
        self.described.kind.platform()
    }

    /// Translated name.
    #[getter]
    fn name(&self) -> &str {
        &self.described.name
    }

    #[getter]
    fn unit(&self) -> Option<&str> {
        match &self.described.kind {
            EntityKind::Sensor { unit, .. } | EntityKind::Number { unit, .. } => unit.as_deref(),
            _ => None,
        }
    }

    #[getter]
    fn device_class(&self) -> Option<&str> {
        match &self.described.kind {
            EntityKind::Sensor { device_class, .. } => device_class.as_deref(),
            EntityKind::Enum { .. } => Some("enum"),
            _ => None,
        }
    }

    #[getter]
    fn state_class(&self) -> Option<&str> {
        match &self.described.kind {
            EntityKind::Sensor { state_class, .. } => state_class.as_deref(),
            _ => None,
        }
    }

    #[getter]
    fn min(&self) -> Option<f64> {
        self.number().map(|(min, _, _)| min)
    }

    #[getter]
    fn max(&self) -> Option<f64> {
        self.number().map(|(_, max, _)| max)
    }

    #[getter]
    fn step(&self) -> Option<f64> {
        self.number().map(|(_, _, step)| step)
    }

    /// Option key → translated text, in the order of the WOLF data.
    #[getter]
    fn options<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyDict>>> {
        let (EntityKind::Enum {
            options: Options(options),
        }
        | EntityKind::Select {
            options: Options(options),
        }) = &self.described.kind
        else {
            return Ok(None);
        };
        let dict = PyDict::new(py);
        for (key, text) in options {
            dict.set_item(key, text)?;
        }
        Ok(Some(dict))
    }

    /// `config`, `diagnostic` or `None`.
    #[getter]
    fn entity_category(&self) -> Option<&'static str> {
        self.described.category.map(|c| match c {
            Category::Config => "config",
            Category::Diagnostic => "diagnostic",
        })
    }

    #[getter]
    fn enabled_by_default(&self) -> bool {
        self.described.enabled_by_default
    }

    #[getter]
    fn writable(&self) -> bool {
        self.described.rule != Rule::ReadOnly
    }

    /// Service number (`snr`) to send with reads, if the value has one.
    #[getter]
    fn read_service(&self) -> Option<u16> {
        self.described.read_service
    }

    /// Service number (`snr`) to send with writes, if the value has one.
    #[getter]
    fn write_service(&self) -> Option<u16> {
        self.described.write_service
    }

    /// Info numbers in the order the decoder expects their bytes.
    #[getter]
    fn telegrams(&self) -> Vec<u16> {
        self.described.telegrams.clone()
    }

    /// Decodes the big-endian bytes of the telegrams into the Home Assistant state; `None` if
    /// the device reports no value. Numbers are `decimal.Decimal`, on/off values `bool`, option
    /// lists the option key (`int`), dates, times and programs `str`.
    fn decode(&self, py: Python<'_>, raw: &[u8]) -> PyResult<Option<Py<PyAny>>> {
        let value = self
            .described
            .converter
            .decode(raw)
            .map_err(|e| ConvertError::new_err(e.to_string()))?;
        value
            .map(|v| to_state(py, &self.described.kind, v))
            .transpose()
    }

    /// Validates a write against the WOLF data and returns the `(info number, word)` pairs to
    /// send with [`Entity.write_service`]. Accepts numbers, option keys or texts, and
    /// `on`/`off`.
    fn encode(&self, payload: &str) -> PyResult<Vec<(u16, u16)>> {
        let target = Target {
            bus_address: 0,
            service: self.described.write_service,
            telegrams: self.described.telegrams.clone(),
            converter: self.described.converter.clone(),
            rule: self.described.rule.clone(),
        };
        let entries = target
            .encode(payload)
            .map_err(|e| CommandError::new_err(e.to_string()))?;
        Ok(entries
            .into_iter()
            .filter_map(|e| match e {
                RequestEntry::Write {
                    infonumber, value, ..
                } => Some((infonumber, value)),
                RequestEntry::Read { .. } => None,
            })
            .collect())
    }

    fn __repr__(&self) -> String {
        format!(
            "Entity(platform={:?}, name={:?})",
            self.platform(),
            self.described.name
        )
    }
}

impl Entity {
    fn number(&self) -> Option<(f64, f64, f64)> {
        match self.described.kind {
            EntityKind::Number { min, max, step, .. } => Some((min, max, step)),
            _ => None,
        }
    }
}

fn to_python(py: Python<'_>, value: Value) -> PyResult<Py<PyAny>> {
    Ok(match value {
        Value::Number(n) => n.normalize().into_pyobject(py)?.into_any().unbind(),
        Value::Bool(b) => PyBool::new(py, b).to_owned().into_any().unbind(),
        Value::Text(t) => t.into_pyobject(py)?.into_any().unbind(),
    })
}

/// The value as the entity's platform expects it.
fn to_state(py: Python<'_>, kind: &EntityKind, value: Value) -> PyResult<Py<PyAny>> {
    use rust_decimal::prelude::ToPrimitive;
    match (kind, value) {
        (EntityKind::BinarySensor | EntityKind::Switch, Value::Number(n)) => {
            Ok(PyBool::new(py, !n.is_zero()).to_owned().into_any().unbind())
        }
        // Option lists and numbers stored in a boolean telegram.
        (EntityKind::Enum { .. } | EntityKind::Select { .. }, Value::Bool(b)) => {
            Ok(i64::from(b).into_pyobject(py)?.into_any().unbind())
        }
        (EntityKind::Sensor { .. } | EntityKind::Number { .. }, Value::Bool(b)) => {
            to_python(py, Value::Number(u8::from(b).into()))
        }
        (EntityKind::Enum { .. } | EntityKind::Select { .. }, Value::Number(n))
            if n.fract().is_zero() =>
        {
            match n.to_i64() {
                Some(key) => Ok(key.into_pyobject(py)?.into_any().unbind()),
                None => to_python(py, Value::Number(n)),
            }
        }
        (_, value) => to_python(py, value),
    }
}
