//! Step 3: apply the preload values (phase D) and select the parameters of every device
//! (`BusconfigWriter.CreateAllParameters`).

use std::collections::HashSet;

use super::preload::telegram_nr;
use super::reader::Context;
use super::template::{DeviceType, dtid, name_of};
use super::topology::{Topology, TopologyDevice};
use super::{
    Detection, Device, DeviceKey, Installation, Issue, Origin, ParameterValues, PreloadRead,
    PreloadValues, Refresh, SelectedParameter, ViewPlacement, instance_id,
};
use crate::catalog::{
    Catalog, ConverterSpec, ConverterTemplate, DeviceTemplate, ParameterDescriptor, ViewRef,
    ViewTemplate,
};
use crate::condition::User;
use crate::value::Value;

/// The user writability is evaluated for: an installer with full access
/// (`AccessLevel.ExpertReadWrite`). Selection itself runs without a user, like the official
/// server.
pub const INSTALLER: User = User {
    read_only: false,
    app: false,
    expert: true,
};

/// Info number of the cooling mode of a mixer circuit; cooling turns off the BM0 master mode.
const TELEGRAM_COOLING: u16 = 9024;
/// `MaintenanceParameters.Bm2PercentageParamId` and `Bm2MaintenanceDateParamId` (index 0).
const PTID_BM_2_MAINTENANCE_PERCENTAGE: u32 = 220105;
const PTID_BM_2_MAINTENANCE_DATE: u32 = 220106;
const NO_DISPLAY: &str = "NO_DISPLAY";

/// Step 3: phase D and parameter selection.
pub fn finish(detection: Detection, preload: &PreloadValues, catalog: &Catalog) -> Installation {
    let Detection {
        mut topology,
        mut values,
        preload: reads,
        skipped,
        mut issues,
    } = detection;
    apply_preload(&mut topology, &mut values, &reads, preload, catalog);

    let order = sorted_visible(&topology);
    let mut selector = Selector {
        catalog,
        topology: &topology,
        values: &values,
        parameters: Vec::new(),
        selected: HashSet::new(),
        issues: &mut issues,
    };
    for &i in &order {
        selector.device(&topology.devices[i]);
    }
    let mut parameters = selector.parameters;
    copy_maintenance(&mut parameters, catalog);

    let devices = order
        .iter()
        .map(|&i| &topology.devices[i])
        .map(|d| Device {
            key: DeviceKey::of(d),
            template: catalog
                .device(d.dtid)
                .map(|t| t.name.clone())
                .or_else(|| name_of(d.dtid).map(str::to_owned))
                .unwrap_or_default(),
            device_type: d.device_type,
            read_bus_address: d.read_bus_address,
            write_bus_address: d.write_bus_address,
            error_state_bus_address: d.error_state_bus_address,
            host: d.host_dtid.map(|h| DeviceKey {
                dtid: h,
                index: d.host_index,
            }),
            source: d.source,
            installation_config_index: d.installation_config_index,
            firmware: d.firmware,
            firmware_computed: d.firmware_computed,
            serial_number: d.serial_number.clone(),
            production_year: d.production_year,
            production_week: d.production_week,
        })
        .collect();

    Installation {
        gateway_firmware: topology.gateway_firmware,
        devices,
        parameters,
        bm0_master: topology.bm0_master,
        dfb0: topology.dfb0,
        skipped,
        issues,
    }
}

/// `int.TryParse` / `uint.TryParse` on the text of a value (integer style: no fractions).
fn parse<T: std::str::FromStr>(value: &Value) -> Option<T> {
    value.to_string().trim().parse().ok()
}

/// `IsWRSSerialnumberErsatzwert`
fn is_serial_placeholder(value: &Value) -> bool {
    parse::<u32>(value).is_some_and(|v| matches!(v, 0 | 2_147_516_416 | u32::MAX))
}

/// `IsWRSProductionWeekYearErsatzwert`
fn is_production_placeholder(value: u32) -> bool {
    matches!(value, 0 | 255 | 32768 | 65535)
}

