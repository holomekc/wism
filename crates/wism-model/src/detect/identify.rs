//! Step 1: identify the devices of a system configuration (phase A) and list the info numbers
//! that must be read before the topology can be built (phase B).

use super::metadata::{self, Unrecognized};
use super::template::{DeviceType, dtid};

/// An eBus device as listed in the system configuration of the gateway.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BusDevice {
    /// `ba`: the read bus address.
    pub bus_address: u8,
    /// `did`: the WRS device id.
    pub device_id: u8,
    /// `sv`
    pub software_version: u8,
    /// `sr`
    pub software_revision: u8,
    /// `cfg`
    pub config: u16,
}

/// A Modbus device as listed in the system configuration of the gateway.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModbusDevice {
    pub bus_address: u8,
    /// `ty`
    pub device_type: u8,
}

/// The system configuration of a gateway.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SystemConfig {
    /// Gateway firmware, e.g. 450.
    pub gateway_firmware: u32,
    pub bus_devices: Vec<BusDevice>,
    pub modbus_devices: Vec<ModbusDevice>,
}

/// Where a device comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The gateway itself (ISM template).
    Gateway,
    Bus(BusDevice),
    Modbus(ModbusDevice),
}

/// A device recognised in phase A.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub source: Source,
    pub dtid: u32,
    pub device_type: DeviceType,
    pub index: u8,
    pub read_bus_address: u8,
    pub write_bus_address: u8,
    pub error_state_bus_address: Option<u8>,
    /// Expected value of info number 755 for old BMs.
    pub infonumber_value: Option<i32>,
    pub installation_config_index: Option<i32>,
    /// `(sv * 1000 + sr) * 100000` for templates with a computed firmware.
    pub firmware_computed: Option<i64>,
}

/// A device of the system configuration that is not part of the installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    pub source: Source,
    pub reason: Unrecognized,
}

/// An info number to read from a device before the topology is built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreflightRead {
    pub read_bus_address: u8,
    pub infonumber: u16,
    /// Template whose converter decodes the value.
    pub template: u32,
    /// Index of the device; the value is stored as parameter `ptid * 100000 + index`.
    pub index: u8,
}

/// Result of step 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identification {
    pub gateway_firmware: u32,
    /// The gateway first, then bus devices, then Modbus devices, in configuration order.
    pub candidates: Vec<Candidate>,
    pub skipped: Vec<Skipped>,
    /// Reads the gateway must answer before [`super::build_topology`].
    pub preflight: Vec<PreflightRead>,
    /// Devices at a mixer module address, recognised or not (`CalcCountMM`).
    pub mixer_module_addresses: usize,
}

/// Read address of the gateway itself.
pub const ISM_BUS_ADDRESS: u8 = 0x00;

