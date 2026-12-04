//! Step 2, phase C: build the installation topology from the identified devices and the
//! preflight values (`BusconfigInstanceWriter.UpdateBusconfigStep1`).
//!
//! The port follows the official client branch by branch, including the order in which
//! virtual devices are created; where the client looks odd, the code says so.

use super::identify::{Identification, Source};
use super::metadata::{self, device_id};
use super::template::{DeviceType, dtid};
use super::values::{PreflightValues, as_decimal, as_int};

/// A device of the installation (`DeviceBo`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopologyDevice {
    pub dtid: u32,
    pub device_type: DeviceType,
    pub index: u8,
    pub read_bus_address: u8,
    pub write_bus_address: u8,
    pub error_state_bus_address: Option<u8>,
    /// Where the device comes from; `None` for virtual devices (heating circuits, hot water).
    pub source: Option<Source>,
    /// Part of the installation. Devices that phase C does not confirm stay invisible.
    pub visible: bool,
    /// Template of the device this one belongs to (`HostDeviceDeviceTemplateId`).
    pub host_dtid: Option<u32>,
    /// `HostDeviceIndex`; 0 for devices without host, like the official client.
    pub host_index: u8,
    /// `InstallationConfigIndex`, 0 when unknown.
    pub installation_config_index: i32,
    /// `HotWaterStorageIndex`, −1 for none.
    pub hot_water_storage_index: i32,
    /// `SystemHotWaterStorageIndex`, −1 for none.
    pub system_hot_water_storage_index: i32,
    pub combined: bool,
    pub circulation: bool,
    /// Which heating circuits have a remote control (`AFBConfigMask`).
    pub afb_mask: Option<u32>,
    pub firmware: Option<i32>,
    pub firmware_computed: Option<i64>,
    pub serial_number: Option<String>,
    pub production_year: Option<u32>,
    pub production_week: Option<u32>,
}

/// The installation after phase C.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Topology {
    pub gateway_firmware: u32,
    /// All devices, invisible ones included; virtual devices last. One device per read
    /// address, type and template, like the official client.
    pub devices: Vec<TopologyDevice>,
    /// `SystemHasBM0Master`.
    pub bm0_master: bool,
    /// `DeviceIndexDfb0`.
    pub dfb0: Option<u8>,
}

impl Topology {
    pub fn visible(&self) -> impl Iterator<Item = &TopologyDevice> {
        self.devices.iter().filter(|d| d.visible)
    }
}

/// `BusconfigWriter.FinishBusconfig`: devices with the same read address, type and template
/// are one device. Virtual devices can be created twice, e.g. a direct heating circuit by the
/// heat generator and again by a mixer module. The merged device keeps the position of the
/// first copy and takes every property of the last one (`DeviceBo.AssignPropertiesFrom`
/// copies all but the id and the matched key).
///
/// The official client merges after phase D, which sets firmware, serial number and
/// production date on the first copy only. Merging here is the same as long as only physical
/// devices get those values: no virtual template has such a preload parameter.
fn merge(devices: Vec<TopologyDevice>) -> Vec<TopologyDevice> {
    let mut merged: Vec<TopologyDevice> = Vec::with_capacity(devices.len());
    for device in devices {
        match merged.iter_mut().find(|m| {
            m.read_bus_address == device.read_bus_address
                && m.device_type == device.device_type
                && m.dtid == device.dtid
        }) {
            Some(first) => *first = device,
            None => merged.push(device),
        }
    }
    merged
}

/// Phase C.
pub fn build(identification: &Identification, values: &PreflightValues) -> Topology {
    let mut b = Builder::new(identification, values);
    b.room_controllers();
    b.solar_modules();
    b.heat_generators();
    b.always_visible();
    b.cascade_modules();
    b.mixer_modules();
    b.finish()
}

/// What a row of a configuration table does besides setting the configuration index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    /// `AddDHKIfBM0Exists`
    Dhk,
    /// `AddDHKIfBM0Exists` unless a mixer module is on the bus.
    DhkUnlessMixerModule,
    /// `AddWWSystemIfBM_2_0_Exists`
    WwSystem,
    /// `AddMKIfBM0Exists`
    Mk,
    /// Hot-water storage of a mixer or cascade module (`HotWaterStorageIndex` or
    /// `SystemHotWaterStorageIndex`, plus `WW_BM-2` with a BM-2 at index 0).
    HotWater,
}

use Act::{Dhk, DhkUnlessMixerModule, HotWater, Mk, WwSystem};

