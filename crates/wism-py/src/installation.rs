//! What detection found, and state changes, as Python objects.

use std::sync::{Arc, OnceLock};

use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyDict, PyTuple};
use wism_bridge::entities;
use wism_bridge::serve::Served;
use wism_bridge::translation::{self, Placeholders, Registry, Translation};
use wism_bridge::values::{self, State};
use wism_model::catalog::Catalog;

use crate::catalog::to_python;
use crate::kind;

/// The detected installation: devices and their entities, as served by `Gateway.start`.
#[pyclass(frozen, module = "wism")]
pub struct Installation {
    pub(crate) served: Arc<Served>,
    /// The gateway (`Gateway` id) that detected it.
    pub(crate) gateway: u64,
    /// The catalog it was detected with: the source of the translation keys.
    catalog: Arc<Catalog>,
    devices: PyOnceLock<Py<PyTuple>>,
}

impl std::fmt::Debug for Installation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Installation")
            .field("gateway", &self.gateway)
            .finish_non_exhaustive()
    }
}

impl Installation {
    pub(crate) fn new(served: Arc<Served>, gateway: u64, catalog: Arc<Catalog>) -> Self {
        Self {
            served,
            gateway,
            catalog,
            devices: PyOnceLock::new(),
        }
    }
}

/// The built-in translation keys of the Home Assistant integration; `None` if they do not
/// load (they are tested to load), then nothing has a key.
fn registry() -> Option<&'static Registry> {
    static REGISTRY: OnceLock<Option<Registry>> = OnceLock::new();
    REGISTRY
        .get_or_init(|| Registry::from_json(wism_data::TRANSLATION_KEYS).ok())
        .as_ref()
}

fn placeholders<'py>(py: Python<'py>, placeholders: &Placeholders) -> PyResult<Bound<'py, PyDict>> {
    let dict = PyDict::new(py);
    for (name, value) in placeholders {
        dict.set_item(name, value)?;
    }
    Ok(dict)
}

#[pymethods]
impl Installation {
    /// Detected devices, in the order of the official client.
    #[getter]
    fn devices<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
        let devices = self.devices.get_or_try_init(py, || {
            let devices = self
                .served
                .devices
                .iter()
                .map(|d| Device::new(py, &d.device, &d.entities, &self.catalog))
                .collect::<PyResult<Vec<_>>>()?;
            PyResult::Ok(PyTuple::new(py, devices)?.unbind())
        })?;
        Ok(devices.bind(py).clone())
    }

    fn __repr__(&self) -> String {
        format!("Installation(devices={})", self.served.devices.len())
    }
}

/// A WOLF device.
#[pyclass(frozen, module = "wism")]
#[derive(Debug)]
pub struct Device {
    /// Template and index, e.g. `cgb_2_1`; stable for the installation.
    #[pyo3(get)]
    slug: String,
    /// Translated name.
    #[pyo3(get)]
    name: String,
    /// Device template, e.g. `CGB-2`.
    #[pyo3(get)]
    model: String,
    #[pyo3(get)]
    sw_version: Option<String>,
    /// Slug of the device this one is hosted by; `None`: the gateway.
    #[pyo3(get)]
    via: Option<String>,
    #[pyo3(get)]
    entities: Py<PyTuple>,
    translation: Translation,
}

impl Device {
    fn new(
        py: Python<'_>,
        device: &entities::Device,
        entities: &[entities::Entity],
        catalog: &Catalog,
    ) -> PyResult<Py<Self>> {
        let entities = entities
            .iter()
            .map(|e| Py::new(py, Entity::new(e, catalog)))
            .collect::<PyResult<Vec<_>>>()?;
        let translation = registry()
            .map(|r| r.device_name(&device.german_name, device.name_index))
            .unwrap_or_default();
        Py::new(
            py,
            Self {
                slug: device.slug.clone(),
                name: device.name.clone(),
                model: device.model.clone(),
                sw_version: device.sw_version.clone(),
                via: device.via.clone(),
                entities: PyTuple::new(py, entities)?.unbind(),
                translation,
            },
        )
    }
}

#[pymethods]
impl Device {
    /// Key of the name in the Home Assistant integration's translation files; `None` if the
    /// name has none (it reads the same in every language).
    #[getter]
    fn translation_key(&self) -> Option<&str> {
        self.translation.key.as_deref()
    }

    /// Placeholders of the translated name: `index` for devices that share a name.
    #[getter]
    fn translation_placeholders<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        placeholders(py, &self.translation.placeholders)
    }

    fn __repr__(&self) -> String {
        format!("Device(slug={:?}, model={:?})", self.slug, self.model)
    }
}

/// A WOLF parameter served as a Home Assistant entity.
#[pyclass(frozen, module = "wism")]
#[derive(Debug)]
pub struct Entity {
    served: entities::Entity,
    translation: Translation,
    /// Option key → state key, in display order.
    state_keys: Option<Vec<(i64, String)>>,
}

