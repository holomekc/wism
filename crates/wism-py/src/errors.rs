//! Python exceptions. All derive from `wism.WismError`.

use pyo3::create_exception;
use pyo3::exceptions::PyException;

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
