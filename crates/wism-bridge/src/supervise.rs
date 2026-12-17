//! Keeps a gateway session running: connect, serve, wait, reconnect.

use std::future::Future;
use std::time::Duration;

use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use tracing::{info, warn};
use wism_gateway::backoff::Outcome;
use wism_proto::logon::LogonState;

use crate::guard::HostLease;
use crate::sampling::Sampling;
use crate::serve::{End, Gateway, Input, Served, SessionEvent, Sink, WriteError, report, serve};

/// Opens a gateway session and detects what to serve.
///
/// Connecting is not cancelled on shutdown, because dropping a session mid-request can lock
/// the gateway; a connector may watch `shutdown` to stop early and close cleanly itself.
pub trait Connector: Send {
    type Gateway: Gateway;
    fn connect(
        &mut self,
        shutdown: watch::Receiver<bool>,
    ) -> impl Future<Output = Result<(Self::Gateway, Served), ConnectError>> + Send;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConnectError {
    /// TCP or the first answer failed.
    #[error("gateway unreachable: {0}")]
    Unreachable(String),
    /// The TLS handshake failed or the gateway's certificate is not trusted.
    #[error("TLS with the gateway failed: {0}")]
    Tls(String),
    #[error("gateway refused logon: {0:?}")]
    LogonRefused(LogonState),
    /// Logged on, but reading the configuration or detecting the devices failed.
    #[error("{0}")]
    Failed(String),
}

impl ConnectError {
    /// How the attempt counts for the reconnect delay.
    pub fn outcome(&self) -> Outcome {
        match self {
            Self::LogonRefused(state) => Outcome::LogonRefused(state.clone()),
            Self::Unreachable(_) | Self::Tls(_) | Self::Failed(_) => Outcome::ConnectFailed,
        }
    }
}

/// Runs until `shutdown` turns true. Commands that arrive while no session serves them are
/// refused ([`WriteError::Offline`]), so a command is never written late.
///
/// The lease keeps other connections to the gateway out and carries the reconnect delay: a
/// delay left over from an earlier run is waited out before the first attempt.
pub async fn supervise<C: Connector, S: Sink>(
    mut connector: C,
    sink: &S,
    inputs: &mut mpsc::Receiver<Input>,
    shutdown: &mut watch::Receiver<bool>,
    sampling: Sampling,
    mut lease: HostLease,
) {
    let pending = lease.wait_time();
    if !pending.is_zero() {
        info!(delay = ?pending, "waiting before connecting");
        if !wait(pending, sink, inputs, shutdown).await {
            return;
        }
    }
    loop {
        if *shutdown.borrow() {
            return;
        }
        let (outcome, failure) = match connector.connect(shutdown.clone()).await {
            Ok((gateway, _)) if *shutdown.borrow() => {
                gateway.close().await;
                return;
            }
            Ok((gateway, served)) => {
                let started = Instant::now();
                match serve(gateway, served, sink, inputs, shutdown, &sampling).await {
                    End::Shutdown => return,
                    end => {
                        warn!(?end, "gateway session ended");
                        let lasted = started.elapsed();
                        (Outcome::SessionEnded { lasted }, None)
                    }
                }
            }
            // Stopped by the shutdown (e.g. detection interrupted): a clean stop, not a
            // failed attempt, so it leaves no reconnect delay in the guard.
            Err(_) if *shutdown.borrow() => return,
            Err(e) => {
                warn!(error = %e, "connecting to the gateway failed");
                (e.outcome(), Some(e))
            }
        };
        let delay = lease.record(outcome);
        info!(?delay, "reconnecting later");
        if let Some(error) = failure {
            let retry_in = delay;
            sink.emit(SessionEvent::ConnectFailed { error, retry_in })
                .await;
        }
        if !wait(delay, sink, inputs, shutdown).await {
            return;
        }
    }
}

/// Waits `delay`, refusing commands meanwhile. `false`: stop (shutdown or no more inputs).
async fn wait<S: Sink>(
    delay: Duration,
    sink: &S,
    inputs: &mut mpsc::Receiver<Input>,
    shutdown: &mut watch::Receiver<bool>,
) -> bool {
    let wake = tokio::time::sleep(delay);
    tokio::pin!(wake);
    loop {
        tokio::select! {
            () = stopped(shutdown) => return false,
            () = &mut wake => return true,
            input = inputs.recv() => match input {
                Some(Input::Command(mut command)) => {
                    report(sink, &command, WriteError::Offline).await;
                    command.answer(Err(WriteError::Offline));
                }
                // Nothing to announce while offline.
                Some(Input::Resync) => {}
                None => return false,
            },
        }
    }
}

/// Resolves once shutdown is requested (or its sender is gone).
async fn stopped(shutdown: &mut watch::Receiver<bool>) {
    let _ = shutdown.wait_for(|stop| *stop).await;
}