/// Matches a preflight value like the C# comparisons on `int?`.
#[derive(Debug, Clone, Copy)]
enum Pat {
    Is(i32),
    /// `x == 1 || x == 3 || x == 4 || x == 5`
    OneOf(&'static [i32]),
    /// `x != v`, which is also true when the value is missing.
    Not(i32),
    Any,
}

impl Pat {
    fn matches(self, value: Option<i32>) -> bool {
        match self {
            Pat::Is(v) => value == Some(v),
            Pat::OneOf(vs) => value.is_some_and(|x| vs.contains(&x)),
            Pat::Not(v) => value != Some(v),
            Pat::Any => true,
        }
    }
}

/// A row of a heat generator configuration table.
struct Row {
    when: &'static [Pat],
    config: i32,
    system_hot_water: bool,
    combined: bool,
    acts: &'static [Act],
}

const fn row(when: &'static [Pat], config: i32, acts: &'static [Act]) -> Row {
    Row {
        when,
        config,
        system_hot_water: false,
        combined: false,
        acts,
    }
}

/// Row that also sets `SystemHotWaterStorageIndex = 0`.
const fn shw(when: &'static [Pat], config: i32, acts: &'static [Act]) -> Row {
    Row {
        system_hot_water: true,
        ..row(when, config, acts)
    }
}

/// Row that also sets `IsCombinedDevice`.
const fn comb(when: &'static [Pat], config: i32, acts: &'static [Act]) -> Row {
    Row {
        combined: true,
        ..row(when, config, acts)
    }
}

/// A heat generator table: the info numbers it reads (in the order of the patterns), its rows
/// (first match wins) and the configuration index when no row matches.
struct Table {
    inputs: &'static [u16],
    rows: &'static [Row],
    fallback: i32,
}

const OTHER: Pat = Pat::OneOf(&[1, 3, 4, 5]);
use Pat::{Any, Is, Not};

/// CGB-2 (10033, 10075).
const CGB_2: Table = Table {
    inputs: &[10033, 10075],
    rows: &[
        row(&[Is(0), Is(0)], 1, &[Dhk]),
        shw(&[Is(0), Is(5)], 2, &[Dhk, WwSystem]),
        shw(&[Is(0), Is(3)], 3, &[WwSystem, Dhk]),
        comb(&[Is(0), Is(1)], 4, &[Dhk, WwSystem]),
        row(&[OTHER, Is(0)], 1, &[]),
        shw(&[OTHER, Is(5)], 2, &[WwSystem]),
        shw(&[OTHER, Is(3)], 3, &[WwSystem]),
        comb(&[OTHER, Is(1)], 4, &[WwSystem]),
        row(&[Is(2), Is(0)], 5, &[]),
        shw(&[Is(2), Is(5)], 6, &[WwSystem]),
        shw(&[Is(2), Is(6)], 7, &[WwSystem]),
        shw(&[Is(2), Is(3)], 8, &[WwSystem]),
        comb(&[Is(2), Is(1)], 9, &[WwSystem]),
        comb(&[Is(0), Is(4)], 10, &[Dhk, WwSystem]),
        comb(&[OTHER, Is(4)], 10, &[WwSystem]),
        comb(&[Is(2), Is(4)], 11, &[WwSystem]),
        row(&[Is(6), Is(0)], 12, &[Dhk]),
        shw(&[Is(6), Is(5)], 13, &[Dhk, WwSystem]),
        shw(&[Is(6), Is(6)], 14, &[Dhk, WwSystem]),
        shw(&[Is(6), Is(3)], 15, &[Dhk, WwSystem]),
        comb(&[Is(6), Is(1)], 16, &[Dhk, WwSystem]),
        comb(&[Is(6), Is(4)], 17, &[Dhk, WwSystem]),
    ],
    fallback: 1,
};

/// MGK-2, CGB-2-3855, CGB-2-75100 (10075, 10033).
const MGK_2: Table = Table {
    inputs: &[10075, 10033],
    rows: &[
        row(&[Is(0), Is(0)], 1, &[Dhk]),
        shw(&[Is(5), Is(0)], 2, &[Dhk, WwSystem]),
        row(&[Is(0), OTHER], 1, &[]),
        shw(&[Is(5), OTHER], 2, &[WwSystem]),
        row(&[Is(0), Is(2)], 3, &[]),
        shw(&[Is(5), Is(2)], 4, &[WwSystem]),
        shw(&[Is(6), Is(2)], 5, &[WwSystem]),
        row(&[Is(0), Is(6)], 6, &[Dhk]),
        shw(&[Is(5), Is(6)], 7, &[Dhk, WwSystem]),
        shw(&[Is(6), Is(6)], 8, &[Dhk, WwSystem]),
    ],
    fallback: 1,
};

/// TOB, COB-2, TGB-2 (10075, 10033).
const TOB: Table = Table {
    inputs: &[10075, 10033],
    rows: &[
        row(&[Is(0), Is(0)], 1, &[Dhk]),
        shw(&[Is(5), Is(0)], 2, &[Dhk, WwSystem]),
        shw(&[Is(3), Is(0)], 3, &[WwSystem, Dhk]),
        row(&[Is(0), OTHER], 1, &[]),
        shw(&[Is(5), OTHER], 2, &[WwSystem]),
        shw(&[Is(3), OTHER], 3, &[WwSystem]),
        row(&[Is(0), Is(2)], 4, &[]),
        shw(&[Is(5), Is(2)], 5, &[WwSystem]),
        shw(&[Is(6), Is(2)], 6, &[WwSystem]),
        shw(&[Is(3), Is(2)], 7, &[WwSystem]),
        row(&[Is(0), Is(6)], 8, &[Dhk]),
        shw(&[Is(5), Is(6)], 9, &[Dhk, WwSystem]),
        shw(&[Is(6), Is(6)], 10, &[Dhk, WwSystem]),
        shw(&[Is(3), Is(6)], 11, &[Dhk, WwSystem]),
    ],
    fallback: 1,
};

/// CGB (16).
const CGB: Table = Table {
    inputs: &[16],
    rows: &[
        row(&[Is(0)], 2, &[DhkUnlessMixerModule]),
        shw(&[Is(16)], 3, &[WwSystem, DhkUnlessMixerModule]),
        comb(&[Is(96)], 1, &[WwSystem, DhkUnlessMixerModule]),
    ],
    fallback: 2,
};

/// COB (16, 321, 2651).
const COB: Table = Table {
    inputs: &[16, 321, 2651],
    rows: &[
        row(&[Is(0), Is(0), Any], 2, &[Dhk]),
        row(&[Is(0), Is(1), Not(7)], 8, &[]),
        shw(&[Is(16), Is(0), Any], 1, &[WwSystem, Dhk]),
        shw(&[Is(16), Is(1), Not(7)], 7, &[WwSystem]),
        row(&[Is(0), Is(1), Is(7)], 4, &[]),
        shw(&[Is(16), Is(1), Is(7)], 3, &[WwSystem]),
        shw(&[Is(16), Is(2), Any], 5, &[WwSystem]),
        shw(&[Is(96), Is(0), Any], 6, &[WwSystem, Dhk]),
        shw(&[Is(96), Is(1), Any], 9, &[WwSystem]),
    ],
    fallback: 8,
};

/// CGG-2, CGU-2 (377, 321).
const CGG_2: Table = Table {
    inputs: &[377, 321],
    rows: &[
        row(&[Is(0), Is(0)], 3, &[DhkUnlessMixerModule]),
        shw(&[Is(16), Is(0)], 2, &[WwSystem, DhkUnlessMixerModule]),
        row(&[Is(0), Is(1)], 5, &[DhkUnlessMixerModule]),
        shw(&[Is(16), Is(1)], 4, &[WwSystem, DhkUnlessMixerModule]),
        shw(&[Is(16), Is(2)], 6, &[WwSystem, DhkUnlessMixerModule]),
        comb(&[Is(96), Is(0)], 1, &[WwSystem, DhkUnlessMixerModule]),
    ],
    fallback: 3,
};

/// R1-2, R3 and R21 (104, 321) differ only in the values of 104.
const fn r_table(rows: &'static [Row]) -> Table {
    Table {
        inputs: &[104, 321],
        rows,
        fallback: 2,
    }
}

const R1_2: Table = r_table(&[
    row(&[Is(10), Is(0)], 2, &[Dhk]),
    shw(&[Is(74), Is(0)], 1, &[WwSystem, Dhk]),
    row(&[Is(10), Is(1)], 4, &[DhkUnlessMixerModule]),
    shw(&[Is(74), Is(1)], 3, &[WwSystem, DhkUnlessMixerModule]),
    shw(&[Is(74), Is(2)], 5, &[WwSystem, DhkUnlessMixerModule]),
]);

const R3: Table = r_table(&[
    row(&[Is(26), Is(0)], 2, &[Dhk]),
    shw(&[Is(90), Is(0)], 1, &[WwSystem, Dhk]),
    row(&[Is(26), Is(1)], 4, &[DhkUnlessMixerModule]),
    shw(&[Is(90), Is(1)], 3, &[WwSystem, DhkUnlessMixerModule]),
    shw(&[Is(90), Is(2)], 5, &[WwSystem, DhkUnlessMixerModule]),
]);

/// The last row checks 104 == 90 like R3, not 78; the official client does the same.
const R21: Table = r_table(&[
    row(&[Is(14), Is(0)], 2, &[Dhk]),
    shw(&[Is(78), Is(0)], 1, &[WwSystem, Dhk]),
    row(&[Is(14), Is(1)], 4, &[DhkUnlessMixerModule]),
    shw(&[Is(78), Is(1)], 3, &[WwSystem, DhkUnlessMixerModule]),
    shw(&[Is(90), Is(2)], 5, &[WwSystem, DhkUnlessMixerModule]),
]);

/// FGB (10075); 10076 == 1 adds the direct heating circuit afterwards.
const FGB: Table = Table {
    inputs: &[10075],
    rows: &[
        comb(&[Is(1)], 1, &[WwSystem]),
        comb(&[Is(2)], 2, &[WwSystem]),
        shw(&[Is(3)], 3, &[WwSystem]),
        row(&[Is(4)], 4, &[]),
    ],
    fallback: 4,
};

/// Heat pump configurations: value → (config index, adds DHK, not for BWL-1).
type PumpRow = (i32, i32, bool, bool);

/// BWS-1, BWL-1, BWW-1 by 6000; values 3, 4, 8, 9 do not exist for BWL-1.
const BWS_1: &[PumpRow] = &[
    (0, 1, true, false),
    (1, 2, true, false),
    (2, 3, false, false),
    (3, 4, false, true),
    (4, 5, true, true),
    (5, 6, true, false),
    (6, 7, false, false),
    (7, 8, true, false),
    (8, 9, false, true),
    (9, 10, true, true),
    (10, 11, false, false),
    (11, 12, true, false),
    (12, 13, false, false),
    (13, 14, true, false),
    (14, 15, true, false),
    (15, 16, false, false),
    (16, 17, true, false),
    (17, 18, true, false),
    (18, 19, true, false),
    (19, 20, false, false),
    (20, 21, false, false),
];

/// BWL-1S by 12000 (when 10871 is missing) or by 10871; 10871 knows one value more.
const BWL_1S: &[PumpRow] = &[
    (0, 1, true, false),
    (1, 2, false, false),
    (2, 3, true, false),
    (3, 4, true, false),
    (4, 5, false, false),
    (5, 6, false, false),
    (6, 7, true, false),
    (7, 8, true, false),
    (8, 9, false, false),
    (9, 10, false, false),
    (10, 11, false, false),
    (11, 12, false, false),
];

/// CHA and FHA by 13081.
const CHA: &[PumpRow] = &[
    (0, 1, true, false),
    (1, 2, false, false),
    (2, 3, true, false),
    (3, 4, false, false),
    (4, 5, false, false),
    (5, 6, false, false),
    (6, 7, false, false),
];

/// Configuration index of heat generators at index 2..5, which get no virtual devices.
fn secondary_heat_generator_config(template: u32) -> Option<i32> {
    Some(match template {
        dtid::CGB_2
        | dtid::CGB_2_3855
        | dtid::CGB_2_75100
        | dtid::TGB_2
        | dtid::MGK_2
        | dtid::TOB
        | dtid::COB_2 => 1,
        dtid::CGB | dtid::R1_2 | dtid::R3 | dtid::R21 => 2,
        dtid::COB => 8,
        dtid::CGU_2 | dtid::CGG_2 => 3,
        dtid::FGB | dtid::CGG_3 => 4,
        _ => return None,
    })
}

/// Values of 961 that mean a solar module drives a circulation pump.
const SM2_CIRCULATION: [i32; 10] = [1, 2, 3, 4, 5, 6, 7, 9, 10, 13];

const NO_INDEX: i32 = -1;

struct Builder<'a> {
    gateway_firmware: u32,
    candidates: &'a [super::identify::Candidate],
    devices: Vec<TopologyDevice>,
    values: &'a PreflightValues,
    /// Template of the BM at each index (`BMCollectionWrapper`).
    bms: [Option<u32>; 8],
    /// Virtual devices, appended at the end.
    added: Vec<TopologyDevice>,
    /// Heat generator template per index 1..5.
    heat_generators: [Option<u32>; 6],
    bm0_master: bool,
    dfb0: Option<u8>,
    mixer_module_exists: bool,
    km_exists: bool,
    km_config: i32,
}

