//! One connection per gateway at a time, and reconnect delays that outlive a session.
//!
//! A gateway accepts one LAN client, and unclean or too frequent connects can lock it until
//! the heating is power-cycled. Whoever connects to a gateway first takes a [`HostLease`]
//! from a [`HostGuard`]: a second lease for the same gateway waits until the first is dropped
//! (after its session was closed), and the reconnect delay recorded under one lease still
//! applies to the next. In Home Assistant this covers config entry reloads and a config flow
//! running next to a loaded entry.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};
use tokio::time::Instant;
use wism_gateway::backoff::{Backoff, Outcome};

/// Leases per gateway (`host:port`).
pub struct HostGuard {
    backoff: Backoff,
    hosts: Mutex<HashMap<String, Arc<AsyncMutex<Memory>>>>,
}

/// What is remembered about a gateway between leases.
struct Memory {
    backoff: Backoff,
    /// No connection attempt before this time.
    not_before: Option<Instant>,
}

/// The right to connect to one gateway. Dropping it lets the next lease for the gateway
/// proceed; drop it only after the session is closed.
pub struct HostLease {
    memory: OwnedMutexGuard<Memory>,
}

impl HostGuard {
    /// A guard whose gateways start with `backoff`.
    pub fn new(backoff: Backoff) -> Self {
        Self {
            backoff,
            hosts: Mutex::new(HashMap::new()),
        }
    }

    /// The guard of this process, with the default reconnect policy.
    pub fn global() -> &'static Self {
        static GLOBAL: OnceLock<HostGuard> = OnceLock::new();
        GLOBAL.get_or_init(|| Self::new(Backoff::default()))
    }

    /// Waits until no other lease for this gateway exists.
    pub async fn lease(&self, host: &str, port: u16) -> HostLease {
        HostLease {
            memory: self.memory(host, port).lock_owned().await,
        }
    }

    /// A lease if the gateway is free now; `None` while someone else holds one.
    pub fn try_lease(&self, host: &str, port: u16) -> Option<HostLease> {
        let memory = self.memory(host, port).try_lock_owned().ok()?;
        Some(HostLease { memory })
    }

    fn memory(&self, host: &str, port: u16) -> Arc<AsyncMutex<Memory>> {
        let key = format!("{}:{port}", host.trim().to_ascii_lowercase());
        let mut hosts = self.hosts.lock().unwrap_or_else(PoisonError::into_inner);
        hosts
            .entry(key)
            .or_insert_with(|| {
                Arc::new(AsyncMutex::new(Memory {
                    backoff: self.backoff.clone(),
                    not_before: None,
                }))
            })
            .clone()
    }
}

impl HostLease {
    /// How long to wait before the next connection attempt; zero: connect now.
    pub fn wait_time(&self) -> Duration {
        self.memory
            .not_before
            .map(|t| t.saturating_duration_since(Instant::now()))
            .unwrap_or(Duration::ZERO)
    }

    /// Records how an attempt ended; returns the delay before the next one, which is also
    /// what [`HostLease::wait_time`] counts down from.
    pub fn record(&mut self, outcome: Outcome) -> Duration {
        let delay = self.memory.backoff.next(outcome);
        self.memory.not_before = Some(Instant::now() + delay);
        delay
    }

    /// An attempt succeeded (its session is handed on, e.g. from a Home Assistant config flow
    /// to supervision): the next attempt need not wait. The failure count stays until a
    /// healthy session resets it.
    pub fn succeeded(&mut self) {
        self.memory.not_before = None;
    }
}