impl Entity {
    fn new(entity: &entities::Entity, catalog: &Catalog) -> Self {
        let (translation, states) = registry()
            .map(|r| translation::entity(r, catalog, entity))
            .unwrap_or_default();
        Self {
            served: entity.clone(),
            translation,
            state_keys: states.map(|s| s.into_iter().map(|s| (s.value, s.key)).collect()),
        }
    }
}

#[pymethods]
impl Entity {
    /// Key of the name in the Home Assistant integration's translation files; `None` for
    /// parameters of a catalog other than the built-in one.
    #[getter]
    fn translation_key(&self) -> Option<&str> {
        self.translation.key.as_deref()
    }

    /// Placeholders of the translated name: `code`, the service code of installer
    /// parameters.
    #[getter]
    fn translation_placeholders<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        placeholders(py, &self.translation.placeholders)
    }

    /// Option key → state key, in display order: language-neutral (`[a-z0-9_]`), unique
    /// within the entity, translated as `entity.<platform>.<translation_key>.state.<key>`.
    #[getter]
    fn state_keys<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyDict>>> {
        let Some(states) = &self.state_keys else {
            return Ok(None);
        };
        let dict = PyDict::new(py);
        for (value, key) in states {
            dict.set_item(value, key)?;
        }
        Ok(Some(dict))
    }

    /// The parameter id: unique within its device, stable across catalog releases.
    #[getter]
    fn key(&self) -> &str {
        &self.served.key
    }

    /// `sensor`, `binary_sensor`, `number`, `select` or `switch`.
    #[getter]
    fn platform(&self) -> &'static str {
        self.served.kind.platform()
    }

    /// Translated name.
    #[getter]
    fn name(&self) -> &str {
        &self.served.name
    }

    #[getter]
    fn unit(&self) -> Option<&str> {
        kind::unit(&self.served.kind)
    }

    #[getter]
    fn device_class(&self) -> Option<&str> {
        kind::device_class(&self.served.kind)
    }

    #[getter]
    fn state_class(&self) -> Option<&str> {
        kind::state_class(&self.served.kind)
    }

    #[getter]
    fn min(&self) -> Option<f64> {
        kind::number(&self.served.kind).map(|(min, _, _)| min)
    }

    #[getter]
    fn max(&self) -> Option<f64> {
        kind::number(&self.served.kind).map(|(_, max, _)| max)
    }

    #[getter]
    fn step(&self) -> Option<f64> {
        kind::number(&self.served.kind).map(|(_, _, step)| step)
    }

    /// Option key → translated text, in display order.
    #[getter]
    fn options<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyDict>>> {
        kind::options(py, &self.served.kind)
    }

    /// `config`, `diagnostic` or `None`.
    #[getter]
    fn entity_category(&self) -> Option<&'static str> {
        kind::category(self.served.category)
    }

    /// False for installer parameters.
    #[getter]
    fn enabled_by_default(&self) -> bool {
        self.served.enabled_by_default
    }

    /// Digits after the decimal point to show.
    #[getter]
    fn display_precision(&self) -> Option<u32> {
        kind::display_precision(&self.served.kind)
    }

    /// How often the gateway samples the value by default: `fast`, `measured` or `slow`.
    /// `Gateway.start(overrides=...)` changes what is subscribed, not this.
    #[getter]
    fn sampling(&self) -> &'static str {
        self.served.sampling.as_str()
    }

    fn __repr__(&self) -> String {
        format!(
            "Entity(key={:?}, platform={:?}, name={:?})",
            self.served.key,
            self.served.kind.platform(),
            self.served.name
        )
    }
}

/// A new state of one entity.
#[pyclass(frozen, module = "wism")]
#[derive(Debug)]
pub struct Change(pub(crate) values::Change);

#[pymethods]
impl Change {
    /// Device slug.
    #[getter]
    fn device(&self) -> &str {
        &self.0.device
    }

    /// Entity key.
    #[getter]
    fn key(&self) -> &str {
        &self.0.key
    }

    /// `Decimal`, `int` (option key), `bool`, `str` or `None` (no value).
    #[getter]
    fn state(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        PyState(self.0.state.clone())
            .into_pyobject(py)
            .map(Bound::unbind)
    }

    fn __repr__(&self) -> String {
        format!(
            "Change(device={:?}, key={:?}, state={:?})",
            self.0.device, self.0.key, self.0.state
        )
    }
}

/// A state, or `None`, as a Python object.
pub(crate) struct PyState(pub Option<State>);

impl<'py> IntoPyObject<'py> for PyState {
    type Target = PyAny;
    type Output = Bound<'py, PyAny>;
    type Error = PyErr;

    fn into_pyobject(self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        match self.0 {
            Some(state) => Ok(to_python(py, state)?.into_bound(py)),
            None => Ok(py.None().into_bound(py)),
        }
    }
}