impl<'a> Builder<'a> {
    fn new(identification: &'a Identification, values: &'a PreflightValues) -> Self {
        let mut devices: Vec<TopologyDevice> = identification
            .candidates
            .iter()
            .map(|c| TopologyDevice {
                dtid: c.dtid,
                device_type: c.device_type,
                index: c.index,
                read_bus_address: c.read_bus_address,
                write_bus_address: c.write_bus_address,
                error_state_bus_address: c.error_state_bus_address,
                source: Some(c.source),
                visible: c.device_type == DeviceType::Gw,
                host_dtid: None,
                host_index: 0,
                installation_config_index: c.installation_config_index.unwrap_or(0),
                hot_water_storage_index: NO_INDEX,
                system_hot_water_storage_index: NO_INDEX,
                combined: false,
                circulation: false,
                afb_mask: None,
                firmware: None,
                firmware_computed: c.firmware_computed,
                serial_number: None,
                production_year: None,
                production_week: None,
            })
            .collect();
        // `PatchErrorStateBusAddress`: with a cascade module, the first mixer module has no
        // error state of its own.
        if devices.iter().any(|d| d.dtid == dtid::KM)
            && let Some(mm) = devices
                .iter_mut()
                .find(|d| d.dtid == dtid::MM && d.index == 1)
        {
            mm.error_state_bus_address = None;
        }
        Self {
            gateway_firmware: identification.gateway_firmware,
            candidates: &identification.candidates,
            devices,
            values,
            bms: [None; 8],
            added: Vec::new(),
            heat_generators: [None; 6],
            bm0_master: false,
            dfb0: None,
            mixer_module_exists: identification.mixer_module_addresses > 0,
            km_exists: false,
            km_config: 0,
        }
    }

    fn finish(mut self) -> Topology {
        self.devices.append(&mut self.added);
        Topology {
            gateway_firmware: self.gateway_firmware,
            devices: merge(self.devices),
            bm0_master: self.bm0_master,
            dfb0: self.dfb0,
        }
    }

    /// Preflight value of device `i` as `int?` (`FindDependentParameterValueAsInteger`).
    fn int(&self, i: usize, infonumber: u16) -> Option<i32> {
        self.values
            .get(&(self.devices[i].read_bus_address, infonumber))
            .and_then(as_int)
    }

    /// Indices of the (non-virtual) devices of a type that are not visible yet, in order.
    fn pending(&self, device_type: DeviceType) -> Vec<usize> {
        (0..self.devices.len())
            .filter(|&i| !self.devices[i].visible && self.devices[i].device_type == device_type)
            .collect()
    }

    fn bus_device(&self, i: usize) -> Option<super::identify::BusDevice> {
        match self.devices[i].source {
            Some(Source::Bus(b)) => Some(b),
            _ => None,
        }
    }

    fn room_controllers(&mut self) {
        let mut old_bms = Vec::new();
        let mut bm_2s = Vec::new();
        for i in self.pending(DeviceType::Bm) {
            let index = self.devices[i].index;
            let slot = usize::from(index);
            match self.devices[i].dtid {
                dtid::BM => {
                    let value = self.int(i, 755);
                    let expected = self.candidates[i].infonumber_value;
                    if (value.is_some() && value == expected) || (index == 0 && value.is_none()) {
                        self.devices[i].visible = true;
                        self.bms[slot] = Some(dtid::BM);
                        old_bms.push(i);
                    }
                }
                dtid::BM_2 => {
                    self.devices[i].visible = true;
                    self.bms[slot] = Some(dtid::BM_2);
                    bm_2s.push(i);
                    let firmware = self.int(i, 10185).unwrap_or_else(|| {
                        let revision = self
                            .values
                            .get(&(self.devices[i].read_bus_address, 10165))
                            .and_then(as_decimal);
                        if revision.is_some() { 120 } else { 110 }
                    });
                    self.devices[i].firmware = Some(firmware);
                    self.devices[i].firmware_computed = Some(i64::from(firmware));
                    if index == 0 {
                        self.devices[i].afb_mask = self.afb_mask(i);
                    }
                }
                dtid::RM_2 => {
                    self.devices[i].visible = true;
                    self.bms[slot] = Some(dtid::RM_2);
                    self.bm0_master = true;
                }
                dtid::DFB => {
                    let firmware = self.int(i, 10185);
                    self.devices[i].firmware = firmware;
                    self.devices[i].firmware_computed = firmware.map(i64::from);
                    if self.int(i, 9029) == Some(1) {
                        self.dfb0 = Some(index);
                    }
                    self.devices[i].visible = true;
                    self.bms[slot] = Some(dtid::DFB);
                }
                _ => {}
            }
        }
        if !self.bm0_master {
            self.bm0_master = self.bm0_master_mode(&old_bms, &bm_2s);
        }
    }

    /// Bit 0 ← 10163 & 0x4000, bit 1 ← 10163 & 0x8000, bits 2..7 ← bits 0..5 of 10162.
    fn afb_mask(&self, i: usize) -> Option<u32> {
        let mut mask = 0u32;
        if let Some(v) = self.int(i, 10163) {
            if v & 0x4000 != 0 {
                mask |= 1;
            }
            if v & 0x8000 != 0 {
                mask |= 2;
            }
        }
        if let Some(v) = self.int(i, 10162) {
            for bit in 0..=5 {
                if v & (1 << bit) != 0 {
                    mask |= 4 << bit;
                }
            }
        }
        (mask != 0).then_some(mask)
    }

    /// `CalculateBM0MasterMode`.
    fn bm0_master_mode(&self, old_bms: &[usize], bm_2s: &[usize]) -> bool {
        if !old_bms.is_empty() {
            return old_bms.len() == 1;
        }
        let Some(&master) = bm_2s.iter().find(|&&i| self.devices[i].index == 0) else {
            return false;
        };
        let Some(firmware) = self.devices[master].firmware else {
            return false;
        };
        if firmware < 200 {
            return bm_2s.len() == 1;
        }
        if bm_2s.len() > 1 {
            return false;
        }
        match self.int(master, 10812) {
            None => false,
            Some(simple_mode) if simple_mode > 0 => true,
            Some(_) => self.int(master, 10130).is_some_and(|v| v > 0),
        }
    }

