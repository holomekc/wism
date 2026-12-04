//! What conditions see of the installation (`BusconfigInstanceReader` and its `IThis`).

use std::collections::HashMap;

use rust_decimal::Decimal;

use super::template::{DeviceType, device_type_of, dtid, dtid_by_name};
use super::topology::{Topology, TopologyDevice};
use super::values::{as_int, condition_value};
use crate::condition::{Arg, BusMethod, Environment, ThisMethod, User, Val};
use crate::value::Value;

/// Decoded parameter values by (parameter id, device index), i.e. by instance id
/// `ptid * 100000 + index`.
pub type ParameterValues = HashMap<(u32, u8), Value>;

/// BM-2 parameter holding the smart home system (`PTID_BM2_SmartHomeSystem`).
pub const PTID_BM_2_SMART_HOME_SYSTEM: u32 = 220091;
const SMART_HOME_ALPHA_EOS: i32 = 1357;
const SMART_HOME_WIBUTLER_PRO: i32 = 2468;

/// The condition environment for one device of a topology.
#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    pub topology: &'a Topology,
    /// The device the condition is evaluated for (`This`).
    pub this: &'a TopologyDevice,
    pub values: &'a ParameterValues,
    pub user: Option<User>,
}

impl Context<'_> {
    fn visible(&self) -> impl Iterator<Item = &TopologyDevice> {
        self.topology.visible()
    }

    fn any(&self, f: impl Fn(&TopologyDevice) -> bool) -> bool {
        self.visible().any(f)
    }

    fn count(&self, f: impl Fn(&TopologyDevice) -> bool) -> usize {
        self.visible().filter(|d| f(d)).count()
    }

    fn typed(&self, device_type: DeviceType, index: Option<i64>) -> bool {
        self.any(|d| d.device_type == device_type && index.is_none_or(|i| i64::from(d.index) == i))
    }

    fn template_at(&self, template: u32, index: i64) -> bool {
        self.any(|d| d.dtid == template && i64::from(d.index) == index)
    }

    fn system_mixed_circuits(&self) -> usize {
        (1..=7)
            .filter(|&i| {
                self.typed(DeviceType::Mk, Some(i)) && !self.typed(DeviceType::Bm, Some(i))
            })
            .count()
    }

    fn smart_home_system(&self) -> i32 {
        // The official client throws on a value that is not an integer; wism treats it as
        // "no smart home system".
        self.values
            .get(&(PTID_BM_2_SMART_HOME_SYSTEM, 0))
            .and_then(as_int)
            .unwrap_or(0)
    }

    fn firmware_computed(&self, name: &str, index: i64) -> Option<Decimal> {
        let template = dtid_by_name(name)?;
        let firmware = self
            .visible()
            .find(|d| d.dtid == template && i64::from(d.index) == index)?
            .firmware_computed?;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the official client casts the 64-bit value to a 32-bit integer here, which wraps"
        )]
        let wrapped = firmware as i32;
        Some(Decimal::from(wrapped))
    }

    fn host_of_mixer_module_1(&self, name: &str) -> bool {
        let host = match name {
            "KM" => dtid::KM,
            "MM" => dtid::MM,
            "R3" => dtid::R3,
            "BWS_1_BWL_1_BWW_1" => dtid::BWS_1,
            "BWL_1S" => dtid::BWL_1S,
            // The official client throws here.
            _ => return false,
        };
        self.any(|d| d.index == 1 && d.dtid == dtid::MM && d.host_dtid == Some(host))
    }

    fn has_dfb(&self, index: i64) -> bool {
        let dfb0 = self.topology.dfb0.map(i64::from);
        if index == 0 {
            return dfb0.is_some();
        }
        if Some(index) == dfb0 {
            return false;
        }
        self.template_at(dtid::DFB, index)
    }

    fn has_afb(&self, index: i64) -> bool {
        // C# masks the shift count of `1 << index` to five bits.
        let bit = 1u32 << (index & 31);
        self.any(|d| d.afb_mask.is_some_and(|m| m & bit != 0))
    }
}

