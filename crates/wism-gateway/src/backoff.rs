//! Reconnect policy.

use std::time::Duration;

use wism_proto::logon::LogonState;

/// How the last connection attempt ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// TCP or TLS failed, or the gateway did not answer.
    ConnectFailed,
    LogonRefused(LogonState),
    /// Logged on; the session ended (connection lost, protocol error, shutdown) after `lasted`.
    SessionEnded {
        lasted: Duration,
    },
}

#[derive(Debug, Clone)]
pub struct Backoff {
    initial: Duration,
    max: Duration,
    /// Minimum wait when the gateway is busy (another client) or scanning the bus.
    busy: Duration,
    invalid_credentials: Duration,
    /// A session that lasted this long proves the setup works and resets the delay.
    healthy_session: Duration,
    failures: u32,
}

impl Default for Backoff {
    fn default() -> Self {
        Self {
            initial: Duration::from_secs(30),
            max: Duration::from_secs(600),
            busy: Duration::from_secs(300),
            invalid_credentials: Duration::from_secs(3600),
            healthy_session: Duration::from_secs(300),
            failures: 0,
        }
    }
}

impl Backoff {
    /// The same delay after every outcome; for tests against fake gateways.
    pub fn uniform(delay: Duration) -> Self {
        Self {
            initial: delay,
            max: delay,
            busy: delay,
            invalid_credentials: delay,
            healthy_session: Duration::ZERO,
            failures: 0,
        }
    }

    /// Delay before the next attempt.
    #[expect(clippy::needless_pass_by_value, reason = "an outcome is reported once")]
    pub fn next(&mut self, outcome: Outcome) -> Duration {
        match outcome {
            Outcome::SessionEnded { lasted } if lasted >= self.healthy_session => {
                self.failures = 0;
                self.failure_delay()
            }
            Outcome::LogonRefused(LogonState::InvalidCredentials) => self.invalid_credentials,
            Outcome::LogonRefused(LogonState::Busy | LogonState::Pending) => {
                self.failure_delay().max(self.busy)
            }
            _ => self.failure_delay(),
        }
    }

    fn failure_delay(&mut self) -> Duration {
        let factor = 1u32.checked_shl(self.failures).unwrap_or(u32::MAX);
        self.failures = self.failures.saturating_add(1);
        self.initial.saturating_mul(factor).min(self.max)
    }
}