/// Step 1: phases A and B.
pub fn identify(config: &SystemConfig) -> Identification {
    // `CreateDeviceListFromSystemconfigResponse`: the gateway, bus devices, Modbus devices.
    let mut candidates = vec![Candidate {
        source: Source::Gateway,
        dtid: dtid::ISM,
        device_type: DeviceType::Gw,
        index: 0,
        read_bus_address: ISM_BUS_ADDRESS,
        write_bus_address: ISM_BUS_ADDRESS,
        error_state_bus_address: None,
        infonumber_value: None,
        installation_config_index: None,
        firmware_computed: None,
    }];
    let mut skipped = Vec::new();

    for bus in &config.bus_devices {
        match metadata::device_info(
            bus.bus_address,
            bus.device_id,
            bus.software_version,
            bus.software_revision,
            bus.config,
        ) {
            Ok(info) => candidates.push(Candidate {
                source: Source::Bus(*bus),
                dtid: info.dtid,
                device_type: info.device_type,
                index: info.index,
                read_bus_address: bus.bus_address,
                write_bus_address: info.write_bus_address,
                error_state_bus_address: info.error_state_bus_address,
                infonumber_value: info.infonumber_value,
                installation_config_index: info.installation_config_index,
                firmware_computed: info.firmware_computed.then(|| initial_firmware(bus)),
            }),
            Err(reason) => skipped.push(Skipped {
                source: Source::Bus(*bus),
                reason,
            }),
        }
    }

    for modbus in &config.modbus_devices {
        match metadata::modbus_device_info(modbus.bus_address, modbus.device_type) {
            Ok((template, index)) => candidates.push(Candidate {
                source: Source::Modbus(*modbus),
                dtid: template,
                device_type: if matches!(
                    template,
                    dtid::MODBUS_WOLF_BHKW | dtid::MODBUS_WOLF_CKLPOOL
                ) {
                    DeviceType::Modbus
                } else {
                    DeviceType::ModbusBloc
                },
                index,
                read_bus_address: modbus.bus_address,
                write_bus_address: modbus.bus_address,
                error_state_bus_address: None,
                infonumber_value: None,
                installation_config_index: None,
                firmware_computed: None,
            }),
            Err(reason) => skipped.push(Skipped {
                source: Source::Modbus(*modbus),
                reason,
            }),
        }
    }

    // Phase B: busconfig info numbers per device (Modbus block devices excluded).
    let preflight = candidates
        .iter()
        .filter(|c| c.device_type != DeviceType::ModbusBloc)
        .flat_map(|c| {
            metadata::busconfig_infonumbers(c.dtid, c.index)
                .iter()
                .map(|&infonumber| PreflightRead {
                    read_bus_address: c.read_bus_address,
                    infonumber,
                    template: metadata::preflight_template(c.dtid),
                    index: c.index,
                })
        })
        .collect();

    Identification {
        gateway_firmware: config.gateway_firmware,
        mixer_module_addresses: config
            .bus_devices
            .iter()
            .filter(|b| metadata::is_mixer_module_address(b.bus_address))
            .count(),
        candidates,
        skipped,
        preflight,
    }
}

