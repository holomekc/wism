//! The WOLF catalog and how its parameters appear in Home Assistant.

use std::path::PathBuf;
use std::sync::Arc;

use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict};
use wism_bridge::command::{Rule, Target};
use wism_bridge::entities::{Access, Described, describe};
use wism_bridge::values::State;
use wism_model::catalog::Languages;
use wism_proto::bundle::RequestEntry;

use crate::errors::{CatalogError, CommandError, ConvertError};
use crate::kind;

/// The WOLF data set generated from the official client (`wism-datagen`).
#[pyclass(frozen, module = "wism")]
#[derive(Debug)]
pub struct Catalog {
    pub(crate) inner: Arc<wism_model::catalog::Catalog>,
}

/// `languages=None`: every language; otherwise the first of them the catalog has.
fn with_languages<T>(languages: Option<&[String]>, load: impl FnOnce(Languages<'_>) -> T) -> T {
    let preferred: Vec<&str> = languages
        .unwrap_or_default()
        .iter()
        .map(String::as_str)
        .collect();
    load(if languages.is_some() {
        Languages::Preferred(&preferred)
    } else {
        Languages::All
    })
}

fn catalog(
    result: Result<wism_model::catalog::Catalog, impl std::fmt::Display>,
) -> PyResult<Catalog> {
    let inner = result.map_err(|e| CatalogError::new_err(e.to_string()))?;
    Ok(Catalog {
        inner: Arc::new(inner),
    })
}

#[pymethods]
impl Catalog {
    /// Loads a catalog from JSON, with every language or only the first of `languages` it has.
    #[staticmethod]
    #[pyo3(signature = (json, *, languages = None))]
    #[expect(clippy::needless_pass_by_value, reason = "pyo3 extracts the argument")]
    fn from_json(py: Python<'_>, json: &str, languages: Option<Vec<String>>) -> PyResult<Self> {
        catalog(py.detach(|| {
            with_languages(languages.as_deref(), |languages| {
                wism_model::catalog::Catalog::from_json_with(json, languages)
            })
        }))
    }

    /// Reads and indexes a catalog file, see `from_json`. Blocking: call it in an executor.
    #[staticmethod]
    #[pyo3(signature = (path, *, languages = None))]
    #[expect(clippy::needless_pass_by_value, reason = "pyo3 extracts the argument")]
    fn load(py: Python<'_>, path: PathBuf, languages: Option<Vec<String>>) -> PyResult<Self> {
        let file = std::fs::File::open(path)?;
        catalog(py.detach(|| {
            with_languages(languages.as_deref(), |languages| {
                wism_model::catalog::Catalog::from_reader(std::io::BufReader::new(file), languages)
            })
        }))
    }

    /// The catalog built into wism, generated from the official WOLF client (see
    /// `data/README.md`), see `from_json`. Blocking: call it in an executor.
    #[staticmethod]
    #[pyo3(signature = (*, languages = None))]
    #[expect(clippy::needless_pass_by_value, reason = "pyo3 extracts the argument")]
    fn default(py: Python<'_>, languages: Option<Vec<String>>) -> PyResult<Self> {
        catalog(py.detach(|| with_languages(languages.as_deref(), wism_data::catalog_with)))
    }

    /// Where the data comes from, e.g. `WOLF Smartset 4.0.7`.
    #[getter]
    fn source(&self) -> &str {
        self.inner.source()
    }

    /// Languages (ISO 639-1) with translations, plus German; also those not loaded.
    #[getter]
    fn languages(&self) -> Vec<&str> {
        self.inner.languages()
    }

    /// The one language loaded (`languages=`); `None` if all are.
    #[getter]
    fn language(&self) -> Option<&str> {
        self.inner.language()
    }

    /// Translation of a German catalog text; falls back to German, also for languages that
    /// are not loaded.
    fn translate(&self, german: &str, language: &str) -> String {
        self.inner.translate(german, language).to_owned()
    }

    /// How a parameter appears in Home Assistant; `None` if the official client hides it or
    /// wism cannot decode it.
    #[pyo3(signature = (ptid, *, writable = false, expert = false, language = "de"))]
    fn describe(
        &self,
        ptid: u32,
        writable: bool,
        expert: bool,
        language: &str,
    ) -> Option<Parameter> {
        let access = Access { writable, expert };
        describe(&self.inner, ptid, access, language).map(|described| Parameter { described })
    }
}

/// A WOLF parameter as a Home Assistant entity would show it, with its decoder and write rules
/// (a building block; the integration uses `Gateway.detect`).
#[pyclass(frozen, module = "wism")]
#[derive(Debug)]
pub struct Parameter {
    described: Described,
}

#[pymethods]
impl Parameter {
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
        kind::unit(&self.described.kind)
    }

    #[getter]
    fn device_class(&self) -> Option<&str> {
        kind::device_class(&self.described.kind)
    }

    #[getter]
    fn state_class(&self) -> Option<&str> {
        kind::state_class(&self.described.kind)
    }

    /// Digits after the decimal point to show (`suggested_display_precision`).
    #[getter]
    fn display_precision(&self) -> Option<u32> {
        kind::display_precision(&self.described.kind)
    }

    #[getter]
    fn min(&self) -> Option<f64> {
        kind::number(&self.described.kind).map(|(min, _, _)| min)
    }

    #[getter]
    fn max(&self) -> Option<f64> {
        kind::number(&self.described.kind).map(|(_, max, _)| max)
    }

    #[getter]
    fn step(&self) -> Option<f64> {
        kind::number(&self.described.kind).map(|(_, _, step)| step)
    }

    /// Option key → translated text, in the order of the WOLF data.
    #[getter]
    fn options<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyDict>>> {
        kind::options(py, &self.described.kind)
    }

    /// `config`, `diagnostic` or `None`.
    #[getter]
    fn entity_category(&self) -> Option<&'static str> {
        kind::category(self.described.category)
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
            .map(|v| to_python(py, State::of(self.described.kind.state_kind(), v)))
            .transpose()
    }

    /// Validates a write against the WOLF data and returns the `(info number, word)` pairs to
    /// send with [`Parameter.write_service`]. Accepts numbers, option keys or texts, and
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
            "Parameter(platform={:?}, name={:?})",
            self.platform(),
            self.described.name
        )
    }
}

/// A state as the Python object Home Assistant expects.
pub(crate) fn to_python(py: Python<'_>, state: State) -> PyResult<Py<PyAny>> {
    Ok(match state {
        State::Number(n) => n.into_pyobject(py)?.into_any().unbind(),
        State::Bool(b) => PyBool::new(py, b).to_owned().into_any().unbind(),
        State::Key(k) => k.into_pyobject(py)?.into_any().unbind(),
        State::Text(t) => t.into_pyobject(py)?.into_any().unbind(),
    })
}
