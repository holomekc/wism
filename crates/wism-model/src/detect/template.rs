//! Device template ids and device types as the official client knows them
//! (`DeviceTemplateId`, `DeviceType`, `DeviceTypeSortOrder`, `DeviceTemplateIdUtil`).
//!
//! Template ids are spaced by 10000; parameter ids of a template lie in `dtid..dtid + 10000`.

/// Device template ids (`DeviceTemplateId`).
pub mod dtid {
    /// Placeholder for heat pumps that phase C resolves to BWS-1, BWL-1 or BWW-1.
    pub const TEMPORARY_BWS_1_BWL_1_BWW_1: u32 = 1;
    pub const DHK: u32 = 10000;
    pub const MK: u32 = 20000;
    pub const BM: u32 = 30000;
    pub const MM: u32 = 40000;
    pub const KM: u32 = 50000;
    pub const SM1: u32 = 60000;
    pub const SM2: u32 = 70000;
    pub const CGB: u32 = 80000;
    pub const COB: u32 = 90000;
    pub const CGG_2: u32 = 100000;
    pub const CGU_2: u32 = 110000;
    pub const R1_2: u32 = 120000;
    pub const R3: u32 = 130000;
    pub const R21: u32 = 140000;
    pub const BWS_1: u32 = 150000;
    pub const BWL_1: u32 = 160000;
    pub const BWW_1: u32 = 170000;
    pub const CGB_2: u32 = 180000;
    pub const ISM: u32 = 190000;
    pub const MGK_2: u32 = 200000;
    pub const TOB: u32 = 210000;
    pub const BM_2: u32 = 220000;
    pub const CWL: u32 = 230000;
    pub const BWL_1S: u32 = 240000;
    pub const FGB: u32 = 250000;
    pub const ZIRKULATION_SOLAR: u32 = 260000;
    pub const CHA: u32 = 270000;
    pub const COB_2: u32 = 280000;
    pub const CGG_3: u32 = 290000;
    pub const DHK_BM_2: u32 = 340000;
    pub const WWSYSTEM_BM_2: u32 = 350000;
    pub const MK_BM_2: u32 = 360000;
    pub const WW_BM_2: u32 = 370000;
    pub const CGB_2_3855: u32 = 380000;
    pub const CWL_2: u32 = 390000;
    pub const RM_2: u32 = 400000;
    pub const DHK_RM_2: u32 = 410000;
    pub const WWSYSTEM_RM_2: u32 = 420000;
    pub const CGB_2_75100: u32 = 430000;
    pub const TGB_2: u32 = 440000;
    pub const DFB: u32 = 450000;
    pub const FHA: u32 = 460000;
    pub const MODBUS_WOLF_CLIMATE: u32 = 660000;
    pub const MODBUS_WOLF_HKVS: u32 = 670000;
    pub const MODBUS_WOLF_COOLING: u32 = 680000;
    pub const MODBUS_WOLF_POOL: u32 = 690000;
    pub const MODBUS_WOLF_BHKW: u32 = 700000;
    pub const MODBUS_WOLF_CKLPOOL: u32 = 710000;

    /// Template of a parameter (or converter) id.
    pub fn of_ptid(ptid: u32) -> u32 {
        ptid / 10000 * 10000
    }
}

/// Role of a device in the installation (`DeviceType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeviceType {
    /// Room/system controllers: BM, BM-2, RM-2, DFB.
    Bm,
    /// Heat generators (boilers, heat pumps).
    Hg,
    /// Direct heating circuit (virtual).
    Dhk,
    /// Mixed heating circuit (virtual).
    Mk,
    /// Mixer module.
    Mm,
    /// Cascade module.
    Km,
    Sm1,
    Sm2,
    /// The gateway itself.
    Gw,
    /// Hot-water circuit of a mixer module (virtual).
    Ww,
    /// System hot-water storage (virtual).
    WwSystem,
    /// Ventilation.
    Cwl,
    /// Solar circulation (virtual).
    ZirkSolar,
    Modbus,
    /// Modbus devices read as memory blocks.
    ModbusBloc,
}

impl DeviceType {
    /// Position in `DeviceTypeSortOrder`; devices are processed in this order.
    pub fn sort_order(self) -> u8 {
        match self {
            Self::Modbus => 0,
            Self::ModbusBloc => 1,
            Self::Hg => 2,
            Self::Bm => 3,
            Self::Km => 4,
            Self::Mm => 5,
            Self::Sm1 => 6,
            Self::Sm2 => 7,
            Self::Cwl => 8,
            Self::Gw => 9,
            Self::ZirkSolar => 10,
            Self::Dhk => 11,
            Self::Mk => 12,
            Self::WwSystem => 13,
            Self::Ww => 14,
        }
    }

