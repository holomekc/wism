//! How an entity kind reads in Home Assistant terms; shared by `Parameter` and `Entity`.

use pyo3::prelude::*;
use pyo3::types::PyDict;
use wism_bridge::entities::{Category, EntityKind, Options};

pub(crate) fn unit(kind: &EntityKind) -> Option<&str> {
    match kind {
        EntityKind::Sensor { unit, .. } | EntityKind::Number { unit, .. } => unit.as_deref(),
        _ => None,
    }
}

/// The platform's device class; `enum` for read-only option lists.
pub(crate) fn device_class(kind: &EntityKind) -> Option<&str> {
    match kind {
        EntityKind::Sensor { device_class, .. } | EntityKind::Number { device_class, .. } => {
            device_class.as_deref()
        }
        EntityKind::Enum { .. } => Some("enum"),
        _ => None,
    }
}

pub(crate) fn state_class(kind: &EntityKind) -> Option<&str> {
    match kind {
        EntityKind::Sensor { state_class, .. } => state_class.as_deref(),
        _ => None,
    }
}

/// Digits after the decimal point to show (`suggested_display_precision`).
pub(crate) fn display_precision(kind: &EntityKind) -> Option<u32> {
    match kind {
        EntityKind::Sensor { decimals, .. } | EntityKind::Number { decimals, .. } => *decimals,
        _ => None,
    }
}

/// `(min, max, step)` of numbers.
pub(crate) fn number(kind: &EntityKind) -> Option<(f64, f64, f64)> {
    match kind {
        EntityKind::Number { min, max, step, .. } => Some((*min, *max, *step)),
        _ => None,
    }
}

/// Option key → translated text, in the order of the WOLF data.
pub(crate) fn options<'py>(
    py: Python<'py>,
    kind: &EntityKind,
) -> PyResult<Option<Bound<'py, PyDict>>> {
    let (EntityKind::Enum {
        options: Options(options),
    }
    | EntityKind::Select {
        options: Options(options),
    }) = kind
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
pub(crate) fn category(category: Option<Category>) -> Option<&'static str> {
    category.map(|c| match c {
        Category::Config => "config",
        Category::Diagnostic => "diagnostic",
    })
}
