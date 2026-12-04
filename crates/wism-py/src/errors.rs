//! Python exceptions, defined in `wism._errors`. All derive from `wism.WismError`.
//!
//! An [`Error`] becomes a lazy [`PyErr`]: only the arguments are kept, and Python builds the
//! exception when it is raised. So errors can be made on tokio workers without the GIL.

use std::time::Duration;

use pyo3::PyErr;
use pyo3::import_exception;

import_exception!(wism._errors, CatalogError);
import_exception!(wism._errors, ConvertError);
import_exception!(wism._errors, CommandError);
import_exception!(wism._errors, TlsError);
import_exception!(wism._errors, GatewayUnreachable);
import_exception!(wism._errors, LogonRefused);
import_exception!(wism._errors, GatewayError);
import_exception!(wism._errors, UsageError);
import_exception!(wism._errors, InvalidValueError);
import_exception!(wism._errors, InstallationChanged);

/// A failure of the gateway API, turned into the matching Python exception.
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
    /// Wrong use of the API (`UsageError`, a `RuntimeError`).
    Usage(String),
    /// A bad argument (`InvalidValueError`, a `ValueError`).
    Value(String),
    /// A reconnect detected other devices or parameters than `detect` did.
    InstallationChanged(String),
}

impl From<Error> for PyErr {
    fn from(error: Error) -> Self {
        let secs = |delay: Option<Duration>| delay.map(|d| d.as_secs_f64());
        match error {
            Error::Unreachable {
                message,
                retry_after,
            } => PyErr::new::<GatewayUnreachable, _>((message, secs(retry_after))),
            Error::Tls {
                message,
                retry_after,
            } => PyErr::new::<TlsError, _>((message, secs(retry_after))),
            Error::LogonRefused {
                reason,
                message,
                retry_after,
            } => PyErr::new::<LogonRefused, _>((message, secs(retry_after), reason)),
            Error::Command(message) => CommandError::new_err(message),
            Error::Gateway(message) => GatewayError::new_err(message),
            Error::Usage(message) => UsageError::new_err(message),
            Error::Value(message) => InvalidValueError::new_err(message),
            Error::InstallationChanged(message) => InstallationChanged::new_err(message),
        }
    }
}