/// Phase D: firmware, serial number and production date of the devices, and the cooling
/// override of the BM0 master mode. The values become parameter values for the conditions.
fn apply_preload(
    topology: &mut Topology,
    values: &mut ParameterValues,
    reads: &[PreloadRead],
    preload: &PreloadValues,
    catalog: &Catalog,
) {
    for read in reads {
        let Some(value) = preload.get(&(read.device, read.ptid)) else {
            continue;
        };
        values
            .entry((read.ptid, read.device.index))
            .or_insert_with(|| value.clone());
        let Some(converter) = catalog.converter(read.ptid) else {
            continue;
        };
        if telegram_nr(&converter.spec) == Some(TELEGRAM_COOLING)
            && matches!(parse::<u32>(value), Some(1 | 2))
        {
            topology.bm0_master = false;
        }
        // The parameter belongs to the first device with its template and index.
        let Some(device) = topology
            .devices
            .iter_mut()
            .find(|d| d.visible && DeviceKey::of(d) == read.device)
        else {
            continue;
        };
        match converter.processing.as_deref() {
            Some("SerialNumber") => {
                device.serial_number = (!is_serial_placeholder(value)).then(|| value.to_string());
            }
            Some("ProductionYear") => {
                if let Some(v) = parse::<u32>(value).filter(|&v| !is_production_placeholder(v)) {
                    device.production_year = Some(v);
                }
            }
            Some("ProductionWeek") => {
                if let Some(v) = parse::<u32>(value).filter(|&v| !is_production_placeholder(v)) {
                    device.production_week = Some(v);
                }
            }
            Some("Firmware") => {
                if let Some(v) = parse::<i32>(value) {
                    device.firmware_computed = Some(
                        device
                            .firmware_computed
                            .map_or(i64::from(v), |f| f + i64::from(v)),
                    );
                    device.firmware = Some(v);
                }
            }
            _ => {}
        }
    }
}

/// `GetSortedVisibleDevices`: by device type order, then by index. Positions into
/// `topology.devices`.
fn sorted_visible(topology: &Topology) -> Vec<usize> {
    let mut order: Vec<usize> = (0..topology.devices.len())
        .filter(|&i| topology.devices[i].visible)
        .collect();
    order.sort_by_key(|&i| {
        let d = &topology.devices[i];
        (d.device_type.sort_order(), d.index)
    });
    order
}

/// `MenuEntryCreator.ReplaceId`: `Regex.Replace(name, "#.*X.*#", id)`. The greedy match runs
/// from the first `#` that is followed by an `X` and another `#` to the last `#`.
pub(crate) fn replace_id(name: &str, id: i64) -> String {
    match id_slot(name) {
        Some((before, after)) => format!("{before}{id}{after}"),
        None => name.to_owned(),
    }
}

/// The text before and after the device index placeholder of a view name (see
/// `replace_id`); `None` if it has none.
pub fn id_slot(name: &str) -> Option<(&str, &str)> {
    let last = name.rfind('#')?;
    name[..last]
        .match_indices('#')
        .find(|(start, _)| name[start + 1..last].contains('X'))
        .map(|(start, _)| (&name[..start], &name[last + 1..]))
}

/// `GetBundleTypeFlags`: how the parameter is refreshed and whether it counts as expert
/// parameter. Parameters of the schema view (`schema_view.xml`) would always be pushed; the
/// catalog does not carry that list yet.
fn bundle_flags(
    descriptor: &ParameterDescriptor,
    converter: Option<&ConverterTemplate>,
    expert_only: bool,
) -> (Refresh, bool) {
    let readable = descriptor.control != NO_DISPLAY
        && converter.is_some_and(|c| {
            // Gateway values (`TelegramBundleGroupType.GatewayCall`) are the ISM template.
            dtid::of_ptid(c.ctid) != dtid::ISM
                && !matches!(&c.spec, ConverterSpec::Unsupported { template } if template == "NullConverterTemplate")
        });
    if !readable {
        (Refresh::None, expert_only)
    } else if !expert_only {
        (Refresh::Push, false)
    } else {
        (Refresh::Poll, true)
    }
}

