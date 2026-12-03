//! Phase A: map each device of the system configuration to a device template, index and bus
//! addresses (`BusconfigMetaData`, `ModbusBusconfigMetaData`).
//!
//! This is hard-coded in the official client and does not use the data files. The first
//! matching rule wins.

use rust_decimal::Decimal;

use super::template::{DeviceType, dtid};

/// Result of phase A for one bus device (`BusconfigMetaData.DeviceInfo`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    pub dtid: u32,
    pub device_type: DeviceType,
    pub index: u8,
    pub write_bus_address: u8,
    /// Address whose error state is subscribed; `None` for none.
    pub error_state_bus_address: Option<u8>,
    /// Expected value of info number 755 for old BMs.
    pub infonumber_value: Option<i32>,
    /// Only set for ventilation units.
    pub installation_config_index: Option<i32>,
    /// The firmware is computed from software version and revision plus the firmware telegram.
    pub firmware_computed: bool,
}

/// Why a device is not part of the installation.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Unrecognized {
    #[error("no rule matches bus address {bus_address:#x} with device id {device_id:#x}")]
    NoRule { bus_address: u8, device_id: u8 },
    /// The official client throws here and aborts the whole detection; wism skips the device.
    #[error("heat generator at {bus_address:#x} has unknown device id {device_id:#x}")]
    UnknownHeatGenerator { bus_address: u8, device_id: u8 },
    /// The official client throws here and aborts the whole detection; wism skips the device.
    #[error("unknown Modbus device at {bus_address} of type {device_type}")]
    UnknownModbusDevice { bus_address: u8, device_type: u8 },
}

/// A read/write address pair with the device index it stands for (`Bai`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bai {
    pub read: u8,
    pub write: u8,
    pub index: u8,
}

const fn bai(read: u8, write: u8, index: u8) -> Bai {
    Bai { read, write, index }
}

const HEAT_GENERATORS: [Bai; 5] = [
    bai(0x08, 0x03, 1),
    bai(0x18, 0x13, 2),
    bai(0x38, 0x33, 3),
    bai(0x78, 0x73, 4),
    bai(0xF8, 0xF3, 5),
];

/// Room controllers; the same table serves the old-style heating circuits (`hkBaiInfoList`).
const BMS: [Bai; 8] = [
    bai(0x35, 0x30, 0),
    bai(0x75, 0x70, 1),
    bai(0xF5, 0xF0, 2),
    bai(0x1C, 0x17, 3),
    bai(0x3C, 0x37, 4),
    bai(0x7C, 0x77, 5),
    bai(0xFC, 0xF7, 6),
    bai(0x24, 0x1F, 7),
];

/// Expected value of info number 755 per BM index.
const BM_INFONUMBER_VALUES: [i32; 8] = [768, 1537, 1538, 1539, 1540, 1541, 1542, 1543];

/// Heating circuits answered by a BM-2 (`hk4BM_2_BaiInfoList`).
const BM_2_CIRCUITS: [Bai; 8] = [
    bai(0x35, 0x30, 0),
    bai(0x85, 0x85, 1),
    bai(0x86, 0x86, 2),
    bai(0x87, 0x87, 3),
    bai(0x88, 0x88, 4),
    bai(0x89, 0x89, 5),
    bai(0x8A, 0x8A, 6),
    bai(0x8B, 0x8B, 7),
];

const MIXER_MODULES: [Bai; 7] = [
    bai(0x51, 0x51, 1),
    bai(0x52, 0x52, 2),
    bai(0x53, 0x53, 3),
    bai(0x54, 0x54, 4),
    bai(0x55, 0x55, 5),
    bai(0x56, 0x56, 6),
    bai(0x57, 0x57, 7),
];

const CWL_ADDRESSES: [u8; 2] = [0x3C, 0x7C];
/// Device id → installation config index of the first ventilation generation.
const CWL_DEVICE_IDS: [(u8, i32); 8] = [
    (0x15, 1),
    (0x16, 2),
    (0x11, 3),
    (0x14, 4),
    (0x12, 5),
    (0x17, 6),
    (0x19, 7),
    (0x1A, 8),
];
const CWL_2_DEVICE_IDS: [(u8, i32); 5] = [(0x50, 1), (0x55, 2), (0x51, 3), (0x52, 4), (0x53, 5)];
pub const CWL_ERROR_STATE_ADDRESS: u8 = 0x8B;

