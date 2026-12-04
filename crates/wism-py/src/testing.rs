//! `wism.testing`: a scripted fake gateway for tests of code that uses wism, such as the Home
//! Assistant integration.
//!
//! A `FakeGateway` registers itself under a host and port; `wism.Gateway.connect` to that
//! address then talks to the fake in memory (the real session, detection, serving and
//! supervision run against it), with its own per-host guard and short reconnect delays.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::Duration;

use pyo3::prelude::*;
use wism_bridge::guard::HostGuard;
use wism_bridge::testing::{self, Identity};
use wism_gateway::backoff::Backoff;
use wism_proto::logon::LogonState;
use wism_proto::system_config::BusDevice;

use crate::errors::Error;

/// Where `Gateway.connect` finds a fake.
#[derive(Clone)]
pub(crate) struct Route {
    pub fake: testing::FakeGateway,
    pub guard: Arc<HostGuard>,
}

static ROUTES: LazyLock<Mutex<HashMap<(String, u16), Route>>> = LazyLock::new(Mutex::default);
static NEXT_HOST: AtomicU64 = AtomicU64::new(1);

fn key(host: &str, port: u16) -> (String, u16) {
    (host.trim().trim_end_matches('.').to_ascii_lowercase(), port)
}

/// Fakes live under `.invalid` (RFC 6761), a name no real gateway can have, so a fake can
/// never stand in for a real gateway.
fn is_fake_host(host: &str) -> bool {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    host.len() > ".invalid".len() && host.ends_with(".invalid")
}

/// The fake registered for this address, if any.
pub(crate) fn route(host: &str, port: u16) -> Option<Route> {
    if !is_fake_host(host) {
        return None;
    }
    let routes = ROUTES.lock().unwrap_or_else(PoisonError::into_inner);
    routes.get(&key(host, port)).cloned()
}

/// A fake ISM7 / WOLF Link gateway. Values are raw 16-bit telegram words per bus address and
/// info number, as on the wire.
#[pyclass(frozen, module = "wism.testing")]
#[derive(Debug)]
pub struct FakeGateway {
    fake: testing::FakeGateway,
    host: String,
    port: u16,
}

