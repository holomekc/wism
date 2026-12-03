//! Python bindings of the wism core, for the Home Assistant integration.
//!
//! The bindings are thin: every decision (what a parameter looks like in Home Assistant, how
//! raw telegrams decode, which writes are allowed, when to reconnect) is made by the Rust
//! crates, so the MQTT bridge and the integration behave the same.

mod catalog;
mod errors;
mod gateway;
mod installation;
mod kind;
mod testing;
mod tls;

use pyo3::prelude::*;

#[pymodule]
fn _core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    m.add_class::<catalog::Catalog>()?;
    m.add_class::<catalog::Parameter>()?;
    m.add_class::<gateway::Gateway>()?;
    m.add_class::<gateway::GatewayInfo>()?;
    m.add_class::<gateway::ChangeStream>()?;
    m.add_class::<installation::Installation>()?;
    m.add_class::<installation::Device>()?;
    m.add_class::<installation::Entity>()?;
    m.add_class::<installation::Change>()?;
    // Only for wism.testing; not in __all__.
    m.add_class::<testing::FakeGateway>()?;
    m.add_function(wrap_pyfunction!(tls::load_identity, m)?)?;
    m.add_function(wrap_pyfunction!(tls::default_client_cert, m)?)?;
    m.add_function(wrap_pyfunction!(tls::openssl_version, m)?)?;
    m.add_function(wrap_pyfunction!(tls::handshake, m)?)?;
    errors::add_defaults(py)?;
    m.add("WismError", py.get_type::<errors::WismError>())?;
    m.add("CatalogError", py.get_type::<errors::CatalogError>())?;
    m.add("ConvertError", py.get_type::<errors::ConvertError>())?;
    m.add("CommandError", py.get_type::<errors::CommandError>())?;
    m.add("TlsError", py.get_type::<errors::TlsError>())?;
    m.add(
        "GatewayUnreachable",
        py.get_type::<errors::GatewayUnreachable>(),
    )?;
    m.add("LogonRefused", py.get_type::<errors::LogonRefused>())?;
    m.add("GatewayError", py.get_type::<errors::GatewayError>())?;
    m.add(
        "__all__",
        [
            "Catalog",
            "Parameter",
            "Gateway",
            "GatewayInfo",
            "ChangeStream",
            "Installation",
            "Device",
            "Entity",
            "Change",
            "load_identity",
            "default_client_cert",
            "openssl_version",
            "handshake",
            "WismError",
            "CatalogError",
            "ConvertError",
            "CommandError",
            "TlsError",
            "GatewayUnreachable",
            "LogonRefused",
            "GatewayError",
        ],
    )?;
    Ok(())
}
