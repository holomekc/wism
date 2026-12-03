//! Python exceptions. All derive from `wism.WismError`.

use std::time::Duration;

use pyo3::create_exception;
use pyo3::exceptions::{PyException, PyRuntimeError, PyValueError};
use pyo3::prelude::*;

create_exception!(
    wism,
    WismError,
    PyException,
    "Base class of all wism errors."
);
create_exception!(
    wism,
    CatalogError,
    WismError,
    "The catalog cannot be loaded."
);
create_exception!(
    wism,
    ConvertError,
    WismError,
    "Raw telegram data cannot be decoded."
);
create_exception!(
    wism,
    CommandError,
    WismError,
    "A write is not allowed by the WOLF data."
);
create_exception!(
    wism,
    TlsError,
    WismError,
    "Connecting to the gateway or reading the client certificate failed."
);
create_exception!(
    wism,
    GatewayUnreachable,
    WismError,
    "The gateway cannot be reached (TCP, timeout, connection lost before logon)."
);
create_exception!(
    wism,
    LogonRefused,
    WismError,
    "The gateway refused the logon; `reason` is `invalid_credentials`, `busy`, `pending`, \
     `error` or what the gateway sent."
);
create_exception!(
    wism,
    GatewayError,
    WismError,
    "The gateway failed, rejected a request, is offline or starting, or the session is closed."
);

/// Default attribute values on the exception classes: every `WismError` has `retry_after`,
/// `LogonRefused` also `reason`.
pub fn add_defaults(py: Python<'_>) -> PyResult<()> {
    py.get_type::<WismError>()
        .setattr("retry_after", py.None())?;
    py.get_type::<LogonRefused>().setattr("reason", py.None())?;
    Ok(())
}

/// A failure of the gateway API, turned into the matching Python exception (with the GIL).
#[derive(Debug, Clone)]
pub enum Error {
    Unreachable {
        message: String,
        retry_after: Option<Duration>,
    },
    Tls {
        message: String,
        retry_after: Option<Duration>,
    },
    LogonRefused {
        reason: String,
        message: String,
        retry_after: Option<Duration>,
    },
    /// Validation: the write was not sent.
    Command(String),
    Gateway(String),
    /// Wrong use of the API.
    Usage(String),
    Value(String),
}

impl From<Error> for PyErr {
    fn from(error: Error) -> Self {
        let (err, retry_after, reason) = match error {
            Error::Unreachable {
                message,
                retry_after,
            } => (GatewayUnreachable::new_err(message), retry_after, None),
            Error::Tls {
                message,
                retry_after,
            } => (TlsError::new_err(message), retry_after, None),
            Error::LogonRefused {
                reason,
                message,
                retry_after,
            } => (LogonRefused::new_err(message), retry_after, Some(reason)),
            Error::Command(message) => (CommandError::new_err(message), None, None),
            Error::Gateway(message) => (GatewayError::new_err(message), None, None),
            Error::Usage(message) => (PyRuntimeError::new_err(message), None, None),
            Error::Value(message) => (PyValueError::new_err(message), None, None),
        };
        if retry_after.is_none() && reason.is_none() {
            return err;
        }
        Python::attach(|py| {
            let value = err.value(py);
            // Setting attributes on a fresh exception cannot fail; if it did, the exception
            // is still raised, only without the hint.
            if let Some(delay) = retry_after {
                let _ = value.setattr("retry_after", delay.as_secs_f64());
            }
            if let Some(reason) = reason {
                let _ = value.setattr("reason", reason);
            }
            err
        })
    }
}
