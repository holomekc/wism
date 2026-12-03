//! Device detection and parameter selection, ported from the official WOLF client.

mod identify;
pub mod metadata;
pub mod template;
pub mod topology;
pub mod values;

pub use topology::{Topology, TopologyDevice};

pub use identify::{
    BusDevice, Candidate, ISM_BUS_ADDRESS, Identification, ModbusDevice, PreflightRead, Skipped,
    Source, SystemConfig, identify,
};