    /// Name as used by the official client (`DeviceType.ToString()`).
    pub fn name(self) -> &'static str {
        match self {
            Self::Bm => "BM",
            Self::Hg => "HG",
            Self::Dhk => "DHK",
            Self::Mk => "MK",
            Self::Mm => "MM",
            Self::Km => "KM",
            Self::Sm1 => "SM1",
            Self::Sm2 => "SM2",
            Self::Gw => "GW",
            Self::Ww => "WW",
            Self::WwSystem => "WWSystem",
            Self::Cwl => "CWL",
            Self::ZirkSolar => "ZirkSolar",
            Self::Modbus => "Modbus",
            Self::ModbusBloc => "ModbusBloc",
        }
    }
}

/// Template names used by conditions (`DeviceTemplateIdUtil` text table).
const NAMES: &[(u32, &str)] = &[
    (dtid::DHK, "DHK_BM"),
    (dtid::MK, "MK_BM"),
    (dtid::BM, "BM"),
    (dtid::MM, "MM"),
    (dtid::KM, "KM"),
    (dtid::SM1, "SM1"),
    (dtid::SM2, "SM2"),
    (dtid::CGB, "CGB"),
    (dtid::COB, "COB"),
    (dtid::CGG_2, "CGG-2"),
    (dtid::CGU_2, "CGU-2"),
    (dtid::R1_2, "R1-2"),
    (dtid::R3, "R3"),
    (dtid::R21, "R21"),
    (dtid::BWS_1, "BWS-1"),
    (dtid::BWL_1, "BWL-1"),
    (dtid::BWW_1, "BWW-1"),
    (dtid::CGB_2, "CGB-2"),
    (dtid::ISM, "ISM"),
    (dtid::MGK_2, "MGK-2"),
    (dtid::TOB, "TOB"),
    (dtid::BM_2, "BM-2"),
    (dtid::BWL_1S, "BWL-1S"),
    (dtid::DHK_BM_2, "DHK_BM-2"),
    (dtid::WWSYSTEM_BM_2, "WWSystem_BM-2"),
    (dtid::MK_BM_2, "MK_BM-2"),
    (dtid::WW_BM_2, "WW_BM-2"),
    (dtid::CWL, "CWL"),
    (dtid::FGB, "FGB"),
    (dtid::ZIRKULATION_SOLAR, "ZirkSol_BM-2"),
    (dtid::CHA, "CHA"),
    (dtid::FHA, "FHA"),
    (dtid::COB_2, "COB-2"),
    (dtid::CGG_3, "CGG-3"),
    (dtid::CGB_2_3855, "CGB-2-3855"),
    (dtid::MODBUS_WOLF_CLIMATE, "WRS-K"),
    (dtid::MODBUS_WOLF_HKVS, "WRS-HKVS"),
    (dtid::MODBUS_WOLF_COOLING, "WRS-IK"),
    (dtid::MODBUS_WOLF_POOL, "WRS-K Pool"),
    (dtid::MODBUS_WOLF_BHKW, "WPS-BHKW"),
    (dtid::MODBUS_WOLF_CKLPOOL, "WRS-CKL Pool"),
    (dtid::CWL_2, "CWL-2"),
    (dtid::RM_2, "RM-2"),
    (dtid::DHK_RM_2, "DHK_RM-2"),
    (dtid::WWSYSTEM_RM_2, "WWSystem_RM-2"),
    (dtid::CGB_2_75100, "CGB-2-75100"),
    (dtid::TGB_2, "TGB-2"),
    (dtid::DFB, "DFB"),
];

/// Template id of a template name (`DeviceTemplateIdUtil.TryGetType`).
pub fn dtid_by_name(name: &str) -> Option<u32> {
    NAMES.iter().find(|(_, n)| *n == name).map(|(d, _)| *d)
}

/// Template name of a template id (`DeviceTemplateIdUtil.GetText`).
pub fn name_of(id: u32) -> Option<&'static str> {
    NAMES.iter().find(|(d, _)| *d == id).map(|(_, n)| *n)
}