fn int(args: &[Arg], i: usize) -> Option<i64> {
    match args.get(i) {
        Some(Arg::Int(v)) => Some(*v),
        _ => None,
    }
}

fn text(args: &[Arg], i: usize) -> &str {
    match args.get(i) {
        Some(Arg::Text(t)) => t,
        _ => "",
    }
}

fn number(n: impl Into<Decimal>) -> Val {
    Val::Number(Some(n.into()))
}

impl Environment for Context<'_> {
    fn busconfig(&self, method: BusMethod, args: &[Arg]) -> Val {
        use BusMethod::{
            GetFirmwareComputed, GetGatewayFirmware, HG1IsCombinedDevice, HasAFB, HasBM, HasBM2,
            HasCWL, HasCWLGen1, HasCWLGen2, HasDFB, HasHK, HasKM, HasMK, HasMM,
            HasNoSystemMixedCircuit, HasOneHG, HasOneHotWaterStorage, HasOneMK,
            HasOneSystemHotWaterStorage, HasOneSystemMixedCircuit, HasR3, HasRM2, HasSeveralHG,
            HasSeveralHotWaterStorage, HasSeveralMK, HasSeveralSystemHotWaterStorage,
            HasSeveralSystemMixedCircuits, HasSmartHome, HasSmartHomeAlphaEos,
            HasSmartHomeWibutlerPro, HasSpeicher, HasWWSystemspeicher, HasZirkHG, HasZirkSol,
            IsBM0Master, IsHG1, IsHostOfMM1,
        };
        let index = int(args, 0);
        let at = |t: DeviceType| index.is_some_and(|i| self.typed(t, Some(i)));
        let template = |t: u32| index.is_some_and(|i| self.template_at(t, i));
        let bool = match method {
            GetFirmwareComputed => {
                return Val::Number(
                    int(args, 1).and_then(|i| self.firmware_computed(text(args, 0), i)),
                );
            }
            GetGatewayFirmware => return number(self.topology.gateway_firmware),
            IsHG1 => dtid_by_name(text(args, 0)).is_some_and(|t| self.template_at(t, 1)),
            IsHostOfMM1 => self.host_of_mixer_module_1(text(args, 0)),
            IsBM0Master => self.topology.bm0_master,
            HasOneSystemHotWaterStorage => {
                self.count(|d| d.system_hot_water_storage_index >= 0) == 1
            }
            HasSeveralSystemHotWaterStorage => {
                self.count(|d| d.system_hot_water_storage_index >= 0) > 1
            }
            HasOneHotWaterStorage => self.count(|d| d.hot_water_storage_index >= 0) == 1,
            HasSeveralHotWaterStorage => self.count(|d| d.hot_water_storage_index >= 0) > 1,
            HasNoSystemMixedCircuit => self.system_mixed_circuits() == 0,
            HasOneSystemMixedCircuit => self.system_mixed_circuits() == 1,
            HasSeveralSystemMixedCircuits => self.system_mixed_circuits() > 1,
            HasHK => self.typed(DeviceType::Dhk, None),
            HasMK => at(DeviceType::Mk),
            HasOneMK => self.count(|d| d.device_type == DeviceType::Mk) == 1,
            HasSeveralMK => self.count(|d| d.device_type == DeviceType::Mk) > 1,
            HasBM => at(DeviceType::Bm),
            HasBM2 => index.is_some_and(|i| {
                self.any(|d| {
                    i64::from(d.index) == i
                        && d.dtid == dtid::BM_2
                        && d.device_type == DeviceType::Bm
                })
            }),
            HasRM2 => template(dtid::RM_2),
            HasOneHG => self.count(|d| d.device_type == DeviceType::Hg) == 1,
            HasSeveralHG => self.count(|d| d.device_type == DeviceType::Hg) > 1,
            HG1IsCombinedDevice => {
                self.any(|d| d.index == 1 && d.combined && d.device_type == DeviceType::Hg)
            }
            HasWWSystemspeicher => index
                .is_some_and(|i| self.any(|d| i64::from(d.system_hot_water_storage_index) == i)),
            HasSpeicher => {
                index.is_some_and(|i| self.any(|d| i64::from(d.hot_water_storage_index) == i))
            }
            HasZirkHG => self.any(|d| d.device_type == DeviceType::Hg && d.circulation),
            HasZirkSol => self.any(|d| d.dtid == dtid::SM2 && d.circulation),
            HasKM => self.typed(DeviceType::Km, None),
            HasMM => at(DeviceType::Mm),
            HasR3 => self.any(|d| d.dtid == dtid::R3),
            HasCWL => at(DeviceType::Cwl),
            HasCWLGen1 => template(dtid::CWL),
            HasCWLGen2 => template(dtid::CWL_2),
            HasDFB => index.is_some_and(|i| self.has_dfb(i)),
            HasAFB => index.is_some_and(|i| self.has_afb(i)),
            HasSmartHome => matches!(
                self.smart_home_system(),
                SMART_HOME_ALPHA_EOS | SMART_HOME_WIBUTLER_PRO
            ),
            HasSmartHomeAlphaEos => self.smart_home_system() == SMART_HOME_ALPHA_EOS,
            HasSmartHomeWibutlerPro => self.smart_home_system() == SMART_HOME_WIBUTLER_PRO,
        };
        Val::Bool(bool)
    }

    fn this(&self, method: ThisMethod, args: &[Arg]) -> Val {
        use ThisMethod::{
            CfgIdx, GetDeviceIndex, GetFirmwareComputed, GetInstallationConfigIndex,
            IsDeviceIndex0, IsDeviceIndex1, IsDeviceIndex2, IsDeviceIndex2to7, IsDeviceIndex3,
            IsDeviceIndex4, IsDeviceIndex5, IsDeviceIndex6, IsDeviceIndex7, IsHG2, IsHG3, IsHG4,
            IsHG5, IsHK, IsHostHG, IsHostIndex, IsHostKM, IsHostMM, IsHostR3,
        };
        let d = self.this;
        let index = i64::from(d.index);
        let hg = |n: i64| index == n && d.device_type == DeviceType::Hg;
        let bool = match method {
            GetDeviceIndex => return number(d.index),
            GetInstallationConfigIndex | CfgIdx => return number(d.installation_config_index),
            GetFirmwareComputed => return Val::Number(d.firmware_computed.map(Decimal::from)),
            IsDeviceIndex0 => index == 0,
            IsDeviceIndex1 => index == 1,
            IsDeviceIndex2 => index == 2,
            IsDeviceIndex3 => index == 3,
            IsDeviceIndex4 => index == 4,
            IsDeviceIndex5 => index == 5,
            IsDeviceIndex6 => index == 6,
            IsDeviceIndex7 => index == 7,
            IsDeviceIndex2to7 => (2..=7).contains(&index),
            IsHG2 => hg(2),
            IsHG3 => hg(3),
            IsHG4 => hg(4),
            IsHG5 => hg(5),
            IsHK => d.device_type == DeviceType::Dhk,
            IsHostHG => d.host_dtid.and_then(device_type_of) == Some(DeviceType::Hg),
            IsHostKM => d.host_dtid == Some(dtid::KM),
            IsHostMM => d.host_dtid == Some(dtid::MM),
            IsHostR3 => d.host_dtid == Some(dtid::R3),
            IsHostIndex => int(args, 0) == Some(i64::from(d.host_index)),
        };
        Val::Bool(bool)
    }

    fn user(&self) -> Option<User> {
        self.user
    }

    fn value(&self, ptid: u32) -> Option<Decimal> {
        self.values
            .get(&(ptid, self.this.index))
            .and_then(condition_value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::condition::Condition;
    use crate::detect::topology::tests::{REFERENCE_VALUES, bus, reference_devices, topology};

    fn eval(t: &Topology, this: (u32, u8), values: &ParameterValues, src: &str) -> bool {
        let this = t
            .visible()
            .find(|d| (d.dtid, d.index) == this)
            .expect("device");
        let ctx = Context {
            topology: t,
            this,
            values,
            user: None,
        };
        Condition::parse(src).expect("condition").met(&ctx)
    }

    fn reference() -> Topology {
        topology(&reference_devices(), REFERENCE_VALUES)
    }

    #[test]
    fn a_circuit_added_by_two_modules_counts_once() {
        // The cascade module (configuration 2) and the mixer module 1 (configuration 2) both
        // add the mixed circuit 1; the official client keeps one device, hosted by the mixer
        // module that added it last.
        let t = topology(
            &[
                bus(0x35, 0x20, 2, 4, 0),
                bus(0x15, 0x31, 1, 0, 0),
                bus(0x51, 0x14, 2, 8, 0),
            ],
            &[(0x15, 2593, 2), (0x51, 2593, 2), (0x35, 10185, 150)],
        );
        let none = ParameterValues::new();
        let mk = (dtid::MK_BM_2, 1);
        for (src, expected) in [
            ("Busconfig.HasOneMK()", true),
            ("Busconfig.HasSeveralMK()", false),
            ("This.IsHostMM() && !This.IsHostKM()", true),
        ] {
            assert_eq!(eval(&t, mk, &none, src), expected, "{src}");
        }
    }

    #[test]
    fn topology_predicates_of_the_reference_installation() {
        let t = reference();
        let none = ParameterValues::new();
        let mk = (dtid::MK_BM_2, 1);
        for (src, expected) in [
            ("Busconfig.HasMK(1)", true),
            ("Busconfig.HasMK(2)", false),
            ("Busconfig.HasBM(0)", true),
            ("Busconfig.HasBM(1)", false),
            ("Busconfig.HasBM2(0)", true),
            ("Busconfig.HasRM2(0)", false),
            ("Busconfig.HasHK()", false),
            ("Busconfig.HasOneMK()", true),
            ("Busconfig.HasSeveralMK()", false),
            ("Busconfig.HasOneSystemMixedCircuit()", true),
            ("Busconfig.HasNoSystemMixedCircuit()", false),
            ("Busconfig.HasOneHG()", true),
            ("Busconfig.HasWWSystemspeicher(0)", true),
            ("Busconfig.HasOneSystemHotWaterStorage()", true),
            ("Busconfig.HasSpeicher(1)", false),
            ("Busconfig.HasOneHotWaterStorage()", false),
            ("Busconfig.HasZirkHG()", false),
            ("Busconfig.HasKM()", false),
            ("Busconfig.HasMM(1)", true),
            ("Busconfig.HasR3()", false),
            ("Busconfig.IsBM0Master()", true),
            ("Busconfig.IsHG1(\"CGB-2\")", true),
            ("Busconfig.IsHG1(\"MGK-2\")", false),
            ("Busconfig.IsHostOfMM1(\"MM\")", true),
            ("Busconfig.IsHostOfMM1(\"KM\")", false),
            ("Busconfig.HasDFB(0)", false),
            ("Busconfig.HasAFB(0)", false),
            ("Busconfig.HasSmartHome()", false),
            ("Busconfig.GetGatewayFirmware() >= 450", true),
            (
                "Busconfig.GetFirmwareComputed(\"MM\", 1) == 200800000",
                true,
            ),
            ("Busconfig.GetFirmwareComputed(\"BM-2\", 0) == 330", true),
            ("Busconfig.GetFirmwareComputed(\"CGB-2\", 1) == null", true),
            (
                "This.IsHostMM() && This.IsHostIndex(1) && This.IsDeviceIndex1()",
                true,
            ),
            (
                "This.IsHostHG() || This.IsHostKM() || This.IsHostR3() || This.IsHK()",
                false,
            ),
            ("This.GetDeviceIndex() == 1 && This.CfgIdx() == 0", true),
            ("This.GetFirmwareComputed().HasValue", false),
        ] {
            assert_eq!(eval(&t, mk, &none, src), expected, "{src}");
        }
        // The heat generator hosts the system hot water.
        let ww = (dtid::WWSYSTEM_BM_2, 0);
        assert!(eval(
            &t,
            ww,
            &none,
            "This.IsHostHG() && This.IsHostIndex(1)"
        ));
        // Devices without host have host index 0, as in the official client.
        let bm = (dtid::BM_2, 0);
        assert!(eval(
            &t,
            bm,
            &none,
            "This.IsHostIndex(0) && !This.IsHostMM()"
        ));
        let mm = (dtid::MM, 1);
        assert!(eval(
            &t,
            mm,
            &none,
            "This.CfgIdx() == 8 && This.GetInstallationConfigIndex() == 8"
        ));
        assert!(eval(
            &t,
            (dtid::CGB_2, 1),
            &none,
            "!This.IsHG2() && This.CfgIdx() == 3"
        ));
    }

    #[test]
    fn values_are_read_at_the_device_index() {
        let t = reference();
        let values = ParameterValues::from([
            ((40007, 1), Value::Number(Decimal::from(12))),
            ((40008, 1), Value::Bool(true)),
            ((40009, 0), Value::Number(Decimal::from(5))),
        ]);
        let mm = (dtid::MM, 1);
        assert!(eval(
            &t,
            mm,
            &values,
            "resolveValueFunc(40007) == (decimal?)12m"
        ));
        assert!(eval(
            &t,
            mm,
            &values,
            "resolveValueFunc(40008) == (decimal?)1m"
        ));
        assert!(eval(&t, mm, &values, "!resolveValueFunc(40009).HasValue"));
    }

    #[test]
    fn user_is_passed_through() {
        let t = reference();
        let values = ParameterValues::new();
        let this = t.visible().next().expect("device");
        let mut ctx = Context {
            topology: &t,
            this,
            values: &values,
            user: None,
        };
        let readonly = Condition::parse("User == null || User.HasReadOnly()").expect("parse");
        assert!(readonly.met(&ctx));
        ctx.user = Some(User {
            read_only: false,
            app: false,
            expert: true,
        });
        assert!(!readonly.met(&ctx));
    }

    #[test]
    fn smart_home_dfb_and_afb() {
        let t = topology(
            &[
                bus(0x35, 0x20, 2, 4, 0),
                bus(0x75, 0x37, 0x1, 0x21, 0),
                bus(0xF5, 0x37, 0x1, 0x21, 0),
            ],
            &[(0x35, 10163, 0x4000), (0x75, 9029, 1)],
        );
        let values = ParameterValues::from([(
            (PTID_BM_2_SMART_HOME_SYSTEM, 0),
            Value::Number(Decimal::from(2468)),
        )]);
        let bm = (dtid::BM_2, 0);
        for (src, expected) in [
            ("Busconfig.HasSmartHome()", true),
            ("Busconfig.HasSmartHomeWibutlerPro()", true),
            ("Busconfig.HasSmartHomeAlphaEos()", false),
            // DFB at index 1 is DFB0: HasDFB(0) is true and HasDFB(1) false.
            ("Busconfig.HasDFB(0)", true),
            ("Busconfig.HasDFB(1)", false),
            ("Busconfig.HasDFB(2)", true),
            ("Busconfig.HasAFB(0)", true),
            ("Busconfig.HasAFB(1)", false),
        ] {
            assert_eq!(eval(&t, bm, &values, src), expected, "{src}");
        }
    }

    #[test]
    fn firmware_computed_is_cast_to_32_bits() {
        let mut t = reference();
        if let Some(mm) = t.devices.iter_mut().find(|d| d.dtid == dtid::MM) {
            mm.firmware_computed = Some(3_000_000_000);
        }
        let none = ParameterValues::new();
        let mm = (dtid::MM, 1);
        // 3000000000 as a 32-bit integer is -1294967296.
        assert!(eval(
            &t,
            mm,
            &none,
            "Busconfig.GetFirmwareComputed(\"MM\", 1) < 0"
        ));
        assert!(eval(
            &t,
            mm,
            &none,
            "This.GetFirmwareComputed() > 2147483647"
        ));
    }
}