const SM_READ: u8 = 0x76;
const SM_WRITE: u8 = 0x71;
const KM_READ: u8 = 0x15;
const KM_WRITE: u8 = 0x10;
pub const MM1_READ_ADDRESS: u8 = 0x51;
pub const RM_2_READ_ADDRESS: u8 = 0x35;
pub const RM_2_WRITE_ADDRESS: u8 = 0x30;

pub mod device_id {
    pub const BM: u8 = 0x18;
    pub const BM_2: u8 = 0x20;
    pub const RM_2: u8 = 0x38;
    pub const DFB: u8 = 0x37;
    pub const KM: u8 = 0x31;
    pub const MM_OR_KM: u8 = 0x14;
    pub const MM_ON_R3: u8 = 0x12;
    pub const BWS_1_BWL_1_BWW_1: u8 = 0x1E;
    pub const BWL_1S: u8 = 0x25;
    pub const SM1: u8 = 0x15;
    pub const SM2: u8 = 0x16;
}

/// Software revisions of a cascade module that reports device id 0x14.
pub const KM_SOFTWARE_REVISIONS: [u8; 2] = [0x29, 0x20];

/// Heat generator device id → template (`wrsDeviceId2DeviceTemplateId`).
const HEAT_GENERATOR_TEMPLATES: [(u8, u32); 20] = [
    (0x06, dtid::CGB),
    (0x1D, dtid::CGG_2),
    (0x1C, dtid::CGU_2),
    (0x1A, dtid::COB),
    (0x11, dtid::R1_2),
    (0x13, dtid::R21),
    (0x12, dtid::R3),
    (0x21, dtid::CGB_2),
    (0x22, dtid::MGK_2),
    (0x23, dtid::TOB),
    (0x25, dtid::BWL_1S),
    (0x26, dtid::FGB),
    (0x34, dtid::CGB_2_3855),
    (0x33, dtid::COB_2),
    (0x32, dtid::CGG_3),
    (0x29, dtid::CHA),
    (0x40, dtid::FHA),
    (0x35, dtid::TGB_2),
    (0x36, dtid::CGB_2_75100),
    (0x1E, dtid::TEMPORARY_BWS_1_BWL_1_BWW_1),
];

/// Info numbers read before the topology is built (`busconfigInfonumbers4DeviceType`).
const BUSCONFIG_INFONUMBERS: &[(u32, &[u16])] = &[
    (dtid::BM, &[755]),
    (
        dtid::BM_2,
        &[10163, 10162, 10185, 10165, 10920, 10812, 10130],
    ),
    (dtid::DFB, &[9029, 10185]),
    (dtid::CGB, &[16, 2751]),
    (dtid::CGB_2, &[10033, 10075, 2751, 10804, 10805]),
    (dtid::MGK_2, &[10033, 10075, 2751, 10804, 10805]),
    (dtid::TOB, &[10033, 10075, 2751, 10804, 10805]),
    (dtid::COB, &[16, 321, 2751, 2651]),
    (dtid::CGU_2, &[321, 377, 2751]),
    (dtid::CGG_2, &[321, 377, 2751]),
    (dtid::R1_2, &[321, 104, 2751]),
    (dtid::R21, &[321, 104, 2751]),
    (dtid::R3, &[321, 104, 2751]),
    (dtid::MM, &[2593]),
    (dtid::KM, &[2593]),
    (dtid::SM2, &[961]),
    (dtid::TEMPORARY_BWS_1_BWL_1_BWW_1, &[6118, 6000, 6004]),
    (dtid::BWL_1S, &[12000, 12002, 10871]),
    (dtid::FGB, &[10075, 10076]),
    (dtid::CHA, &[13081, 13002, 13004, 13006]),
    (dtid::FHA, &[13081, 13002, 13004, 13006]),
    (dtid::COB_2, &[10033, 10075, 2751, 10804, 10805]),
    (dtid::CGG_3, &[2751, 10075, 10076]),
    (dtid::CGB_2_3855, &[10033, 10075, 2751, 10804, 10805]),
    (dtid::CGB_2_75100, &[10033, 10075, 2751, 10804, 10805]),
    (dtid::TGB_2, &[10033, 10075, 2751, 10804, 10805]),
];

