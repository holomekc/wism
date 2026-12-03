//! Python bindings of the wism core, for the Home Assistant integration.
//!
//! The bindings are thin: every decision (what a parameter looks like in Home Assistant, how
//! raw telegrams decode, which writes are allowed) is made by the Rust crates, so the MQTT
//! bridge and the integration behave the same.

mod catalog;
mod errors;
mod tls;

use pyo3::prelude::*;

#[pymodule]
fn _core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    m.add_class::<catalog::Catalog>()?;
    m.add_class::<catalog::Entity>()?;
    m.add_function(wrap_pyfunction!(tls::load_identity, m)?)?;
    m.add_function(wrap_pyfunction!(tls::default_client_cert, m)?)?;
    m.add_function(wrap_pyfunction!(tls::openssl_version, m)?)?;
    m.add_function(wrap_pyfunction!(tls::handshake, m)?)?;
    m.add("WismError", py.get_type::<errors::WismError>())?;
    m.add("CatalogError", py.get_type::<errors::CatalogError>())?;
    m.add("ConvertError", py.get_type::<errors::ConvertError>())?;
    m.add("CommandError", py.get_type::<errors::CommandError>())?;
    m.add("TlsError", py.get_type::<errors::TlsError>())?;
    m.add(
        "__all__",
        [
            "Catalog",
            "Entity",
            "load_identity",
            "default_client_cert",
            "openssl_version",
            "handshake",
            "WismError",
            "CatalogError",
            "ConvertError",
            "CommandError",
            "TlsError",
        ],
    )?;
    Ok(())
}
