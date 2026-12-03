//! The per-host guard: one connection per gateway at a time, and reconnect delays that outlive
//! a session (e.g. a Home Assistant config entry reload).

use std::time::Duration;

use wism_bridge::guard::HostGuard;
use wism_gateway::backoff::{Backoff, Outcome};
use wism_proto::logon::LogonState;

#[tokio::test(start_paused = true)]
async fn a_second_lease_for_the_same_gateway_waits_for_the_first() {
    let guard: &'static HostGuard = Box::leak(Box::new(HostGuard::new(Backoff::default())));
    let first = guard.lease("gateway.local", 9092).await;
    let second = tokio::spawn(guard.lease("gateway.local", 9092));
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert!(!second.is_finished(), "only one connection per gateway");
    drop(first);
    // after the pause that lets the gateway notice the close
    tokio::time::timeout(Duration::from_secs(3), second)
        .await
        .expect("the second lease follows once the first is gone")
        .unwrap();
}

#[tokio::test]
async fn gateways_are_told_apart_by_host_and_port() {
    let guard = HostGuard::new(Backoff::default());
    let _a = guard.lease("gateway.local", 9092).await;
    assert!(guard.try_lease("other.local", 9092).is_some());
    assert!(guard.try_lease("gateway.local", 9093).is_some());
    assert!(
        guard.try_lease("GATEWAY.local", 9092).is_none(),
        "host names ignore case"
    );
}

#[tokio::test(start_paused = true)]
async fn the_reconnect_delay_outlives_the_lease() {
    let guard = HostGuard::new(Backoff::default());
    let mut lease = guard.lease("gateway.local", 9092).await;
    assert_eq!(lease.wait_time(), Duration::ZERO);
    assert_eq!(
        lease.record(Outcome::ConnectFailed),
        Duration::from_secs(30)
    );
    drop(lease);

    tokio::time::sleep(Duration::from_secs(10)).await;
    let mut lease = guard.lease("gateway.local", 9092).await;
    assert_eq!(lease.wait_time(), Duration::from_secs(20));
    // the failures are remembered too
    assert_eq!(
        lease.record(Outcome::ConnectFailed),
        Duration::from_secs(60)
    );
    assert_eq!(
        lease.record(Outcome::LogonRefused(LogonState::InvalidCredentials)),
        Duration::from_secs(3600)
    );
    assert_eq!(lease.wait_time(), Duration::from_secs(3600));
}

#[tokio::test(start_paused = true)]
async fn the_process_wide_guard_is_shared() {
    let host = "the-process-wide-guard-is-shared.test";
    let lease = HostGuard::global().lease(host, 1).await;
    assert!(HostGuard::global().try_lease(host, 1).is_none());
    drop(lease);
    tokio::time::sleep(wism_bridge::guard::RELEASE_PAUSE).await;
    assert!(HostGuard::global().try_lease(host, 1).is_some());
}

#[tokio::test(start_paused = true)]
async fn a_successful_attempt_needs_no_wait_before_the_next_one() {
    let guard = HostGuard::new(Backoff::default());
    let mut lease = guard.lease("gateway.local", 9092).await;
    lease.record(Outcome::ConnectFailed);
    assert_eq!(lease.wait_time(), Duration::from_secs(30));
    lease.succeeded();
    assert_eq!(lease.wait_time(), Duration::ZERO);
    // only a healthy session resets the failures
    assert_eq!(
        lease.record(Outcome::ConnectFailed),
        Duration::from_secs(60)
    );
}

#[tokio::test(start_paused = true)]
async fn the_next_lease_waits_a_moment_after_a_release() {
    let guard: &'static HostGuard = Box::leak(Box::new(HostGuard::new(Backoff::default())));
    drop(guard.lease("gateway.local", 9092).await);
    assert!(
        guard.try_lease("gateway.local", 9092).is_none(),
        "not free right after a release"
    );
    let next = tokio::spawn(guard.lease("gateway.local", 9092));
    tokio::time::sleep(Duration::from_millis(1900)).await;
    assert!(
        !next.is_finished(),
        "the gateway gets time to see the close"
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(next.is_finished());
    drop(next.await.unwrap());
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(guard.try_lease("gateway.local", 9092).is_some());
}

#[tokio::test(start_paused = true)]
async fn the_pause_after_a_release_can_be_shortened() {
    let guard = HostGuard::new(Backoff::default()).with_release_pause(Duration::from_millis(10));
    drop(guard.lease("gateway.local", 9092).await);
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert!(guard.try_lease("gateway.local", 9092).is_some());
}