const BM_2_SECONDARY_INFONUMBERS: &[u16] = &[10185, 10165];

/// The lowest firmware of a DFB that the official client supports.
const DFB_SUPPORTED_AS_OF: Decimal = Decimal::from_parts(121, 0, 0, false, 2);

/// Phase A for one eBus device (`BusconfigMetaData.GetDeviceInfo`).
pub fn device_info(
    bus_address: u8,
    device_id: u8,
    software_version: u8,
    software_revision: u8,
    config: u16,
) -> Result<DeviceInfo, Unrecognized> {
    let base = |template: u32, device_type: DeviceType, index: u8, write: u8| DeviceInfo {
        dtid: template,
        device_type,
        index,
        write_bus_address: write,
        error_state_bus_address: Some(bus_address),
        infonumber_value: None,
        installation_config_index: None,
        firmware_computed: has_firmware_computed(template),
    };

    let cfg_low = config & 0xFF;
    if CWL_ADDRESSES.contains(&bus_address) && (cfg_low == 33 || cfg_low == 34) {
        for (template, ids) in [
            (dtid::CWL, &CWL_DEVICE_IDS[..]),
            (dtid::CWL_2, &CWL_2_DEVICE_IDS[..]),
        ] {
            if let Some((_, cfg_index)) = ids.iter().find(|(id, _)| *id == device_id) {
                return Ok(DeviceInfo {
                    installation_config_index: Some(*cfg_index),
                    error_state_bus_address: Some(CWL_ERROR_STATE_ADDRESS),
                    ..base(template, DeviceType::Cwl, 0, bus_address)
                });
            }
        }
    }

    if let Some(pos) = BMS.iter().position(|b| b.read == bus_address) {
        let b = BMS[pos];
        if device_id == device_id::BM {
            return Ok(DeviceInfo {
                infonumber_value: Some(BM_INFONUMBER_VALUES[pos]),
                ..base(dtid::BM, DeviceType::Bm, b.index, b.write)
            });
        }
        if device_id == device_id::BM_2 {
            return Ok(base(dtid::BM_2, DeviceType::Bm, b.index, b.write));
        }
    }

    if bus_address == RM_2_READ_ADDRESS && device_id == device_id::RM_2 {
        return Ok(base(dtid::RM_2, DeviceType::Bm, 0, RM_2_WRITE_ADDRESS));
    }

    // DFBs use the BM addresses except index 0.
    if device_id == device_id::DFB
        && let Some(b) = BMS[1..].iter().find(|b| b.read == bus_address)
        && dfb_software_version(software_version, software_revision) >= DFB_SUPPORTED_AS_OF
    {
        return Ok(DeviceInfo {
            firmware_computed: true,
            ..base(dtid::DFB, DeviceType::Bm, b.index, b.write)
        });
    }

    if let Some(b) = HEAT_GENERATORS.iter().find(|b| b.read == bus_address) {
        let Some((_, template)) = HEAT_GENERATOR_TEMPLATES
            .iter()
            .find(|(id, _)| *id == device_id)
        else {
            return Err(Unrecognized::UnknownHeatGenerator {
                bus_address,
                device_id,
            });
        };
        return Ok(base(*template, DeviceType::Hg, b.index, b.write));
    }

    if bus_address == KM_READ
        && (device_id == device_id::KM
            || (device_id == device_id::MM_OR_KM
                && KM_SOFTWARE_REVISIONS.contains(&software_revision)))
    {
        return Ok(base(dtid::KM, DeviceType::Km, 1, KM_WRITE));
    }

    if let Some(b) = MIXER_MODULES.iter().find(|b| b.read == bus_address)
        && [
            device_id::MM_OR_KM,
            device_id::MM_ON_R3,
            device_id::BWS_1_BWL_1_BWW_1,
            device_id::KM,
        ]
        .contains(&device_id)
    {
        return Ok(base(dtid::MM, DeviceType::Mm, b.index, b.write));
    }

    if bus_address == SM_READ && device_id == device_id::SM1 {
        return Ok(base(dtid::SM1, DeviceType::Sm1, 0, SM_WRITE));
    }
    if bus_address == SM_READ && device_id == device_id::SM2 {
        return Ok(base(dtid::SM2, DeviceType::Sm2, 0, SM_WRITE));
    }

    Err(Unrecognized::NoRule {
        bus_address,
        device_id,
    })
}

