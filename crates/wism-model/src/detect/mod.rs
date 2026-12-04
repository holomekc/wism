//! Device detection and parameter selection, ported from the official WOLF client.
//!
//! The official client hard-codes how it recognises devices; the data files only describe
//! templates, parameters and views. Detection runs in three steps, each of which needs
//! answers from the gateway before the next one can run:
//!
//! 1. [`identify`] maps the system configuration to device templates (phase A) and lists the
//!    busconfig info numbers to read (phase B).
//! 2. [`build_topology`] builds the installation from those values (phase C): visible devices,
//!    virtual heating circuits and hot-water devices, configuration indices, BM0 master mode.
//!    It lists the preload parameters to read next.
//! 3. [`finish`] applies the preload values (phase D: firmware, cooling circuits) and selects
//!    the parameters of every device the way the official server does
//!    (`BusconfigWriter.CreateAllParameters`).
//!
//! ```no_run
//! # use wism_model::catalog::Catalog;
//! # use wism_model::detect::*;
//! # fn read(_: u8, _: &[u16]) -> Vec<u8> { vec![] }
//! # fn run(catalog: &Catalog, config: SystemConfig) {
//! let step1 = identify(&config);
//! let mut preflight = PreflightValues::new();
//! for r in &step1.preflight {
//!     let raw = read(r.read_bus_address, &[r.infonumber]);
//!     if let Ok(Some(value)) = decode_preflight(catalog, r, &raw) {
//!         preflight.insert((r.read_bus_address, r.infonumber), value);
//!     }
//! }
//! let step2 = build_topology(&step1, &preflight, catalog);
//! let mut preload = PreloadValues::new();
//! for r in &step2.preload {
//!     let raw = read(r.read_bus_address, &r.telegrams);
//!     if let Ok(Some(value)) = decode_preload(catalog, r, &raw) {
//!         preload.insert((r.device, r.ptid), value);
//!     }
//! }
//! let installation = finish(step2, &preload, catalog);
//! for p in &installation.parameters {
//!     println!("{} {:?} @ {:#x}", p.instance_id, p.view, p.read_bus_address);
//! }
//! # }
//! ```

mod identify;
pub mod metadata;
mod preload;
mod reader;
mod select;
pub mod template;
#[cfg(test)]
mod testing;
pub mod topology;
pub mod values;

use std::collections::HashMap;

pub use identify::{
    BusDevice, Candidate, ISM_BUS_ADDRESS, Identification, ModbusDevice, PreflightRead, Skipped,
    Source, SystemConfig, identify,
};
pub use preload::{DecodeError, build_topology, decode_preflight, decode_preload};
pub use reader::{Context, PTID_BM_2_SMART_HOME_SYSTEM, ParameterValues};
pub use select::{INSTALLER, finish, id_slot};
pub use template::DeviceType;
pub use topology::{Topology, TopologyDevice};
pub use values::PreflightValues;

use crate::value::Value;

/// A device instance: template and index. Parameter instance ids are
/// `ptid * 100000 + index`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DeviceKey {
    pub dtid: u32,
    pub index: u8,
}

impl DeviceKey {
    pub fn of(device: &TopologyDevice) -> Self {
        Self {
            dtid: device.dtid,
            index: device.index,
        }
    }
}

/// Instance id of a parameter of a device (`ParameterId.GetInstanceId`).
pub fn instance_id(ptid: u32, index: u8) -> u64 {
    u64::from(ptid) * 100_000 + u64::from(index)
}

/// A preload parameter to read before parameters are selected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreloadRead {
    pub device: DeviceKey,
    pub ptid: u32,
    pub read_bus_address: u8,
    /// Info numbers to read, in the order the converter expects; empty for values of the
    /// gateway itself and for converters wism does not support.
    pub telegrams: Vec<u16>,
    /// For values of the gateway itself: the field of the gateway configuration.
    pub gateway_field: Option<String>,
}

/// Decoded preload values by (device, parameter id).
pub type PreloadValues = HashMap<(DeviceKey, u32), Value>;

