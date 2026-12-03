//! Keeps a gateway session running: connect, serve, wait, reconnect.

use std::future::Future;
use std::time::Duration;

use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use tracing::{info, warn};
use wism_gateway::backoff::{Backoff, Outcome};
use wism_mqtt::client::Incoming;
use wism_mqtt::topics::Topics;
use wism_proto::logon::LogonState;

use crate::serve::{End, Gateway, Publisher, Served, refuse, serve};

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
    /// TCP, TLS or the first answer failed.
    #[error("gateway unreachable: {0}")]
    Unreachable(String),
    #[error("gateway refused logon: {0:?}")]
    LogonRefused(LogonState),
    /// Logged on, but reading the configuration or detecting the devices failed.
    #[error("{0}")]
    Failed(String),
}

impl ConnectError {
    fn outcome(&self) -> Outcome {
        match self {
            Self::LogonRefused(state) => Outcome::LogonRefused(state.clone()),
            Self::Unreachable(_) | Self::Failed(_) => Outcome::ConnectFailed,
        }
    }
}

/// Runs until `shutdown` turns true. Commands that arrive while no session serves them are
/// refused, so a command is never written late.
pub async fn supervise<C: Connector, P: Publisher>(
    mut connector: C,
    mqtt: &P,
    topics: &Topics,
    commands: &mut mpsc::Receiver<Incoming>,
    shutdown: &mut watch::Receiver<bool>,
    poll_interval: Duration,
    mut backoff: Backoff,
) {
    loop {
        if *shutdown.borrow() {
            return;
        }
        let outcome = match connector.connect(shutdown.clone()).await {
            Ok((gateway, _)) if *shutdown.borrow() => {
                gateway.close().await;
                return;
            }
            Ok((gateway, served)) => {
                let started = Instant::now();
                match serve(
                    gateway,
                    served,
                    mqtt,
                    topics,
                    commands,
                    shutdown,
                    poll_interval,
                )
                .await
                {
                    End::Shutdown => return,
                    end => {
                        warn!(?end, "gateway session ended");
                        Outcome::SessionEnded {
                            lasted: started.elapsed(),
                        }
                    }
                }
            }
            Err(e) => {
                warn!(error = %e, "connecting to the gateway failed");
                e.outcome()
            }
        };
        let delay = backoff.next(outcome);
        info!(?delay, "reconnecting later");
        let wake = tokio::time::sleep(delay);
        tokio::pin!(wake);
        loop {
            tokio::select! {
                _ = stopped(shutdown) => return,
                _ = &mut wake => break,
                incoming = commands.recv() => match incoming {
                    Some(incoming) => refuse_offline(mqtt, topics, incoming).await,
                    None => return,
                },
            }
        }
    }
}

/// Resolves once shutdown is requested (or its sender is gone).
async fn stopped(shutdown: &mut watch::Receiver<bool>) {
    let _ = shutdown.wait_for(|stop| *stop).await;
}

async fn refuse_offline<P: Publisher>(mqtt: &P, topics: &Topics, incoming: Incoming) {
    if let Incoming::Command {
        device,
        key,
        payload,
    } = incoming
    {
        refuse(mqtt, topics, &device, &key, &payload, "gateway offline").await;
    }
}