    fn solar_modules(&mut self) {
        for i in 0..self.devices.len() {
            if self.devices[i].visible {
                continue;
            }
            match self.devices[i].device_type {
                DeviceType::Sm1 => {
                    self.devices[i].visible = true;
                    self.devices[i].installation_config_index = 1;
                }
                DeviceType::Sm2 => {
                    self.devices[i].visible = true;
                    if let Some(v) = self.int(i, 961) {
                        if SM2_CIRCULATION.contains(&v) {
                            self.devices[i].circulation = true;
                        }
                        self.devices[i].installation_config_index = v;
                    }
                    if self.devices[i].circulation && self.has_bm_2_0() {
                        self.add_virtual(
                            true,
                            1,
                            dtid::ZIRKULATION_SOLAR,
                            DeviceType::ZirkSolar,
                            dtid::BM_2,
                            0,
                        );
                    }
                }
                _ => {}
            }
        }
    }

    fn heat_generators(&mut self) {
        for i in self.pending(DeviceType::Hg) {
            // Phase A template; a heat pump placeholder keeps the placeholder here.
            let template = self.candidates[i].dtid;
            let index = self.devices[i].index;
            self.circulation_check(i, template);
            if self.heat_pump(i, template, index) {
                continue;
            }
            if let Some(slot) = self.heat_generators.get_mut(usize::from(index)) {
                *slot = Some(template);
            }
            if index > 1 {
                // An unresolved heat pump placeholder becomes visible here without a
                // configuration, as in the official client (which logs an error).
                self.devices[i].visible = true;
                if let Some(config) = secondary_heat_generator_config(template) {
                    self.devices[i].installation_config_index = config;
                }
                continue;
            }
            let table = match template {
                dtid::CGB_2 => &CGB_2,
                dtid::MGK_2 | dtid::CGB_2_3855 | dtid::CGB_2_75100 => &MGK_2,
                dtid::TOB | dtid::COB_2 | dtid::TGB_2 => &TOB,
                dtid::CGB => &CGB,
                dtid::COB => &COB,
                dtid::CGG_2 | dtid::CGU_2 => &CGG_2,
                dtid::R1_2 => &R1_2,
                dtid::R3 => &R3,
                dtid::R21 => &R21,
                dtid::FGB => &FGB,
                dtid::CGG_3 => {
                    self.devices[i].visible = true;
                    self.cgg_3(i, template, index);
                    continue;
                }
                // Unresolved heat pump placeholder: the official client logs an error and
                // leaves the device invisible.
                _ => continue,
            };
            self.devices[i].visible = true;
            self.apply_table(i, table, template, index);
            if template == dtid::FGB && self.int(i, 10076) == Some(1) {
                self.add_dhk(template, index);
            }
        }
    }

    fn apply_table(&mut self, i: usize, table: &Table, host: u32, host_index: u8) {
        let inputs: Vec<Option<i32>> = table.inputs.iter().map(|&n| self.int(i, n)).collect();
        let Some(row) = table.rows.iter().find(|r| {
            r.when
                .iter()
                .zip(&inputs)
                .all(|(pat, value)| pat.matches(*value))
        }) else {
            self.devices[i].installation_config_index = table.fallback;
            return;
        };
        self.devices[i].installation_config_index = row.config;
        if row.system_hot_water {
            self.devices[i].system_hot_water_storage_index = 0;
        }
        if row.combined {
            self.devices[i].combined = true;
        }
        self.run(i, row.acts, host, host_index);
    }

    /// Runs the actions of a table row for device `i`.
    fn run(&mut self, i: usize, acts: &[Act], host: u32, host_index: u8) {
        for act in acts {
            match act {
                Dhk => self.add_dhk(host, host_index),
                DhkUnlessMixerModule => {
                    if !self.mixer_module_exists {
                        self.add_dhk(host, host_index);
                    }
                }
                WwSystem => self.add_ww_system(host, host_index),
                Mk => self.add_mk(host_index, host, host_index),
                HotWater => self.hot_water(i, host, host_index),
            }
        }
    }

    /// CGG-3 by 10075 and 10076.
    fn cgg_3(&mut self, i: usize, template: u32, index: u8) {
        let hot_water = self.int(i, 10075);
        let heating = self.int(i, 10076);
        let Some(base @ 1..=5) = hot_water else {
            self.devices[i].installation_config_index = 4;
            return;
        };
        // 10076: 1 → base with DHK, 12 → base + 5 with DHK, anything else → base.
        let (config, dhk) = match heating {
            Some(1) => (base, true),
            Some(12) => (base + 5, true),
            _ => (base, false),
        };
        self.devices[i].installation_config_index = config;
        if dhk {
            self.add_dhk(template, index);
        }
        match base {
            1 | 2 => {
                self.devices[i].combined = true;
                self.add_ww_system(template, index);
            }
            3 | 5 => {
                self.devices[i].system_hot_water_storage_index = 0;
                self.add_ww_system(template, index);
            }
            _ => {}
        }
    }

    /// `DoHgCirculationCheck`, by the phase A template.
    fn circulation_check(&mut self, i: usize, template: u32) {
        let infonumbers: &[u16] = match template {
            dtid::TEMPORARY_BWS_1_BWL_1_BWW_1 => &[6004],
            dtid::BWL_1S => &[12002],
            dtid::CHA | dtid::FHA => &[13002, 13004, 13006],
            dtid::CGB_2
            | dtid::MGK_2
            | dtid::TOB
            | dtid::COB_2
            | dtid::CGB_2_3855
            | dtid::CGB_2_75100
            | dtid::TGB_2 => &[2751, 10804, 10805],
            dtid::FGB => &[],
            _ => &[2751],
        };
        if infonumbers
            .iter()
            .any(|&n| matches!(self.int(i, n), Some(1..=3)))
        {
            self.devices[i].circulation = true;
        }
    }

    /// `DoSpecialHeatPumpConfiguration`; true when the device is done.
    fn heat_pump(&mut self, i: usize, phase_a_template: u32, index: u8) -> bool {
        let template = self.devices[i].dtid;
        match template {
            dtid::TEMPORARY_BWS_1_BWL_1_BWW_1 => {
                let resolved = match self.int(i, 6118) {
                    Some(1..=11) => Some(dtid::BWS_1),
                    Some(12..=22) => Some(dtid::BWL_1),
                    Some(23..=27) => Some(dtid::BWW_1),
                    _ => None,
                };
                if let Some(resolved) = resolved {
                    self.devices[i].dtid = resolved;
                    return self.heat_pump(i, resolved, index);
                }
            }
            dtid::BWS_1 | dtid::BWL_1 | dtid::BWW_1 => {
                self.devices[i].visible = true;
                let value = self.int(i, 6000);
                let row = BWS_1
                    .iter()
                    .find(|r| Some(r.0) == value && !(r.3 && template == dtid::BWL_1));
                self.pump_config(i, row, 3, phase_a_template, index);
            }
            dtid::BWL_1S => {
                self.devices[i].visible = true;
                let row = match self.int(i, 10871) {
                    None => {
                        let value = self.int(i, 12000);
                        // 12000 knows the values 0..=10 only.
                        BWL_1S[..11].iter().find(|r| Some(r.0) == value)
                    }
                    value => BWL_1S.iter().find(|r| Some(r.0) == value),
                };
                self.pump_config(i, row, 2, phase_a_template, index);
            }
            dtid::CHA | dtid::FHA => {
                self.devices[i].visible = true;
                let value = self.int(i, 13081);
                let row = CHA.iter().find(|r| Some(r.0) == value);
                self.pump_config(i, row, 2, phase_a_template, index);
            }
            _ => {}
        }
        self.devices[i].installation_config_index > 0
    }

