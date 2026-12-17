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

/// Worker threads of the runtime that runs every gateway session of the process: the work is
/// I/O, so two are plenty, also on a Raspberry Pi.
const WORKER_THREADS: usize = 2;

#[pymodule]
#[expect(
    clippy::used_underscore_items,
    reason = "the name Python imports (`wism._core`)"
)]
fn _core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let mut runtime = tokio::runtime::Builder::new_multi_thread();
    runtime
        .worker_threads(WORKER_THREADS)
        .thread_name("wism-runtime")
        .enable_all();
    pyo3_async_runtimes::tokio::init(runtime);
    // Fails only if another extension of the process installed a `log` logger already.
    let _ = pyo3_log::try_init();
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    m.add_class::<catalog::Catalog>()?;
    m.add_class::<catalog::Parameter>()?;
    m.add_class::<gateway::Gateway>()?;
    m.add_class::<gateway::GatewayInfo>()?;
    m.add_class::<gateway::Connection>()?;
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
        ],
    )?;
    Ok(())
}