/// `(sv * 1000 + sr) * 100000`, computed in the 32-bit integer of the official client, which
/// wraps for software versions from 22 on.
fn initial_firmware(bus: &BusDevice) -> i64 {
    let base = i32::from(bus.software_version) * 1000 + i32::from(bus.software_revision);
    i64::from(base.wrapping_mul(100_000))
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn reference() -> SystemConfig {
        SystemConfig {
            gateway_firmware: 450,
            bus_devices: vec![
                BusDevice {
                    bus_address: 0x08,
                    device_id: 0x21,
                    software_version: 0x70,
                    software_revision: 0x01,
                    config: 0x405A,
                },
                BusDevice {
                    bus_address: 0x35,
                    device_id: 0x20,
                    software_version: 0x02,
                    software_revision: 0x04,
                    config: 0xC000,
                },
                BusDevice {
                    bus_address: 0x51,
                    device_id: 0x14,
                    software_version: 0x02,
                    software_revision: 0x08,
                    config: 0x10,
                },
            ],
            modbus_devices: vec![],
        }
    }

    #[test]
    fn reference_installation_candidates() {
        let id = identify(&reference());
        let got: Vec<(u32, u8, u8, u8)> = id
            .candidates
            .iter()
            .map(|c| (c.dtid, c.index, c.read_bus_address, c.write_bus_address))
            .collect();
        assert_eq!(
            got,
            vec![
                (dtid::ISM, 0, 0x00, 0x00),
                (dtid::CGB_2, 1, 0x08, 0x03),
                (dtid::BM_2, 0, 0x35, 0x30),
                (dtid::MM, 1, 0x51, 0x51),
            ]
        );
        assert!(id.skipped.is_empty());
        assert_eq!(id.mixer_module_addresses, 1);
        assert_eq!(id.gateway_firmware, 450);
    }

    #[test]
    fn reference_installation_preflight() {
        let id = identify(&reference());
        let reads: Vec<(u8, u16)> = id
            .preflight
            .iter()
            .map(|r| (r.read_bus_address, r.infonumber))
            .collect();
        assert_eq!(
            reads,
            vec![
                (0x08, 10033),
                (0x08, 10075),
                (0x08, 2751),
                (0x08, 10804),
                (0x08, 10805),
                (0x35, 10163),
                (0x35, 10162),
                (0x35, 10185),
                (0x35, 10165),
                (0x35, 10920),
                (0x35, 10812),
                (0x35, 10130),
                (0x51, 2593),
            ]
        );
        assert!(
            id.preflight
                .iter()
                .all(|r| r.template == dtid::of_ptid(r.template))
        );
        assert_eq!(id.preflight[0].template, dtid::CGB_2);
        assert_eq!(id.preflight[12].index, 1);
    }

    #[test]
    fn computed_firmware_wraps_like_the_official_client() {
        let id = identify(&reference());
        // CGB-2 and BM-2 have no computed firmware; the MM has.
        assert_eq!(id.candidates[1].firmware_computed, None);
        assert_eq!(id.candidates[2].firmware_computed, None);
        assert_eq!(id.candidates[3].firmware_computed, Some(200_800_000));

        // (112 * 1000 + 1) * 100000 overflows the 32-bit integer of the official client.
        let old_bm = SystemConfig {
            bus_devices: vec![BusDevice {
                bus_address: 0x35,
                device_id: 0x18,
                software_version: 0x70,
                software_revision: 0x01,
                config: 0,
            }],
            ..SystemConfig::default()
        };
        assert_eq!(
            identify(&old_bm).candidates[1].firmware_computed,
            Some(-1_684_801_888)
        );
    }

    #[test]
    fn unknown_devices_are_skipped_with_a_reason() {
        let config = SystemConfig {
            bus_devices: vec![
                BusDevice {
                    bus_address: 0x08,
                    device_id: 0x99,
                    software_version: 1,
                    software_revision: 0,
                    config: 0,
                },
                BusDevice {
                    bus_address: 0x51,
                    device_id: 0x25,
                    software_version: 1,
                    software_revision: 0,
                    config: 0,
                },
            ],
            modbus_devices: vec![ModbusDevice {
                bus_address: 3,
                device_type: 9,
            }],
            ..SystemConfig::default()
        };
        let id = identify(&config);
        assert_eq!(id.candidates.len(), 1);
        assert_eq!(id.skipped.len(), 3);
        assert!(matches!(
            id.skipped[0].reason,
            Unrecognized::UnknownHeatGenerator { .. }
        ));
        // Unrecognised devices at mixer module addresses still count (`CalcCountMM`).
        assert_eq!(id.mixer_module_addresses, 1);
        assert!(id.preflight.is_empty());
    }

    #[test]
    fn modbus_devices_and_heat_pump_placeholder() {
        let config = SystemConfig {
            bus_devices: vec![BusDevice {
                bus_address: 0x08,
                device_id: 0x1E,
                software_version: 1,
                software_revision: 0,
                config: 0x40,
            }],
            modbus_devices: vec![
                ModbusDevice {
                    bus_address: 1,
                    device_type: 0,
                },
                ModbusDevice {
                    bus_address: 10,
                    device_type: 0,
                },
            ],
            ..SystemConfig::default()
        };
        let id = identify(&config);
        let modbus: Vec<(u32, DeviceType, u8)> = id.candidates[2..]
            .iter()
            .map(|c| (c.dtid, c.device_type, c.index))
            .collect();
        assert_eq!(
            modbus,
            vec![
                (dtid::MODBUS_WOLF_CLIMATE, DeviceType::ModbusBloc, 0),
                (dtid::MODBUS_WOLF_BHKW, DeviceType::Modbus, 0),
            ]
        );
        // The placeholder reads with the BWS-1 converters.
        assert_eq!(
            id.preflight
                .iter()
                .map(|r| (r.infonumber, r.template))
                .collect::<Vec<_>>(),
            vec![
                (6118, dtid::BWS_1),
                (6000, dtid::BWS_1),
                (6004, dtid::BWS_1)
            ]
        );
    }
}