struct Selector<'a, 'i> {
    catalog: &'a Catalog,
    topology: &'a Topology,
    values: &'a ParameterValues,
    parameters: Vec<SelectedParameter>,
    selected: HashSet<u64>,
    issues: &'i mut Vec<Issue>,
}

impl<'a> Selector<'a, '_> {
    fn issue(&mut self, issue: Issue) {
        if !self.issues.contains(&issue) {
            self.issues.push(issue);
        }
    }

    fn met(&self, condition: &str, env: &Context<'_>) -> bool {
        self.catalog
            .condition(condition)
            .is_some_and(|c| c.met(env))
    }

    fn device(&mut self, device: &'a TopologyDevice) {
        let key = DeviceKey::of(device);
        let Some(template) = self.catalog.device(device.dtid) else {
            self.issue(Issue::NoTemplate(key));
            return;
        };
        let server = Context {
            topology: self.topology,
            this: device,
            values: self.values,
            user: None,
        };
        let installer = Context {
            user: Some(INSTALLER),
            ..server
        };
        if device.device_type == DeviceType::ModbusBloc {
            self.modbus_block(device, template, &installer);
            return;
        }
        for view in self.catalog.views_for(device.dtid) {
            for r in view.refs.iter().filter(|r| r.dtid == device.dtid) {
                if !self.met(&r.choose, &server) {
                    continue;
                }
                let Some(descriptor) = self.catalog.parameter(r.ptid) else {
                    self.issue(Issue::NoDescriptor {
                        device: key,
                        ptid: r.ptid,
                    });
                    continue;
                };
                let id = instance_id(descriptor.ptid, device.index);
                if self.selected.contains(&id) || self.met(&descriptor.remove_condition, &server) {
                    continue;
                }
                if descriptor.dependent_definition.is_some() {
                    self.issue(Issue::UnportedDependents {
                        device: key,
                        ptid: descriptor.ptid,
                    });
                }
                if descriptor.no_data_point {
                    continue;
                }
                let converter = self.catalog.converter(descriptor.ptid);
                if converter.is_none() {
                    self.issue(Issue::MissingConverter {
                        device: key,
                        ptid: descriptor.ptid,
                    });
                }
                let expert_only = template.expert_only(descriptor.ptid);
                let (refresh, expert_only) = bundle_flags(descriptor, converter, expert_only);
                let writable = !self.met(&descriptor.read_only_condition, &installer)
                    && self.editable_for_installer(device.dtid, r, &installer);
                self.selected.insert(id);
                self.parameters.push(SelectedParameter {
                    device: key,
                    ptid: descriptor.ptid,
                    instance_id: id,
                    read_bus_address: device.read_bus_address,
                    write_bus_address: device.write_bus_address,
                    telegrams: converter.map(|c| c.spec.telegrams()).unwrap_or_default(),
                    writable,
                    expert_only,
                    refresh,
                    view: Some(placement(view, device)),
                    sort: descriptor.sort,
                    origin: Origin::View,
                });
            }
        }
    }

    /// Whether the installer can edit the parameter in some view reference. The official GUI
    /// evaluates choose and read-only conditions per reference with the real user
    /// (`GuiServiceCommonImpl.GetSystemMenu`), and a parameter often appears in several menus:
    /// display-only in one, editable in another (e.g. the heating curve of a mixer circuit in
    /// the BM-2 installer menu). The installer can change it wherever one reference allows it,
    /// so that decides. A variant chosen only without a user (e.g. for the app) does not count.
    /// When the installer sees the parameter nowhere, the reference that selected it decides.
    fn editable_for_installer(
        &self,
        template: u32,
        selected_by: &ViewRef,
        installer: &Context<'_>,
    ) -> bool {
        let mut seen = self
            .catalog
            .views_for(template)
            .flat_map(|v| &v.refs)
            .filter(|r| {
                r.dtid == template && r.ptid == selected_by.ptid && self.met(&r.choose, installer)
            })
            .peekable();
        if seen.peek().is_none() {
            return !self.met(&selected_by.read_only, installer);
        }
        seen.any(|r| !self.met(&r.read_only, installer))
    }

    /// Modbus block devices get every data point of their template.
    fn modbus_block(
        &mut self,
        device: &TopologyDevice,
        template: &DeviceTemplate,
        installer: &Context<'_>,
    ) {
        let key = DeviceKey::of(device);
        for p in &template.parameters {
            let Some(descriptor) = self.catalog.parameter(p.ptid) else {
                self.issue(Issue::NoDescriptor {
                    device: key,
                    ptid: p.ptid,
                });
                continue;
            };
            let id = instance_id(p.ptid, device.index);
            // The official client throws on a second Modbus block device with the same index.
            if descriptor.no_data_point || !self.selected.insert(id) {
                continue;
            }
            self.parameters.push(SelectedParameter {
                device: key,
                ptid: p.ptid,
                instance_id: id,
                read_bus_address: device.read_bus_address,
                write_bus_address: device.write_bus_address,
                telegrams: self
                    .catalog
                    .converter(p.ptid)
                    .map(|c| c.spec.telegrams())
                    .unwrap_or_default(),
                writable: !self.met(&descriptor.read_only_condition, installer),
                expert_only: p.expert_only,
                refresh: Refresh::None,
                view: None,
                sort: descriptor.sort,
                origin: Origin::ModbusBlock,
            });
        }
    }
}