#[pymethods]
impl FakeGateway {
    /// A gateway without bus devices. `host` defaults to a unique name; a later fake for the
    /// same address replaces this one.
    #[new]
    #[pyo3(signature = (*, password, host = None, port = 9092, serial_number = Some("FAKE00000001".to_owned()), mac_address = Some("02:00:00:00:00:01".to_owned()), gateway_type = "ISM7".to_owned(), firmware = "4.50".to_owned(), reconnect_delay = 0.05))]
    #[pyo3(
        text_signature = "(*, password, host=None, port=9092, serial_number='FAKE00000001', mac_address='02:00:00:00:00:01', gateway_type='ISM7', firmware='4.50', reconnect_delay=0.05)"
    )]
    #[allow(clippy::too_many_arguments)]
    fn new(
        password: &str,
        host: Option<String>,
        port: u16,
        serial_number: Option<String>,
        mac_address: Option<String>,
        gateway_type: String,
        firmware: String,
        reconnect_delay: f64,
    ) -> PyResult<Self> {
        let identity = Identity {
            gateway_type,
            serial_number,
            mac_address,
            software_version: firmware,
            ..Identity::default()
        };
        Self::register(
            testing::FakeGateway::new(password),
            identity,
            host,
            port,
            reconnect_delay,
        )
    }

    /// The reference installation of the research notes (CGB-2, BM-2, mixer module), which
    /// the built-in catalog detects as six devices.
    #[staticmethod]
    #[pyo3(signature = (*, password, host = None, port = 9092, serial_number = Some("FAKE00000001".to_owned()), mac_address = Some("02:00:00:00:00:01".to_owned()), gateway_type = "ISM7".to_owned(), firmware = "4.50".to_owned(), reconnect_delay = 0.05))]
    #[pyo3(
        text_signature = "(*, password, host=None, port=9092, serial_number='FAKE00000001', mac_address='02:00:00:00:00:01', gateway_type='ISM7', firmware='4.50', reconnect_delay=0.05)"
    )]
    #[allow(clippy::too_many_arguments)]
    fn reference(
        password: &str,
        host: Option<String>,
        port: u16,
        serial_number: Option<String>,
        mac_address: Option<String>,
        gateway_type: String,
        firmware: String,
        reconnect_delay: f64,
    ) -> PyResult<Self> {
        let identity = Identity {
            gateway_type,
            serial_number,
            mac_address,
            software_version: firmware,
            ..Identity::default()
        };
        Self::register(
            testing::FakeGateway::reference(password),
            identity,
            host,
            port,
            reconnect_delay,
        )
    }

    #[getter]
    fn host(&self) -> &str {
        &self.host
    }

    #[getter]
    fn port(&self) -> u16 {
        self.port
    }

    /// Adds a device to the system configuration (values as the gateway reports them).
    #[pyo3(signature = (*, bus_address, device_id, software_version, software_revision, config))]
    fn add_bus_device(
        &self,
        bus_address: u8,
        device_id: u8,
        software_version: u8,
        software_revision: u8,
        config: u16,
    ) {
        self.fake.add_bus_device(BusDevice {
            bus_address,
            software_version,
            software_revision,
            config,
            device_id,
        });
    }

    /// Removes a device from the system configuration; the next detection misses it.
    fn remove_bus_device(&self, bus_address: u8) {
        self.fake.remove_bus_device(bus_address);
    }

    /// Sets the raw word of a telegram (`None`: no value); subscribers get a push.
    fn set_value(&self, bus_address: u8, infonumber: u16, value: Option<u16>) {
        self.fake.set_value(bus_address, infonumber, value);
    }

    fn value(&self, bus_address: u8, infonumber: u16) -> Option<u16> {
        self.fake.value(bus_address, infonumber)
    }

    /// `(bus_address, infonumber)` pairs that open connections subscribed to.
    fn subscribed(&self) -> Vec<(u8, u16)> {
        self.fake.subscribed()
    }

    /// The sampling interval in seconds per subscribed `(bus_address, infonumber)`.
    fn sampling(&self) -> HashMap<(u8, u16), u16> {
        self.fake.sampling()
    }

    /// Writes received: dicts with `bus_address`, `infonumber`, `value`, `service`.
    fn writes(&self) -> Vec<HashMap<&'static str, Option<u16>>> {
        self.fake
            .writes()
            .into_iter()
            .map(|w| {
                HashMap::from([
                    ("bus_address", Some(u16::from(w.bus_address))),
                    ("infonumber", Some(w.infonumber)),
                    ("value", Some(w.value)),
                    ("service", w.service),
                ])
            })
            .collect()
    }

    /// Refuse logons with `reason` (as `LogonRefused.reason`: `busy`, `invalid_credentials`,
    /// `pending`, `error`, ...) until called with `None`.
    #[pyo3(signature = (reason))]
    fn refuse_logon(&self, reason: Option<&str>) {
        self.fake.refuse_logon(reason.map(|r| match r {
            "busy" => LogonState::Busy,
            "pending" => LogonState::Pending,
            "invalid_credentials" => LogonState::InvalidCredentials,
            "error" => LogonState::Error,
            other => LogonState::Other(other.to_owned()),
        }));
    }

    fn set_password(&self, password: &str) {
        self.fake.set_password(password);
    }

    /// New connections fail as if the gateway were not reachable.
    fn set_unreachable(&self, unreachable: bool) {
        self.fake.set_unreachable(unreachable);
    }

    /// Writes are answered with an error and not applied.
    fn reject_writes(&self, reject: bool) {
        self.fake.reject_writes(reject);
    }

    /// What the gateway reports about itself from the next logon on: the serial number in the
    /// logon answer, the LAN MAC address in the ISM configuration.
    #[pyo3(signature = (*, serial_number, mac_address))]
    fn set_identity(&self, serial_number: Option<String>, mac_address: Option<String>) {
        let mut identity = self.fake.identity();
        identity.serial_number = serial_number;
        identity.mac_address = mac_address;
        self.fake.set_identity(identity);
    }

    /// While paused, requests are received but not answered.
    fn pause(&self, paused: bool) {
        self.fake.pause(paused);
    }

    /// While held, push subscription requests are received but not answered: the session
    /// is still reading its first values.
    fn hold_subscriptions(&self, held: bool) {
        self.fake.hold_subscriptions(held);
    }

    /// Drops every open connection, as if the network failed.
    fn disconnect(&self) {
        self.fake.disconnect();
    }

    /// Counters: `connections`, `open`, `max_open`, `logons`, `subscriptions`,
    /// `clean_closes` (closed by the client after removing its subscriptions).
    fn stats(&self) -> HashMap<&'static str, usize> {
        let s = self.fake.stats();
        HashMap::from([
            ("connections", s.connections),
            ("open", s.open),
            ("max_open", s.max_open),
            ("logons", s.logons),
            ("subscriptions", s.subscriptions),
            ("clean_closes", s.clean_closes),
        ])
    }

    /// Stops answering at its address: `wism.Gateway.connect` goes to the network again.
    /// Open sessions are not affected (`disconnect` drops them). Idempotent; dropping the fake
    /// does the same.
    fn close(&self) {
        self.unregister();
    }

    fn __repr__(&self) -> String {
        format!("FakeGateway(host={:?}, port={})", self.host, self.port)
    }
}

impl Drop for FakeGateway {
    fn drop(&mut self) {
        self.unregister();
    }
}

impl FakeGateway {
    /// Removes the route to this fake, unless a later fake took over the address.
    fn unregister(&self) {
        let mut routes = ROUTES.lock().unwrap_or_else(PoisonError::into_inner);
        let key = key(&self.host, self.port);
        if routes
            .get(&key)
            .is_some_and(|route| route.fake.is(&self.fake))
        {
            routes.remove(&key);
        }
    }

    fn register(
        fake: testing::FakeGateway,
        identity: Identity,
        host: Option<String>,
        port: u16,
        reconnect_delay: f64,
    ) -> PyResult<Self> {
        let delay = Duration::try_from_secs_f64(reconnect_delay)
            .map_err(|_| Error::Value("reconnect_delay must be a non-negative number".into()))?;
        if let Some(host) = host.as_deref().filter(|h| !is_fake_host(h)) {
            return Err(Error::Value(format!(
                "a fake gateway's host must end in .invalid, not {host:?}"
            ))
            .into());
        }
        fake.set_identity(identity);
        let host = host.unwrap_or_else(|| {
            let n = NEXT_HOST.fetch_add(1, Ordering::Relaxed);
            format!("fake-gateway-{n}.invalid")
        });
        let route = Route {
            fake: fake.clone(),
            guard: Arc::new(HostGuard::new(Backoff::uniform(delay)).with_release_pause(delay)),
        };
        ROUTES
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key(&host, port), route);
        Ok(Self { fake, host, port })
    }
}