/// Device type of a template (`DeviceTemplateIdUtil.GetDeviceType`); `None` where the official
/// client throws (ISM, RM-2 virtual devices are covered, the placeholder is not).
pub fn device_type_of(id: u32) -> Option<DeviceType> {
    use DeviceType::{
        Bm, Cwl, Dhk, Hg, Km, Mk, Mm, Modbus, ModbusBloc, Sm1, Sm2, Ww, WwSystem, ZirkSolar,
    };
    Some(match id {
        dtid::BM | dtid::BM_2 | dtid::RM_2 | dtid::DFB => Bm,
        dtid::DHK | dtid::DHK_BM_2 | dtid::DHK_RM_2 => Dhk,
        dtid::MK | dtid::MK_BM_2 => Mk,
        dtid::MM => Mm,
        dtid::KM => Km,
        dtid::CGB
        | dtid::CGB_2
        | dtid::CGG_2
        | dtid::CGU_2
        | dtid::COB
        | dtid::R1_2
        | dtid::R21
        | dtid::R3
        | dtid::FGB
        | dtid::BWS_1
        | dtid::BWL_1
        | dtid::BWW_1
        | dtid::MGK_2
        | dtid::CGB_2_3855
        | dtid::CGB_2_75100
        | dtid::TOB
        | dtid::BWL_1S
        | dtid::CGG_3
        | dtid::COB_2
        | dtid::CHA
        | dtid::FHA
        | dtid::TGB_2 => Hg,
        dtid::SM1 => Sm1,
        dtid::SM2 => Sm2,
        dtid::WW_BM_2 => Ww,
        dtid::WWSYSTEM_BM_2 | dtid::WWSYSTEM_RM_2 => WwSystem,
        dtid::CWL | dtid::CWL_2 => Cwl,
        dtid::ZIRKULATION_SOLAR => ZirkSolar,
        dtid::MODBUS_WOLF_CLIMATE
        | dtid::MODBUS_WOLF_HKVS
        | dtid::MODBUS_WOLF_COOLING
        | dtid::MODBUS_WOLF_POOL => ModbusBloc,
        dtid::MODBUS_WOLF_BHKW | dtid::MODBUS_WOLF_CKLPOOL => Modbus,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_the_condition_strings() {
        assert_eq!(dtid_by_name("BM-2"), Some(dtid::BM_2));
        assert_eq!(dtid_by_name("CGB-2-75100"), Some(dtid::CGB_2_75100));
        assert_eq!(dtid_by_name("ZirkSol_BM-2"), Some(dtid::ZIRKULATION_SOLAR));
        assert_eq!(dtid_by_name("BWS_1_BWL_1_BWW_1"), None);
        assert_eq!(name_of(dtid::DHK), Some("DHK_BM"));
        assert_eq!(name_of(dtid::TEMPORARY_BWS_1_BWL_1_BWW_1), None);
    }

    #[test]
    fn device_types_of_templates() {
        assert_eq!(device_type_of(dtid::RM_2), Some(DeviceType::Bm));
        assert_eq!(device_type_of(dtid::DFB), Some(DeviceType::Bm));
        assert_eq!(device_type_of(dtid::FHA), Some(DeviceType::Hg));
        assert_eq!(device_type_of(dtid::WW_BM_2), Some(DeviceType::Ww));
        assert_eq!(
            device_type_of(dtid::MODBUS_WOLF_BHKW),
            Some(DeviceType::Modbus)
        );
        // The official client throws for these.
        assert_eq!(device_type_of(dtid::ISM), None);
        assert_eq!(device_type_of(dtid::TEMPORARY_BWS_1_BWL_1_BWW_1), None);
    }

    #[test]
    fn sort_order_puts_generators_before_controllers_and_virtual_devices_last() {
        let mut types = [
            DeviceType::Ww,
            DeviceType::Gw,
            DeviceType::Mk,
            DeviceType::Bm,
            DeviceType::Hg,
            DeviceType::Mm,
        ];
        types.sort_by_key(|t| t.sort_order());
        assert_eq!(
            types,
            [
                DeviceType::Hg,
                DeviceType::Bm,
                DeviceType::Mm,
                DeviceType::Gw,
                DeviceType::Mk,
                DeviceType::Ww
            ]
        );
    }

    #[test]
    fn template_of_parameter() {
        assert_eq!(dtid::of_ptid(40007), dtid::MM);
        assert_eq!(dtid::of_ptid(360000), dtid::MK_BM_2);
    }
}