/// Where the view shows the parameter: the group carries the device index, menu and tab the
/// index of the host device (or the bus address for Modbus devices), as in the official GUI.
fn placement(view: &ViewTemplate, device: &TopologyDevice) -> ViewPlacement {
    let tab_index = if matches!(
        device.device_type,
        DeviceType::Modbus | DeviceType::ModbusBloc
    ) {
        i64::from(device.read_bus_address)
    } else if device.host_dtid.is_some() {
        i64::from(device.host_index)
    } else {
        i64::from(device.index)
    };
    ViewPlacement {
        view_id: view.id.clone(),
        menu: replace_id(&view.menu, tab_index),
        sub_menu: view.sub_menu.as_deref().map(|s| replace_id(s, tab_index)),
        tab: replace_id(&view.tab, tab_index),
        group: replace_id(&view.group, i64::from(device.index)),
        sort: view.sort,
        expert_view: view.expert,
    }
}

/// The official client selects both BM-2 maintenance parameters when one of them is selected:
/// the missing one is a copy of the other under its own id.
fn copy_maintenance(parameters: &mut Vec<SelectedParameter>, catalog: &Catalog) {
    let find = |ptid: u32| {
        parameters
            .iter()
            .position(|p| p.instance_id == instance_id(ptid, 0))
    };
    let (from, ptid) = match (
        find(PTID_BM_2_MAINTENANCE_PERCENTAGE),
        find(PTID_BM_2_MAINTENANCE_DATE),
    ) {
        (None, Some(date)) => (date, PTID_BM_2_MAINTENANCE_PERCENTAGE),
        (Some(percentage), None) => (percentage, PTID_BM_2_MAINTENANCE_DATE),
        _ => return,
    };
    let copy = SelectedParameter {
        ptid,
        instance_id: instance_id(ptid, 0),
        telegrams: catalog
            .converter(ptid)
            .map(|c| c.spec.telegrams())
            .unwrap_or_default(),
        sort: catalog.parameter(ptid).and_then(|d| d.sort),
        origin: Origin::MaintenanceCopy,
        ..parameters[from].clone()
    };
    parameters.push(copy);
}

#[cfg(test)]
mod tests {
    use rust_decimal::Decimal;

    use super::*;
    use crate::detect::preload::build_topology;
    use crate::detect::testing::{
        catalog, identification, reference_identification, reference_preflight,
    };
    use crate::detect::topology::tests::{bus, values};