    fn pump_config(
        &mut self,
        i: usize,
        row: Option<&PumpRow>,
        fallback: i32,
        host: u32,
        index: u8,
    ) {
        let Some(&(_, config, dhk, _)) = row else {
            self.devices[i].installation_config_index = fallback;
            return;
        };
        self.devices[i].installation_config_index = config;
        if dhk {
            self.add_dhk(host, index);
        }
        // `DoHeatPumpHotwaterConfig`
        let config_mask = self.bus_device(i).map_or(0, |b| b.config);
        if config_mask & 0x40 != 0 {
            self.devices[i].system_hot_water_storage_index = 0;
            self.add_ww_system(host, index);
        }
    }

    /// Ventilation and Modbus devices are always part of the installation.
    fn always_visible(&mut self) {
        for d in &mut self.devices {
            if matches!(
                d.device_type,
                DeviceType::Cwl | DeviceType::Modbus | DeviceType::ModbusBloc
            ) {
                d.visible = true;
            }
        }
    }

    fn cascade_modules(&mut self) {
        for i in self.pending(DeviceType::Km) {
            let Some(value) = self.int(i, 2593) else {
                continue;
            };
            self.devices[i].visible = true;
            self.km_exists = true;
            self.km_config = self.km_configuration(i, value);
        }
    }

    /// `CreateKMConfigOnInfonumber`.
    fn km_configuration(&mut self, i: usize, value: i32) -> i32 {
        let (config, acts): (i32, &[Act]) = match value {
            1 => (1, &[Mk, HotWater]),
            2 | 5 | 7 | 8 | 14 => (value, &[Mk]),
            3 => (3, &[Dhk, Mk]),
            4 | 10 | 16 => (value, &[HotWater]),
            6 | 9 => (value, &[Dhk]),
            11..=13 => (value, &[]),
            15 => (15, &[Dhk, HotWater]),
            _ => (11, &[]),
        };
        self.devices[i].installation_config_index = config;
        let (template, index) = (self.devices[i].dtid, self.devices[i].index);
        self.run(i, acts, template, index);
        config
    }

    fn mixer_modules(&mut self) {
        for i in self.pending(DeviceType::Mm) {
            let host = self.mixer_module_host(i);
            if let Some(host) = host {
                let d = &mut self.devices[i];
                d.visible = true;
                d.index = 1;
                d.host_dtid = Some(host);
                d.host_index = 1;
                if host == dtid::KM {
                    d.installation_config_index = self.km_config;
                } else {
                    d.installation_config_index = 8;
                    self.add_mk(1, host, 1);
                }
                continue;
            }
            let Some(value) = self.int(i, 2593) else {
                continue;
            };
            self.mm_configuration(i, value);
            let d = &mut self.devices[i];
            d.visible = true;
            d.host_dtid = Some(dtid::MM);
            d.host_index = d.index;
        }
    }

    /// The device a mixer module at 0x51 belongs to, by its device id and revision.
    fn mixer_module_host(&self, i: usize) -> Option<u32> {
        let bus = self.bus_device(i)?;
        if bus.bus_address != metadata::MM1_READ_ADDRESS {
            return None;
        }
        if bus.device_id == device_id::KM
            || (bus.device_id == device_id::MM_OR_KM
                && metadata::KM_SOFTWARE_REVISIONS.contains(&bus.software_revision))
        {
            return Some(dtid::KM);
        }
        match bus.device_id {
            device_id::MM_ON_R3 => Some(dtid::R3),
            device_id::BWS_1_BWL_1_BWW_1 => Some(dtid::BWS_1),
            // Unreachable: phase A does not accept device id 0x25 at a mixer module
            // address. Kept to mirror the official client.
            device_id::BWL_1S => Some(dtid::BWL_1S),
            _ => None,
        }
    }

    /// `CreateMMConfigOnInfonumber`.
    fn mm_configuration(&mut self, i: usize, value: i32) {
        let (template, index) = (self.devices[i].dtid, self.devices[i].index);
        let (config, acts): (i32, &[Act]) = match value {
            1 => (1, &[Mk, HotWater]),
            2 | 4 | 7 | 8 => (value, &[Mk]),
            3 => (3, &[Dhk, Mk]),
            5 | 11 => (value, &[]),
            6 => {
                let hg1 = self.heat_generators[1];
                let dhk = !self.km_exists
                    && match index {
                        1 => matches!(hg1, Some(dtid::R1_2 | dtid::R21)),
                        2 => hg1 == Some(dtid::R3),
                        _ => false,
                    };
                (6, if dhk { &[Dhk] } else { &[] })
            }
            9 => (9, &[Dhk]),
            10 => (10, &[HotWater]),
            _ => (5, &[]),
        };
        self.devices[i].installation_config_index = config;
        self.run(i, acts, template, index);
    }

    fn has_bm(&self, index: u8) -> bool {
        self.bms
            .get(usize::from(index))
            .is_some_and(Option::is_some)
    }

    fn has_bm_2_0(&self) -> bool {
        self.bms[0] == Some(dtid::BM_2)
    }

    /// Hot-water storage of a mixer or cascade module.
    fn hot_water(&mut self, i: usize, host: u32, index: u8) {
        if self.has_bm(index) || self.has_bm_2_0() {
            self.devices[i].hot_water_storage_index = i32::from(index);
            if self.has_bm_2_0() {
                self.add_virtual(true, index, dtid::WW_BM_2, DeviceType::Ww, host, index);
            }
        } else {
            self.devices[i].system_hot_water_storage_index = i32::from(index);
        }
    }

    /// `AddDHKIfBM0Exists`
    fn add_dhk(&mut self, host: u32, host_index: u8) {
        let (bm_2, template) = match self.bms[0] {
            Some(dtid::BM) => (false, dtid::DHK),
            Some(dtid::BM_2) => (true, dtid::DHK_BM_2),
            Some(dtid::RM_2) => (true, dtid::DHK_RM_2),
            _ => return,
        };
        self.add_virtual(bm_2, 0, template, DeviceType::Dhk, host, host_index);
    }

    /// `AddWWSystemIfBM_2_0_Exists`
    fn add_ww_system(&mut self, host: u32, host_index: u8) {
        let template = match self.bms[0] {
            Some(dtid::BM_2) => dtid::WWSYSTEM_BM_2,
            Some(dtid::RM_2) => dtid::WWSYSTEM_RM_2,
            _ => return,
        };
        self.add_virtual(true, 0, template, DeviceType::WwSystem, host, host_index);
    }

    /// `AddMKIfBM0Exists`: with an old BM or an RM-2 at index 0 the old-style circuit on the
    /// BM address table, with a BM-2 the BM-2 circuit.
    fn add_mk(&mut self, index: u8, host: u32, host_index: u8) {
        let Some(bm0) = self.bms[0] else {
            return;
        };
        let bm_2 = bm0 == dtid::BM_2;
        let template = if bm_2 { dtid::MK_BM_2 } else { dtid::MK };
        self.add_virtual(bm_2, index, template, DeviceType::Mk, host, host_index);
    }

