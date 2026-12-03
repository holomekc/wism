//! Device detection and parameter selection, ported from the official WOLF client.

mod identify;
pub mod metadata;
pub mod template;

pub use identify::{
    BusDevice, Candidate, ISM_BUS_ADDRESS, Identification, ModbusDevice, PreflightRead, Skipped,
    Source, SystemConfig, identify,
};