    fn num(v: i64) -> Value {
        Value::Number(Decimal::from(v))
    }

    fn key(dtid: u32, index: u8) -> DeviceKey {
        DeviceKey { dtid, index }
    }

    fn reference(preload: &[((u32, u8, u32), Value)]) -> Installation {
        let c = catalog();
        let d = build_topology(&reference_identification(), &reference_preflight(), &c);
        let values: PreloadValues = preload
            .iter()
            .map(|((t, i, p), v)| ((key(*t, *i), *p), v.clone()))
            .collect();
        finish(d, &values, &c)
    }

    fn param(i: &Installation, ptid: u32) -> Option<&SelectedParameter> {
        i.parameters.iter().find(|p| p.ptid == ptid)
    }

    #[test]
    fn replace_id_matches_the_greedy_regex() {
        assert_eq!(replace_id("Heizkreis #X#", 2), "Heizkreis 2");
        assert_eq!(replace_id("Mischer #MM-X# Wert", 1), "Mischer 1 Wert");
        assert_eq!(replace_id("#a# #X#", 3), "3");
        assert_eq!(replace_id("#X# und #Y#", 4), "4");
        assert_eq!(id_slot("WRS-K <#X#>"), Some(("WRS-K <", ">")));
        assert_eq!(id_slot("Mischermodul MM#X#"), Some(("Mischermodul MM", "")));
        assert_eq!(id_slot("Heizgerät"), None);
        assert_eq!(id_slot("#a#"), None);
        assert_eq!(replace_id("ohne", 5), "ohne");
        assert_eq!(replace_id("#Y#", 5), "#Y#");
        assert_eq!(replace_id("X#", 5), "X#");
        assert_eq!(replace_id("#X", 5), "#X");
        assert_eq!(replace_id("Wärme #X#", 1), "Wärme 1");
    }

    #[test]
    fn devices_are_listed_in_processing_order() {
        let i = reference(&[]);
        let got: Vec<(&str, u8)> = i
            .devices
            .iter()
            .map(|d| (d.template.as_str(), d.key.index))
            .collect();
        assert_eq!(
            got,
            vec![
                ("CGB-2", 1),
                ("BM-2", 0),
                ("MM", 1),
                ("ISM", 0),
                ("MK_BM-2", 1),
                ("WWSystem_BM-2", 0),
            ]
        );
        let mk = &i.devices[4];
        assert_eq!(mk.host, Some(key(dtid::MM, 1)));
        assert_eq!((mk.read_bus_address, mk.write_bus_address), (0x85, 0x85));
        assert_eq!(mk.source, None);
        assert_eq!(i.devices[3].host, None);
        assert!(i.bm0_master);
    }

    #[test]
    fn a_circuit_added_twice_is_one_device_hosted_by_the_last_module() {
        // The cascade module and the mixer module 1 both add the mixed circuit 1.
        let c = catalog();
        let id = identification(vec![
            bus(0x35, 0x20, 2, 4, 0),
            bus(0x15, 0x31, 1, 0, 0),
            bus(0x51, 0x14, 2, 8, 0),
        ]);
        let preflight = values(&[(0x15, 2593, 2), (0x51, 2593, 2), (0x35, 10185, 150)]);
        let i = finish(
            build_topology(&id, &preflight, &c),
            &PreloadValues::new(),
            &c,
        );
        let mk: Vec<&Device> = i
            .devices
            .iter()
            .filter(|d| d.key == key(dtid::MK_BM_2, 1))
            .collect();
        assert_eq!(mk.len(), 1);
        assert_eq!(mk[0].host, Some(key(dtid::MM, 1)));
        let mixer: Vec<&SelectedParameter> =
            i.parameters.iter().filter(|p| p.ptid == 360002).collect();
        assert_eq!(mixer.len(), 1);
    }