    /// `CreateVirtualDevice`
    fn add_virtual(
        &mut self,
        bm_2: bool,
        index: u8,
        template: u32,
        device_type: DeviceType,
        host: u32,
        host_index: u8,
    ) {
        // The official client indexes an array here; indices are 0..=7 by construction.
        let Some(address) = metadata::heating_circuit_address(bm_2, index) else {
            return;
        };
        self.added.push(TopologyDevice {
            dtid: template,
            device_type,
            index,
            read_bus_address: address.read,
            write_bus_address: address.write,
            error_state_bus_address: None,
            source: None,
            visible: true,
            host_dtid: Some(host),
            host_index,
            installation_config_index: 0,
            hot_water_storage_index: NO_INDEX,
            system_hot_water_storage_index: NO_INDEX,
            combined: false,
            circulation: false,
            afb_mask: None,
            firmware: None,
            firmware_computed: None,
            serial_number: None,
            production_year: None,
            production_week: None,
        });
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use rust_decimal::Decimal;

    use super::*;
    use crate::detect::identify::{BusDevice, SystemConfig, identify};
    use crate::detect::template::name_of;
    use crate::value::Value;

    pub(crate) fn bus(ba: u8, did: u8, sv: u8, sr: u8, cfg: u16) -> BusDevice {
        BusDevice {
            bus_address: ba,
            device_id: did,
            software_version: sv,
            software_revision: sr,
            config: cfg,
        }
    }

    pub(crate) fn values(v: &[(u8, u16, i64)]) -> PreflightValues {
        v.iter()
            .map(|&(ba, inf, val)| ((ba, inf), Value::Number(Decimal::from(val))))
            .collect()
    }

    pub(crate) fn topology(devices: &[BusDevice], v: &[(u8, u16, i64)]) -> Topology {
        let id = identify(&SystemConfig {
            gateway_firmware: 450,
            bus_devices: devices.to_vec(),
            modbus_devices: vec![],
        });
        build(&id, &values(v))
    }

    /// Visible devices as (template name, index).
    fn visible(t: &Topology) -> Vec<(String, u8)> {
        t.visible()
            .map(|d| (name_of(d.dtid).unwrap_or("?").to_owned(), d.index))
            .collect()
    }

    fn device(t: &Topology, template: u32, index: u8) -> &TopologyDevice {
        t.visible()
            .find(|d| d.dtid == template && d.index == index)
            .expect("device")
    }

    pub(crate) fn reference_devices() -> Vec<BusDevice> {
        vec![
            bus(0x08, 0x21, 0x70, 0x01, 0x405A),
            bus(0x35, 0x20, 0x02, 0x04, 0xC000),
            bus(0x51, 0x14, 0x02, 0x08, 0x10),
        ]
    }

    pub(crate) const REFERENCE_VALUES: &[(u8, u16, i64)] = &[
        (0x08, 10033, 1),
        (0x08, 10075, 3),
        (0x08, 2751, 0),
        (0x08, 10804, 0),
        (0x08, 10805, 0),
        (0x51, 2593, 8),
        (0x35, 10185, 330),
        (0x35, 10165, 0),
        (0x35, 10163, 258),
        (0x35, 10162, 0),
        (0x35, 10920, 0),
        (0x35, 10812, 0),
        (0x35, 10130, 1),
    ];

    #[test]
    fn reference_installation() {
        let t = topology(&reference_devices(), REFERENCE_VALUES);
        let mut got = visible(&t);
        got.sort();
        let mut want: Vec<(String, u8)> = [
            ("ISM", 0),
            ("BM-2", 0),
            ("CGB-2", 1),
            ("MM", 1),
            ("WWSystem_BM-2", 0),
            ("MK_BM-2", 1),
        ]
        .iter()
        .map(|(n, i)| ((*n).to_owned(), *i))
        .collect();
        want.sort();
        assert_eq!(got, want);
        assert!(t.bm0_master);
        assert_eq!(t.dfb0, None);

        let bm = device(&t, dtid::BM_2, 0);
        assert_eq!(bm.firmware, Some(330));
        assert_eq!(bm.firmware_computed, Some(330));
        assert_eq!(bm.afb_mask, None);

        let hg = device(&t, dtid::CGB_2, 1);
        assert_eq!(hg.installation_config_index, 3);
        assert_eq!(hg.system_hot_water_storage_index, 0);
        assert!(!hg.circulation && !hg.combined);

        let ww = device(&t, dtid::WWSYSTEM_BM_2, 0);
        assert_eq!((ww.read_bus_address, ww.write_bus_address), (0x35, 0x30));
        assert_eq!((ww.host_dtid, ww.host_index), (Some(dtid::CGB_2), 1));
        assert_eq!(ww.source, None);

        let mm = device(&t, dtid::MM, 1);
        assert_eq!(mm.installation_config_index, 8);
        assert_eq!((mm.host_dtid, mm.host_index), (Some(dtid::MM), 1));

        let mk = device(&t, dtid::MK_BM_2, 1);
        assert_eq!((mk.read_bus_address, mk.write_bus_address), (0x85, 0x85));
        assert_eq!((mk.host_dtid, mk.host_index), (Some(dtid::MM), 1));
        assert_eq!(mk.device_type, DeviceType::Mk);
    }

    #[test]
    fn two_mixer_modules_give_two_mixed_circuits() {
        let mut devices = reference_devices();
        devices.push(bus(0x52, 0x14, 0x02, 0x08, 0x10));
        let mut v = REFERENCE_VALUES.to_vec();
        v.push((0x52, 2593, 8));
        let t = topology(&devices, &v);
        let mk2 = device(&t, dtid::MK_BM_2, 2);
        assert_eq!((mk2.read_bus_address, mk2.write_bus_address), (0x86, 0x86));
        assert_eq!((mk2.host_dtid, mk2.host_index), (Some(dtid::MM), 2));
        device(&t, dtid::MK_BM_2, 1);
        device(&t, dtid::MM, 2);
    }

    #[test]
    fn mixer_module_config_1_adds_hot_water_with_a_bm_2() {
        let t = topology(
            &reference_devices(),
            &[
                (0x51, 2593, 1),
                (0x35, 10185, 330),
                (0x08, 10033, 0),
                (0x08, 10075, 0),
            ],
        );
        let mm = device(&t, dtid::MM, 1);
        assert_eq!(mm.hot_water_storage_index, 1);
        assert_eq!(mm.system_hot_water_storage_index, -1);
        let ww = device(&t, dtid::WW_BM_2, 1);
        assert_eq!(
            (ww.read_bus_address, ww.device_type),
            (0x85, DeviceType::Ww)
        );
        device(&t, dtid::MK_BM_2, 1);
        // CGB-2 with 0/0 adds the direct heating circuit.
        let dhk = device(&t, dtid::DHK_BM_2, 0);
        assert_eq!((dhk.host_dtid, dhk.host_index), (Some(dtid::CGB_2), 1));
    }

    #[test]
    fn mixer_module_config_1_without_bm_is_system_hot_water() {
        let t = topology(&[bus(0x51, 0x14, 2, 8, 0)], &[(0x51, 2593, 1)]);
        let mm = device(&t, dtid::MM, 1);
        assert_eq!(mm.system_hot_water_storage_index, 1);
        assert_eq!(mm.hot_water_storage_index, -1);
        assert_eq!(visible(&t).len(), 2);
    }

    #[test]
    fn mixer_module_without_2593_stays_invisible() {
        let t = topology(&[bus(0x52, 0x14, 2, 8, 0)], &[]);
        assert_eq!(visible(&t), vec![("ISM".to_owned(), 0)]);
    }

    #[test]
    fn mixer_module_configs() {
        // (2593, config index, DHK, MK)
        for (value, cfg, dhk, mk) in [
            (2, 2, false, true),
            (3, 3, true, true),
            (4, 4, false, true),
            (5, 5, false, false),
            (7, 7, false, true),
            (9, 9, true, false),
            (11, 11, false, false),
            (42, 5, false, false),
        ] {
            let t = topology(
                &[bus(0x35, 0x20, 2, 4, 0), bus(0x52, 0x14, 2, 8, 0)],
                &[(0x52, 2593, value), (0x35, 10185, 150)],
            );
            assert_eq!(device(&t, dtid::MM, 2).installation_config_index, cfg);
            assert_eq!(
                t.visible().any(|d| d.dtid == dtid::DHK_BM_2),
                dhk,
                "{value}"
            );
            assert_eq!(t.visible().any(|d| d.dtid == dtid::MK_BM_2), mk, "{value}");
        }
    }

    #[test]
    fn virtual_device_added_twice_is_merged_into_the_last_copy() {
        // CGB-2 with 0/5 adds the direct heating circuit, MM configuration 9 adds it again.
        // `FinishBusconfig` keeps one device per (read address, type, template) at the
        // position of the first copy, with the properties of the last one.
        let v = [
            (0x08, 10033, 0),
            (0x08, 10075, 5),
            (0x51, 2593, 9),
            (0x35, 10185, 330),
        ];
        let t = topology(&reference_devices(), &v);
        let dhk: Vec<_> = t
            .devices
            .iter()
            .filter(|d| d.dtid == dtid::DHK_BM_2)
            .collect();
        assert_eq!(dhk.len(), 1);
        assert_eq!((dhk[0].host_dtid, dhk[0].host_index), (Some(dtid::MM), 1));
        // The DHK came before the hot-water device of the heat generator and stays there.
        let position = |template| t.devices.iter().position(|d| d.dtid == template);
        assert!(position(dtid::DHK_BM_2) < position(dtid::WWSYSTEM_BM_2));
    }

    #[test]
    fn mixer_module_config_6_adds_direct_circuit_for_r1_2() {
        let devices = [
            bus(0x35, 0x20, 2, 4, 0),
            bus(0x08, 0x11, 1, 0, 0),
            bus(0x51, 0x14, 2, 8, 0),
        ];
        let base = [(0x08, 104, 10), (0x08, 321, 1), (0x51, 2593, 6)];
        let t = topology(&devices, &base);
        let dhk: Vec<_> = t.visible().filter(|d| d.dtid == dtid::DHK_BM_2).collect();
        // R1-2 with 10/1 suppresses its own DHK because a mixer module exists; MM cfg 6 adds it.
        assert_eq!(dhk.len(), 1);
        assert_eq!(dhk[0].host_dtid, Some(dtid::MM));
    }

    #[test]
    fn cascade_module_configs_and_mixer_module_on_it() {
        let t = topology(
            &[
                bus(0x35, 0x20, 2, 4, 0),
                bus(0x15, 0x31, 1, 0, 0),
                bus(0x51, 0x31, 1, 0, 0),
            ],
            &[(0x15, 2593, 15), (0x35, 10185, 150)],
        );
        let km = device(&t, dtid::KM, 1);
        assert_eq!(km.installation_config_index, 15);
        assert_eq!(km.hot_water_storage_index, 1);
        assert_eq!(km.host_dtid, None);
        device(&t, dtid::DHK_BM_2, 0);
        let ww = device(&t, dtid::WW_BM_2, 1);
        assert_eq!(ww.host_dtid, Some(dtid::KM));
        // The mixer module on the cascade module takes its configuration.
        let mm = device(&t, dtid::MM, 1);
        assert_eq!(mm.installation_config_index, 15);
        assert_eq!((mm.host_dtid, mm.host_index), (Some(dtid::KM), 1));
        assert!(!t.visible().any(|d| d.dtid == dtid::MK_BM_2));

        for (value, cfg) in [
            (1, 1),
            (6, 6),
            (11, 11),
            (12, 12),
            (13, 13),
            (16, 16),
            (99, 11),
        ] {
            let t = topology(&[bus(0x15, 0x31, 1, 0, 0)], &[(0x15, 2593, value)]);
            assert_eq!(device(&t, dtid::KM, 1).installation_config_index, cfg);
        }
        // Without 2593 the cascade module stays invisible.
        let t = topology(&[bus(0x15, 0x31, 1, 0, 0)], &[]);
        assert_eq!(visible(&t).len(), 1);
    }

    #[test]
    fn mixer_module_on_r3_and_heat_pump() {
        let t = topology(&[bus(0x35, 0x18, 1, 0, 0), bus(0x51, 0x12, 1, 0, 0)], &[]);
        let mm = device(&t, dtid::MM, 1);
        assert_eq!(mm.installation_config_index, 8);
        assert_eq!(mm.host_dtid, Some(dtid::R3));
        // An old BM at index 0 gives an old-style mixed circuit on the BM address table.
        let mk = device(&t, dtid::MK, 1);
        assert_eq!((mk.read_bus_address, mk.write_bus_address), (0x75, 0x70));
        assert_eq!(mk.host_dtid, Some(dtid::R3));

        let t = topology(&[bus(0x51, 0x1E, 1, 0, 0)], &[]);
        assert_eq!(device(&t, dtid::MM, 1).host_dtid, Some(dtid::BWS_1));
    }

    #[test]
    fn bm0_master_rules() {
        let bm2 = |ba| bus(ba, 0x20, 2, 4, 0);
        // fw < 200: exactly one BM-2.
        assert!(topology(&[bm2(0x35)], &[(0x35, 10185, 150)]).bm0_master);
        assert!(!topology(&[bm2(0x35), bm2(0x75)], &[(0x35, 10185, 150)]).bm0_master);
        // Without 10185 and 10165 the firmware is 110, with 10165 it is 120.
        let t = topology(&[bm2(0x35)], &[]);
        assert_eq!(device(&t, dtid::BM_2, 0).firmware, Some(110));
        assert!(t.bm0_master);
        let t = topology(&[bm2(0x35)], &[(0x35, 10165, 0)]);
        assert_eq!(device(&t, dtid::BM_2, 0).firmware, Some(120));
        // fw >= 200: also simple mode (10812) or program selector together (10130).
        assert!(!topology(&[bm2(0x35)], &[(0x35, 10185, 200), (0x35, 10812, 0)]).bm0_master);
        assert!(topology(&[bm2(0x35)], &[(0x35, 10185, 200), (0x35, 10812, 1)]).bm0_master);
        assert!(
            topology(
                &[bm2(0x35)],
                &[(0x35, 10185, 200), (0x35, 10812, 0), (0x35, 10130, 1)]
            )
            .bm0_master
        );
        // 10812 missing: false, even with 10130.
        assert!(!topology(&[bm2(0x35)], &[(0x35, 10185, 200), (0x35, 10130, 1)]).bm0_master);
        // No BM-2 at index 0.
        assert!(!topology(&[bm2(0x75)], &[(0x75, 10185, 150)]).bm0_master);
        // Old BMs: exactly one visible.
        assert!(topology(&[bus(0x35, 0x18, 1, 0, 0)], &[]).bm0_master);
        // RM-2 always.
        assert!(topology(&[bus(0x35, 0x38, 1, 0, 0)], &[]).bm0_master);
        // Nothing: false.
        assert!(!topology(&[], &[]).bm0_master);
    }

    #[test]
    fn old_bm_visibility_by_755() {
        let bm = |ba| bus(ba, 0x18, 1, 0, 0);
        // Index 0 without a value is visible; others need the expected value.
        let t = topology(
            &[bm(0x35), bm(0x75), bm(0xF5)],
            &[(0x75, 755, 1537), (0xF5, 755, 1)],
        );
        let got: Vec<u8> = t
            .visible()
            .filter(|d| d.dtid == dtid::BM)
            .map(|d| d.index)
            .collect();
        assert_eq!(got, vec![0, 1]);
        assert!(!t.bm0_master);
    }

    #[test]
    fn afb_mask_from_10163_and_10162() {
        let t = topology(
            &[bus(0x35, 0x20, 2, 4, 0)],
            &[(0x35, 10163, 0xC000), (0x35, 10162, 0b10_0001)],
        );
        assert_eq!(
            device(&t, dtid::BM_2, 0).afb_mask,
            Some(0b1 | 0b10 | 0b100 | 0b1000_0000)
        );
    }

    #[test]
    fn dfb_index_0_flag() {
        let t = topology(
            &[bus(0x75, 0x37, 0x1, 0x21, 0)],
            &[(0x75, 9029, 1), (0x75, 10185, 125)],
        );
        assert_eq!(t.dfb0, Some(1));
        let dfb = device(&t, dtid::DFB, 1);
        assert_eq!(
            (dfb.firmware, dfb.firmware_computed),
            (Some(125), Some(125))
        );
    }

    #[test]
    fn solar_module_circulation_adds_zirk_sol_with_bm_2() {
        let t = topology(
            &[bus(0x35, 0x20, 2, 4, 0), bus(0x76, 0x16, 1, 0, 0)],
            &[(0x76, 961, 9), (0x35, 10185, 150)],
        );
        let sm2 = device(&t, dtid::SM2, 0);
        assert!(sm2.circulation);
        assert_eq!(sm2.installation_config_index, 9);
        let zirk = device(&t, dtid::ZIRKULATION_SOLAR, 1);
        assert_eq!(
            (zirk.read_bus_address, zirk.host_dtid),
            (0x85, Some(dtid::BM_2))
        );

        let t = topology(&[bus(0x76, 0x15, 1, 0, 0)], &[]);
        assert_eq!(device(&t, dtid::SM1, 0).installation_config_index, 1);
    }

    #[test]
    fn heat_generators_beyond_index_1_get_fixed_configs() {
        let t = topology(
            &[
                bus(0x08, 0x21, 1, 0, 0),
                bus(0x18, 0x06, 1, 0, 0),
                bus(0x38, 0x1A, 1, 0, 0),
            ],
            &[(0x18, 2751, 2)],
        );
        assert_eq!(device(&t, dtid::CGB_2, 1).installation_config_index, 1);
        let cgb = device(&t, dtid::CGB, 2);
        assert_eq!(cgb.installation_config_index, 2);
        assert!(cgb.circulation);
        assert_eq!(device(&t, dtid::COB, 3).installation_config_index, 8);
    }

    #[test]
    fn cgb_2_config_table() {
        // (10033, 10075, config index, system hot water, combined, DHK, WWSystem)
        for (a, b, cfg, shw, combined, dhk, wws) in [
            (0, 0, 1, false, false, true, false),
            (0, 5, 2, true, false, true, true),
            (0, 1, 4, false, true, true, true),
            (4, 0, 1, false, false, false, false),
            (2, 6, 7, true, false, false, true),
            (0, 4, 10, false, true, true, true),
            (6, 4, 17, false, true, true, true),
            (9, 9, 1, false, false, false, false),
        ] {
            let t = topology(
                &[bus(0x35, 0x20, 2, 4, 0), bus(0x08, 0x21, 1, 0, 0)],
                &[(0x08, 10033, a), (0x08, 10075, b), (0x35, 10185, 150)],
            );
            let hg = device(&t, dtid::CGB_2, 1);
            assert_eq!(hg.installation_config_index, cfg, "{a}/{b}");
            assert_eq!(hg.system_hot_water_storage_index == 0, shw, "{a}/{b}");
            assert_eq!(hg.combined, combined, "{a}/{b}");
            assert_eq!(
                t.visible().any(|d| d.dtid == dtid::DHK_BM_2),
                dhk,
                "{a}/{b}"
            );
            assert_eq!(
                t.visible().any(|d| d.dtid == dtid::WWSYSTEM_BM_2),
                wws,
                "{a}/{b}"
            );
        }
    }

    #[test]
    fn other_heat_generator_tables() {
        let case = |did: u8, v: &[(u16, i64)]| {
            let mut values: Vec<(u8, u16, i64)> = v.iter().map(|&(i, x)| (0x08, i, x)).collect();
            values.push((0x35, 10185, 150));
            topology(
                &[bus(0x35, 0x20, 2, 4, 0), bus(0x08, did, 1, 0, 0)],
                &values,
            )
        };
        let cfg = |t: &Topology| {
            t.visible()
                .find(|d| d.index == 1)
                .map(|d| d.installation_config_index)
        };
        // TOB: 10075=3, 10033=2 → 7
        assert_eq!(cfg(&case(0x23, &[(10075, 3), (10033, 2)])), Some(7));
        // MGK-2: 10075=6, 10033=6 → 8
        assert_eq!(cfg(&case(0x22, &[(10075, 6), (10033, 6)])), Some(8));
        // CGB: 16=96 → 1 combined
        let t = case(0x06, &[(16, 96)]);
        assert_eq!(cfg(&t), Some(1));
        assert!(t.visible().any(|d| d.dtid == dtid::DHK_BM_2));
        // COB: 16=0, 321=1, 2651 missing → 8 (null != 7)
        assert_eq!(cfg(&case(0x1A, &[(16, 0), (321, 1)])), Some(8));
        assert_eq!(cfg(&case(0x1A, &[(16, 0), (321, 1), (2651, 7)])), Some(4));
        // CGG-2: 377=16, 321=2 → 6
        assert_eq!(cfg(&case(0x1D, &[(377, 16), (321, 2)])), Some(6));
        // R21 reuses 90 for its config 5, like the official client.
        assert_eq!(cfg(&case(0x13, &[(104, 90), (321, 2)])), Some(5));
        assert_eq!(cfg(&case(0x13, &[(104, 78), (321, 2)])), Some(2));
        // FGB: 10075=2 → 2 combined; 10076=1 adds the DHK.
        let t = case(0x26, &[(10075, 2), (10076, 1)]);
        assert_eq!(cfg(&t), Some(2));
        assert!(t.visible().any(|d| d.dtid == dtid::DHK_BM_2));
        // CGG-3: 10075=3, 10076=12 → 8, system hot water.
        let t = case(0x32, &[(10075, 3), (10076, 12)]);
        assert_eq!(cfg(&t), Some(8));
        assert!(t.visible().any(|d| d.dtid == dtid::WWSYSTEM_BM_2));
    }

    #[test]
    fn heat_pumps() {
        // Placeholder resolved by 6118: 15 → BWL-1; 6000=3 is excluded for BWL-1 → 3.
        let t = topology(
            &[bus(0x08, 0x1E, 1, 0, 0x40)],
            &[(0x08, 6118, 15), (0x08, 6000, 3), (0x08, 6004, 2)],
        );
        let hp = device(&t, dtid::BWL_1, 1);
        assert_eq!(hp.installation_config_index, 3);
        assert!(hp.circulation);
        assert_eq!(hp.system_hot_water_storage_index, -1);

        // BWS-1 with 6000=0: config 1, DHK and system hot water (cfg & 0x40) with a BM-2.
        let t = topology(
            &[bus(0x35, 0x20, 2, 4, 0), bus(0x08, 0x1E, 1, 0, 0x40)],
            &[(0x08, 6118, 3), (0x08, 6000, 0), (0x35, 10185, 150)],
        );
        let hp = device(&t, dtid::BWS_1, 1);
        assert_eq!(hp.installation_config_index, 1);
        assert_eq!(hp.system_hot_water_storage_index, 0);
        assert_eq!(
            device(&t, dtid::WWSYSTEM_BM_2, 0).host_dtid,
            Some(dtid::BWS_1)
        );
        device(&t, dtid::DHK_BM_2, 0);

        // Unresolved placeholder at index 1 stays invisible.
        let t = topology(&[bus(0x08, 0x1E, 1, 0, 0)], &[]);
        assert_eq!(visible(&t).len(), 1);

        // BWL-1S: 10871 wins over 12000.
        let t = topology(
            &[bus(0x08, 0x25, 1, 0, 0)],
            &[(0x08, 12000, 0), (0x08, 10871, 11)],
        );
        assert_eq!(device(&t, dtid::BWL_1S, 1).installation_config_index, 12);
        // CHA: 13081=2 → 3; circulation from 13004.
        let t = topology(
            &[bus(0x08, 0x29, 1, 0, 0)],
            &[(0x08, 13081, 2), (0x08, 13004, 1)],
        );
        let cha = device(&t, dtid::CHA, 1);
        assert_eq!(cha.installation_config_index, 3);
        assert!(cha.circulation);
    }

    #[test]
    fn ventilation_and_gateway_are_always_visible() {
        let t = topology(&[bus(0x3C, 0x50, 1, 0, 0x21)], &[]);
        let cwl = device(&t, dtid::CWL_2, 0);
        assert_eq!(cwl.installation_config_index, 1);
        device(&t, dtid::ISM, 0);
    }
}
