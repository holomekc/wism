//! Reconnect policy. Gateways lock up when hammered with connections, so wism waits longer
//! after every failure, honours "busy" (another client is connected) and "pending" (bus
//! scan running), nearly stops on wrong credentials, and only forgets past failures after a
//! session that actually worked for a while.

use std::time::Duration;

use wism_gateway::backoff::{Backoff, Outcome};
use wism_proto::logon::LogonState;

const S: fn(u64) -> Duration = Duration::from_secs;

#[test]
fn grows_exponentially_up_to_a_cap() {
    let mut b = Backoff::default();
    let delays: Vec<_> = (0..8).map(|_| b.next(Outcome::ConnectFailed)).collect();
    assert_eq!(
        delays,
        vec![S(30), S(60), S(120), S(240), S(480), S(600), S(600), S(600)]
    );
}

#[test]
fn a_session_that_lasted_resets_the_delay() {
    let mut b = Backoff::default();
    b.next(Outcome::ConnectFailed);
    b.next(Outcome::ConnectFailed);
    assert_eq!(b.next(Outcome::SessionEnded { lasted: S(3600) }), S(30));
    assert_eq!(b.next(Outcome::ConnectFailed), S(60));
}

#[test]
fn a_short_session_counts_as_a_failure() {
    let mut b = Backoff::default();
    assert_eq!(b.next(Outcome::SessionEnded { lasted: S(20) }), S(30));
    assert_eq!(b.next(Outcome::SessionEnded { lasted: S(20) }), S(60));
}

#[test]
fn busy_and_pending_wait_at_least_a_few_minutes() {
    let mut b = Backoff::default();
    assert_eq!(b.next(Outcome::LogonRefused(LogonState::Busy)), S(300));
    assert_eq!(b.next(Outcome::LogonRefused(LogonState::Pending)), S(300));
    // and keep growing from there
    for _ in 0..3 {
        b.next(Outcome::ConnectFailed);
    }
    assert_eq!(b.next(Outcome::LogonRefused(LogonState::Busy)), S(600));
}

#[test]
fn wrong_credentials_retry_only_hourly() {
    let mut b = Backoff::default();
    assert_eq!(
        b.next(Outcome::LogonRefused(LogonState::InvalidCredentials)),
        S(3600)
    );
}

#[test]
fn other_logon_errors_are_failures() {
    let mut b = Backoff::default();
    assert_eq!(b.next(Outcome::LogonRefused(LogonState::Error)), S(30));
    assert_eq!(
        b.next(Outcome::LogonRefused(LogonState::Other("x".into()))),
        S(60)
    );
}

#[test]
fn a_uniform_policy_waits_the_same_after_everything() {
    let d = Duration::from_millis(50);
    let mut b = Backoff::uniform(d);
    for outcome in [
        Outcome::ConnectFailed,
        Outcome::ConnectFailed,
        Outcome::LogonRefused(LogonState::Busy),
        Outcome::LogonRefused(LogonState::InvalidCredentials),
        Outcome::SessionEnded { lasted: S(1) },
    ] {
        assert_eq!(b.next(outcome), d);
    }
}