    #[test]
    fn preload_values_set_firmware_serial_and_production_date() {
        let i = reference(&[
            ((dtid::MM, 1, 40002), num(5)),
            ((dtid::CGB_2, 1, 180010), num(123_456)),
            ((dtid::CGB_2, 1, 180011), num(2019)),
        ]);
        let mm = i.devices.iter().find(|d| d.key == key(dtid::MM, 1));
        let mm = mm.expect("MM");
        // The computed firmware of the MM was (2 * 1000 + 8) * 100000; the preload adds to it.
        assert_eq!(mm.firmware, Some(5));
        assert_eq!(mm.firmware_computed, Some(200_800_005));
        let cgb = i.devices.iter().find(|d| d.key == key(dtid::CGB_2, 1));
        let cgb = cgb.expect("CGB-2");
        assert_eq!(cgb.serial_number.as_deref(), Some("123456"));
        assert_eq!(cgb.production_year, Some(2019));
        // The BM-2 firmware comes from the busconfig value.
        let bm = i.devices.iter().find(|d| d.key == key(dtid::BM_2, 0));
        assert_eq!(bm.and_then(|d| d.firmware), Some(330));
    }

    #[test]
    fn placeholders_are_ignored() {
        let i = reference(&[
            ((dtid::CGB_2, 1, 180010), num(2_147_516_416)),
            ((dtid::CGB_2, 1, 180011), num(65535)),
        ]);
        let cgb = i.devices.iter().find(|d| d.key == key(dtid::CGB_2, 1));
        let cgb = cgb.expect("CGB-2");
        assert_eq!(cgb.serial_number, None);
        assert_eq!(cgb.production_year, None);
        assert!(is_serial_placeholder(&num(0)));
        assert!(is_serial_placeholder(&num(4_294_967_295)));
        assert!(!is_serial_placeholder(&Value::Text("abc".into())));
        assert!(is_production_placeholder(255));
        assert!(is_production_placeholder(32768));
        assert!(!is_production_placeholder(26));
    }

    #[test]
    fn cooling_turns_off_the_bm0_master_mode() {
        // Master-only parameters disappear with the master mode.
        let heating = reference(&[((dtid::MK_BM_2, 1, 360001), num(0))]);
        assert!(heating.bm0_master);
        assert!(param(&heating, 360003).is_some());
        for mode in [1, 2] {
            let cooling = reference(&[((dtid::MK_BM_2, 1, 360001), num(mode))]);
            assert!(!cooling.bm0_master);
            assert!(param(&cooling, 360003).is_none());
            assert!(param(&cooling, 360002).is_some());
        }
    }

    #[test]
    fn choose_and_remove_conditions_select_parameters() {
        let i = reference(&[]);
        let ptids: Vec<u32> = i.parameters.iter().map(|p| p.ptid).collect();
        // CGB-2: 180005 (pushed), 180006 (polled), 180007 (no display); 180008 is removed and
        // 180009 is no data point; the second reference to 180005 is a duplicate.
        // MM: configuration 8 selects 40007, not 40038.
        assert_eq!(
            ptids,
            vec![
                180005, 180006, 180007, 180012, 220106, 40007, 190001, 360002, 360003, 220105
            ]
        );
    }

    #[test]
    fn refresh_and_expert_flags_follow_the_official_server() {
        let i = reference(&[]);
        let get = |ptid| param(&i, ptid).expect("parameter");
        assert_eq!(
            (get(180005).refresh, get(180005).expert_only),
            (Refresh::Push, false)
        );
        assert_eq!(
            (get(180006).refresh, get(180006).expert_only),
            (Refresh::Poll, true)
        );
        // NO_DISPLAY: neither pushed nor polled; the template flag is kept.
        assert_eq!(
            (get(180007).refresh, get(180007).expert_only),
            (Refresh::None, false)
        );
        // Gateway values are read from the gateway itself.
        assert_eq!(
            (get(190001).refresh, get(190001).expert_only),
            (Refresh::None, false)
        );
        assert_eq!(get(180006).telegrams, vec![2]);
        assert_eq!(get(180005).sort, Some(7));
    }