/// Phase A for a Modbus device (`ModbusBusconfigMetaData.GetDeviceInfo`): template and index.
pub fn modbus_device_info(bus_address: u8, device_type: u8) -> Result<(u32, u8), Unrecognized> {
    let template = match bus_address {
        1..=9 => match device_type {
            0 | 1 => Some(dtid::MODBUS_WOLF_CLIMATE),
            2 => Some(dtid::MODBUS_WOLF_HKVS),
            3 => Some(dtid::MODBUS_WOLF_COOLING),
            4 => Some(dtid::MODBUS_WOLF_POOL),
            _ => None,
        }
        .map(|t| (t, bus_address - 1)),
        10..=14 => Some((dtid::MODBUS_WOLF_BHKW, bus_address - 10)),
        20 => Some((dtid::MODBUS_WOLF_CKLPOOL, 0)),
        _ => None,
    };
    template.ok_or(Unrecognized::UnknownModbusDevice {
        bus_address,
        device_type,
    })
}

/// Info numbers to read from a device before building the topology
/// (`FindBusconfigInfonumbers4Device`).
pub fn busconfig_infonumbers(template: u32, index: u8) -> &'static [u16] {
    if template == dtid::BM_2 && index > 0 {
        return BM_2_SECONDARY_INFONUMBERS;
    }
    BUSCONFIG_INFONUMBERS
        .iter()
        .find(|(t, _)| *t == template)
        .map_or(&[], |(_, numbers)| numbers)
}

/// The template whose converters decode the preflight values of a device: the heat-pump
/// placeholder reads with the BWS-1 converters
/// (`MapTemporaryDeviceTemplateIds2ConcreteDeviceTemplateIds`).
pub fn preflight_template(template: u32) -> u32 {
    if template == dtid::TEMPORARY_BWS_1_BWL_1_BWW_1 {
        dtid::BWS_1
    } else {
        template
    }
}

/// Addresses of a (virtual) heating circuit (`GetHkAddress`).
pub fn heating_circuit_address(bm_2: bool, index: u8) -> Option<Bai> {
    let table = if bm_2 { &BM_2_CIRCUITS } else { &BMS };
    table.get(usize::from(index)).copied()
}

/// Whether a read address belongs to a mixer module (`IsMMAddress`).
pub fn is_mixer_module_address(bus_address: u8) -> bool {
    MIXER_MODULES.iter().any(|b| b.read == bus_address)
}

/// Write address for BM-2 time programs (`GetWriteAddressBM_2`): 0x35 → 0x30.
pub fn bm_2_write_address(read: u8) -> u8 {
    if read == BM_2_CIRCUITS[0].read {
        BM_2_CIRCUITS[0].write
    } else {
        read
    }
}

/// Whether the official client computes the firmware of a template from software version,
/// revision and the firmware telegram (`HasFirmwareVersionComputed`).
pub fn has_firmware_computed(template: u32) -> bool {
    [
        dtid::BM,
        dtid::CGB,
        dtid::COB,
        dtid::CGG_2,
        dtid::CGU_2,
        dtid::R1_2,
        dtid::R3,
        dtid::R21,
        dtid::MM,
        dtid::KM,
        dtid::SM1,
        dtid::SM2,
    ]
    .contains(&template)
}

