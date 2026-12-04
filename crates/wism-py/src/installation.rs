//! What detection found, and state changes, as Python objects.

use std::sync::Arc;

use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyDict, PyTuple};
use wism_bridge::entities;
use wism_bridge::serve::Served;
use wism_bridge::values::{self, State};

use crate::catalog::to_python;
use crate::kind;

/// The detected installation: devices and their entities, as served by `Gateway.start`.
#[pyclass(frozen, module = "wism")]
pub struct Installation {
    pub(crate) served: Arc<Served>,
    /// The gateway (`Gateway` id) that detected it.
    pub(crate) gateway: u64,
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
    pub(crate) fn new(served: Arc<Served>, gateway: u64) -> Self {
        Self {
            served,
            gateway,
            devices: PyOnceLock::new(),
        }
    }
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
                .map(|d| Device::new(py, &d.device, &d.entities))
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
#[pyclass(frozen, module = "wism", get_all)]
#[derive(Debug)]
pub struct Device {
    /// Template and index, e.g. `cgb_2_1`; stable for the installation.
    slug: String,
    /// Translated name.
    name: String,
    /// Device template, e.g. `CGB-2`.
    model: String,
    sw_version: Option<String>,
    /// Slug of the device this one is hosted by; `None`: the gateway.
    via: Option<String>,
    entities: Py<PyTuple>,
}

impl Device {
    fn new(
        py: Python<'_>,
        device: &entities::Device,
        entities: &[entities::Entity],
    ) -> PyResult<Py<Self>> {
        let entities = entities
            .iter()
            .map(|e| Py::new(py, Entity(e.clone())))
            .collect::<PyResult<Vec<_>>>()?;
        Py::new(
            py,
            Self {
                slug: device.slug.clone(),
                name: device.name.clone(),
                model: device.model.clone(),
                sw_version: device.sw_version.clone(),
                via: device.via.clone(),
                entities: PyTuple::new(py, entities)?.unbind(),
            },
        )
    }
}

#[pymethods]
impl Device {
    fn __repr__(&self) -> String {
        format!("Device(slug={:?}, model={:?})", self.slug, self.model)
    }
}

/// A WOLF parameter served as a Home Assistant entity.
#[pyclass(frozen, module = "wism")]
#[derive(Debug)]
pub struct Entity(entities::Entity);

#[pymethods]
impl Entity {
    /// The parameter id: unique within its device, stable across catalog releases.
    #[getter]
    fn key(&self) -> &str {
        &self.0.key
    }

    /// `sensor`, `binary_sensor`, `number`, `select` or `switch`.
    #[getter]
    fn platform(&self) -> &'static str {
        self.0.kind.platform()
    }

    /// Translated name.
    #[getter]
    fn name(&self) -> &str {
        &self.0.name
    }

    #[getter]
    fn unit(&self) -> Option<&str> {
        kind::unit(&self.0.kind)
    }

    #[getter]
    fn device_class(&self) -> Option<&str> {
        kind::device_class(&self.0.kind)
    }

    #[getter]
    fn state_class(&self) -> Option<&str> {
        kind::state_class(&self.0.kind)
    }

    #[getter]
    fn min(&self) -> Option<f64> {
        kind::number(&self.0.kind).map(|(min, _, _)| min)
    }

    #[getter]
    fn max(&self) -> Option<f64> {
        kind::number(&self.0.kind).map(|(_, max, _)| max)
    }

    #[getter]
    fn step(&self) -> Option<f64> {
        kind::number(&self.0.kind).map(|(_, _, step)| step)
    }

    /// Option key → translated text, in display order.
    #[getter]
    fn options<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyDict>>> {
        kind::options(py, &self.0.kind)
    }

    /// `config`, `diagnostic` or `None`.
    #[getter]
    fn entity_category(&self) -> Option<&'static str> {
        kind::category(self.0.category)
    }

    /// False for installer parameters.
    #[getter]
    fn enabled_by_default(&self) -> bool {
        self.0.enabled_by_default
    }

    /// Digits after the decimal point to show.
    #[getter]
    fn display_precision(&self) -> Option<u32> {
        kind::display_precision(&self.0.kind)
    }

    /// How often the gateway samples the value by default: `fast`, `measured` or `slow`.
    /// `Gateway.start(overrides=...)` changes what is subscribed, not this.
    #[getter]
    fn sampling(&self) -> &'static str {
        self.0.sampling.as_str()
    }

    fn __repr__(&self) -> String {
        format!(
            "Entity(key={:?}, platform={:?}, name={:?})",
            self.0.key,
            self.0.kind.platform(),
            self.0.name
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