    #[test]
    fn writability_is_evaluated_for_an_installer() {
        let i = reference(&[]);
        let get = |ptid| param(&i, ptid).expect("parameter");
        // Read-only for users without rights, writable for the installer.
        assert!(get(180006).writable);
        assert!(get(220106).writable);
        // Read-only parameter condition or view condition.
        assert!(!get(190001).writable);
        assert!(get(180005).writable);
    }

    #[test]
    fn writability_follows_the_reference_the_installer_sees() {
        let i = reference(&[]);
        let p = param(&i, 180012).expect("parameter");
        // Without a user the app variant selects the parameter; the installer's web GUI shows
        // the other reference, which is not read-only.
        assert_eq!(p.view.as_ref().map(|v| v.view_id.as_str()), Some("hg"));
        assert!(p.writable);
    }

    #[test]
    fn view_names_carry_device_and_host_indices() {
        let i = reference(&[]);
        let hg = param(&i, 180005).and_then(|p| p.view.clone());
        assert_eq!(
            hg,
            Some(ViewPlacement {
                view_id: "hg".into(),
                menu: "Fachmann".into(),
                sub_menu: Some("Wärmeerzeuger".into()),
                tab: "Wärmeerzeuger 1".into(),
                group: "Werte 1".into(),
                sort: 3,
                expert_view: true,
            })
        );
        // The mixer circuit is shown under the tab of its host.
        let mk = param(&i, 360002).and_then(|p| p.view.clone());
        let mk = mk.expect("view");
        assert_eq!(
            (mk.tab.as_str(), mk.group.as_str()),
            ("Mischerkreis 1", "Heizkreis 1")
        );
        let p = param(&i, 360002).expect("parameter");
        assert_eq!((p.read_bus_address, p.write_bus_address), (0x85, 0x85));
        assert_eq!(p.instance_id, 36_000_200_001);
    }

    #[test]
    fn maintenance_parameters_are_selected_together() {
        let i = reference(&[]);
        let date = param(&i, 220106).expect("date");
        let percentage = param(&i, 220105).expect("percentage");
        assert_eq!(date.origin, Origin::View);
        assert_eq!(percentage.origin, Origin::MaintenanceCopy);
        assert_eq!(percentage.instance_id, 22_010_500_000);
        assert_eq!(percentage.telegrams, vec![105]);
        assert_eq!(percentage.view, date.view);
    }

    #[test]
    fn modbus_block_devices_get_every_data_point() {
        let c = catalog();
        let id = crate::detect::identify(&crate::detect::SystemConfig {
            gateway_firmware: 450,
            bus_devices: vec![],
            modbus_devices: vec![crate::detect::ModbusDevice {
                bus_address: 1,
                device_type: 0,
            }],
        });
        let d = build_topology(&id, &crate::detect::PreflightValues::new(), &c);
        assert!(d.preload.is_empty());
        let i = finish(d, &PreloadValues::new(), &c);
        let modbus: Vec<&SelectedParameter> = i
            .parameters
            .iter()
            .filter(|p| p.origin == Origin::ModbusBlock)
            .collect();
        assert_eq!(modbus.len(), 1);
        let p = modbus[0];
        assert_eq!(
            (p.ptid, p.refresh, p.view.clone()),
            (660001, Refresh::None, None)
        );
        assert!(p.expert_only && p.writable);
        assert!(p.telegrams.is_empty());
    }

    #[test]
    fn unknown_templates_are_reported_not_fatal() {
        let c = crate::detect::testing::catalog_without(dtid::MM);
        let d = build_topology(&reference_identification(), &reference_preflight(), &c);
        let i = finish(d, &PreloadValues::new(), &c);
        assert!(i.issues.contains(&Issue::NoTemplate(key(dtid::MM, 1))));
        assert!(i.parameters.iter().all(|p| p.device.dtid != dtid::MM));
        assert!(param(&i, 360002).is_some());
        // The device is listed with its well-known name.
        assert!(i.devices.iter().any(|d| d.template == "MM"));
    }
}