/// DFB software version: the hex digits of version and revision read as a decimal number,
/// e.g. 0x1/0x21 → 1.21 (`BuildSoftwareVersionWorkaround4DFB_WRS_DEVICE_ID_HEX37`). Digits
/// A–F make the text unparsable, which the official client treats as 0.
pub fn dfb_software_version(software_version: u8, software_revision: u8) -> Decimal {
    format!("{software_version:X}.{software_revision:X}")
        .parse()
        .unwrap_or(Decimal::ZERO)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(ba: u8, did: u8) -> Result<DeviceInfo, Unrecognized> {
        device_info(ba, did, 0x2, 0x8, 0)
    }

    #[test]
    fn reference_installation() {
        let hg = device_info(0x08, 0x21, 0x70, 0x01, 0x405A).unwrap();
        assert_eq!(
            (hg.dtid, hg.device_type, hg.index, hg.write_bus_address),
            (dtid::CGB_2, DeviceType::Hg, 1, 0x03)
        );
        assert_eq!(hg.error_state_bus_address, Some(0x08));
        assert!(!hg.firmware_computed);

        let bm = device_info(0x35, 0x20, 0x02, 0x04, 0xC000).unwrap();
        assert_eq!(
            (bm.dtid, bm.device_type, bm.index, bm.write_bus_address),
            (dtid::BM_2, DeviceType::Bm, 0, 0x30)
        );

        let mm = device_info(0x51, 0x14, 0x02, 0x08, 0x10).unwrap();
        assert_eq!(
            (mm.dtid, mm.device_type, mm.index, mm.write_bus_address),
            (dtid::MM, DeviceType::Mm, 1, 0x51)
        );
        assert!(mm.firmware_computed);
    }

    #[test]
    fn ventilation_needs_the_config_low_byte() {
        let cwl = device_info(0x7C, 0x19, 1, 0, 0x1222).unwrap();
        assert_eq!((cwl.dtid, cwl.index), (dtid::CWL, 0));
        assert_eq!(cwl.installation_config_index, Some(7));
        assert_eq!(cwl.write_bus_address, 0x7C);
        assert_eq!(cwl.error_state_bus_address, Some(CWL_ERROR_STATE_ADDRESS));

        let cwl2 = device_info(0x3C, 0x53, 1, 0, 0x21).unwrap();
        assert_eq!(cwl2.dtid, dtid::CWL_2);
        assert_eq!(cwl2.installation_config_index, Some(5));

        // Without 33/34 in the low byte 0x3C with device id 0x20 is a BM-2 at index 4.
        let bm = device_info(0x3C, 0x20, 1, 0, 0x2200).unwrap();
        assert_eq!(
            (bm.dtid, bm.index, bm.write_bus_address),
            (dtid::BM_2, 4, 0x37)
        );
    }

    #[test]
    fn old_bm_carries_the_expected_755_value() {
        let bm = info(0xF5, 0x18).unwrap();
        assert_eq!((bm.dtid, bm.index), (dtid::BM, 2));
        assert_eq!(bm.infonumber_value, Some(1538));
        assert!(bm.firmware_computed);
    }

    #[test]
    fn room_controller_rm_2() {
        let rm = info(0x35, 0x38).unwrap();
        assert_eq!(
            (rm.dtid, rm.index, rm.write_bus_address),
            (dtid::RM_2, 0, 0x30)
        );
        assert_eq!(
            info(0x75, 0x38),
            Err(Unrecognized::NoRule {
                bus_address: 0x75,
                device_id: 0x38
            })
        );
    }

    #[test]
    fn dfb_from_firmware_1_21() {
        assert_eq!(dfb_software_version(0x1, 0x21), Decimal::new(121, 2));
        assert_eq!(dfb_software_version(0x2, 0x0), Decimal::new(20, 1));
        assert_eq!(dfb_software_version(0x1, 0x1A), Decimal::ZERO);

        let dfb = device_info(0x75, 0x37, 0x1, 0x21, 0).unwrap();
        assert_eq!(
            (dfb.dtid, dfb.index, dfb.write_bus_address),
            (dtid::DFB, 1, 0x70)
        );
        assert!(dfb.firmware_computed);
        assert!(device_info(0x75, 0x37, 0x1, 0x20, 0).is_err());
        // A DFB is never at index 0.
        assert!(device_info(0x35, 0x37, 0x2, 0x0, 0).is_err());
    }

    #[test]
    fn heat_generators_by_address_and_device_id() {
        let hg = info(0xF8, 0x40).unwrap();
        assert_eq!(
            (hg.dtid, hg.index, hg.write_bus_address),
            (dtid::FHA, 5, 0xF3)
        );
        let hp = info(0x18, 0x1E).unwrap();
        assert_eq!(hp.dtid, dtid::TEMPORARY_BWS_1_BWL_1_BWW_1);
        assert_eq!(
            info(0x08, 0x99),
            Err(Unrecognized::UnknownHeatGenerator {
                bus_address: 0x08,
                device_id: 0x99
            })
        );
    }

    #[test]
    fn cascade_module_rules() {
        let km = info(0x15, 0x31).unwrap();
        assert_eq!(
            (km.dtid, km.index, km.write_bus_address),
            (dtid::KM, 1, 0x10)
        );
        assert_eq!(device_info(0x15, 0x14, 1, 0x29, 0).unwrap().dtid, dtid::KM);
        assert_eq!(device_info(0x15, 0x14, 1, 0x20, 0).unwrap().dtid, dtid::KM);
        assert!(device_info(0x15, 0x14, 1, 0x08, 0).is_err());
    }

    #[test]
    fn mixer_modules() {
        for did in [0x14, 0x12, 0x1E, 0x31] {
            let mm = info(0x57, did).unwrap();
            assert_eq!(
                (mm.dtid, mm.index, mm.write_bus_address),
                (dtid::MM, 7, 0x57)
            );
        }
        // The BWL-1S branch of the mixer module loop is unreachable: phase A rejects 0x25.
        assert!(info(0x51, 0x25).is_err());
    }

    #[test]
    fn solar_modules() {
        let sm1 = info(0x76, 0x15).unwrap();
        assert_eq!(
            (sm1.dtid, sm1.device_type, sm1.write_bus_address),
            (dtid::SM1, DeviceType::Sm1, 0x71)
        );
        assert_eq!(info(0x76, 0x16).unwrap().dtid, dtid::SM2);
    }

    #[test]
    fn modbus_devices() {
        assert_eq!(modbus_device_info(1, 0), Ok((dtid::MODBUS_WOLF_CLIMATE, 0)));
        assert_eq!(modbus_device_info(9, 1), Ok((dtid::MODBUS_WOLF_CLIMATE, 8)));
        assert_eq!(modbus_device_info(3, 2), Ok((dtid::MODBUS_WOLF_HKVS, 2)));
        assert_eq!(modbus_device_info(3, 3), Ok((dtid::MODBUS_WOLF_COOLING, 2)));
        assert_eq!(modbus_device_info(3, 4), Ok((dtid::MODBUS_WOLF_POOL, 2)));
        assert_eq!(modbus_device_info(12, 7), Ok((dtid::MODBUS_WOLF_BHKW, 2)));
        assert_eq!(
            modbus_device_info(20, 0),
            Ok((dtid::MODBUS_WOLF_CKLPOOL, 0))
        );
        assert!(modbus_device_info(3, 5).is_err());
        assert!(modbus_device_info(15, 0).is_err());
    }

    #[test]
    fn preflight_infonumbers() {
        assert_eq!(busconfig_infonumbers(dtid::BM_2, 0).len(), 7);
        assert_eq!(busconfig_infonumbers(dtid::BM_2, 3), &[10185, 10165]);
        assert_eq!(
            busconfig_infonumbers(dtid::CGB_2, 1),
            &[10033, 10075, 2751, 10804, 10805]
        );
        assert_eq!(busconfig_infonumbers(dtid::MM, 2), &[2593]);
        assert!(busconfig_infonumbers(dtid::ISM, 0).is_empty());
        assert_eq!(
            preflight_template(dtid::TEMPORARY_BWS_1_BWL_1_BWW_1),
            dtid::BWS_1
        );
        assert_eq!(preflight_template(dtid::MM), dtid::MM);
    }

    #[test]
    fn heating_circuit_addresses() {
        assert_eq!(heating_circuit_address(true, 0), Some(bai(0x35, 0x30, 0)));
        assert_eq!(heating_circuit_address(true, 2), Some(bai(0x86, 0x86, 2)));
        assert_eq!(heating_circuit_address(false, 2), Some(bai(0xF5, 0xF0, 2)));
        assert_eq!(heating_circuit_address(true, 8), None);
        assert!(is_mixer_module_address(0x53));
        assert!(!is_mixer_module_address(0x58));
        assert_eq!(bm_2_write_address(0x35), 0x30);
        assert_eq!(bm_2_write_address(0x85), 0x85);
    }

    #[test]
    fn computed_firmware_templates() {
        assert!(has_firmware_computed(dtid::SM2));
        assert!(has_firmware_computed(dtid::KM));
        assert!(!has_firmware_computed(dtid::BM_2));
        assert!(!has_firmware_computed(dtid::CGB_2));
    }
}