/// Something the official client would have stumbled over (mostly by throwing); wism goes on
/// without the item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Issue {
    /// No converter of the template reads this busconfig info number.
    NoConverter { template: u32, infonumber: u16 },
    /// A visible device has no template in the catalog.
    NoTemplate(DeviceKey),
    /// A view or template refers to a parameter without descriptor.
    NoDescriptor { device: DeviceKey, ptid: u32 },
    /// A selected data point has no converter (the official client throws).
    MissingConverter { device: DeviceKey, ptid: u32 },
    /// The parameter has dependent parameters (time programs, statistics, ...) that the
    /// official client adds from `sub_dialogs.xml`; the catalog does not carry them yet.
    UnportedDependents { device: DeviceKey, ptid: u32 },
}

/// Result of step 2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detection {
    pub topology: Topology,
    /// Decoded preflight values, by instance.
    pub values: ParameterValues,
    /// Reads the gateway must answer before [`finish`].
    pub preload: Vec<PreloadRead>,
    pub skipped: Vec<Skipped>,
    pub issues: Vec<Issue>,
}

/// A device of the installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub key: DeviceKey,
    /// Template name, e.g. `CGB-2` or `MK_BM-2`.
    pub template: String,
    pub device_type: DeviceType,
    pub read_bus_address: u8,
    pub write_bus_address: u8,
    pub error_state_bus_address: Option<u8>,
    /// The device this one belongs to (virtual devices, mixer modules).
    pub host: Option<DeviceKey>,
    /// `None` for virtual devices.
    pub source: Option<Source>,
    pub installation_config_index: i32,
    pub firmware: Option<i32>,
    pub firmware_computed: Option<i64>,
    pub serial_number: Option<String>,
    pub production_year: Option<u32>,
    pub production_week: Option<u32>,
}

/// How a parameter is kept up to date (`GetBundleTypeFlags`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refresh {
    /// Subscribed when connecting; the gateway pushes changes (`SubscribeOnConnect`).
    Push,
    /// Polled periodically (`RecurringPull`).
    Poll,
    /// Not read on its own (no display, gateway values, Modbus blocks).
    None,
}

/// Why a parameter was selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// A view of the device references it and its conditions hold.
    View,
    /// Every parameter of a Modbus block device.
    ModbusBlock,
    /// Copied from the other BM-2 maintenance parameter, like the official client does.
    MaintenanceCopy,
}

/// Where a parameter is shown in the official client. `#…X…#` in the names is replaced by the
/// device index (group) or the host index (menu, tab), as the official client does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewPlacement {
    pub view_id: String,
    /// `Benutzer` (user) or `Fachmann` (installer).
    pub menu: String,
    pub sub_menu: Option<String>,
    pub tab: String,
    pub group: String,
    /// `SortId` of the view.
    pub sort: i32,
    pub expert_view: bool,
}

/// A selected parameter of a device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedParameter {
    pub device: DeviceKey,
    pub ptid: u32,
    /// `ptid * 100000 + index`.
    pub instance_id: u64,
    pub read_bus_address: u8,
    pub write_bus_address: u8,
    /// Info numbers to read, in converter order; empty for gateway values and converters wism
    /// does not support.
    pub telegrams: Vec<u16>,
    /// Writable for an installer (see [`INSTALLER`]).
    pub writable: bool,
    pub expert_only: bool,
    pub refresh: Refresh,
    /// The first view that selected the parameter; `None` for Modbus block devices.
    pub view: Option<ViewPlacement>,
    /// Display order of the parameter (`parameter_order.xml`).
    pub sort: Option<u32>,
    pub origin: Origin,
}

/// Result of detection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installation {
    pub gateway_firmware: u32,
    /// Visible devices in the processing order of the official client.
    pub devices: Vec<Device>,
    pub parameters: Vec<SelectedParameter>,
    pub bm0_master: bool,
    pub dfb0: Option<u8>,
    pub skipped: Vec<Skipped>,
    pub issues: Vec<Issue>,
}
