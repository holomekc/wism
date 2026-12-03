//! Connection to a WOLF ISM7 / WOLF Link gateway.
//!
//! A [`session::Session`] owns one connection and enforces the rules the official client
//! follows: exactly one request in flight, keep-alive after 30 s of silence, connection
//! considered dead after 240 s without any frame, and a clean shutdown that removes push
//! subscriptions before closing.

pub mod backoff;
pub mod codec;
pub mod plan;
pub mod session;
pub mod tls;
