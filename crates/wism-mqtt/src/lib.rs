//! MQTT side of wism: topic schema, Home Assistant discovery, the session sink and command
//! parsing.
//!
//! See `docs/mqtt.md` for the schema.

pub mod client;
pub mod discovery;
pub mod inventory;
pub mod sink;
pub mod topics;
