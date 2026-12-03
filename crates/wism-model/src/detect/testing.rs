//! A small synthetic catalog for the unit tests of detection; the real catalog is only used by
//! the integration tests.

use crate::catalog::{Catalog, CatalogData};
use crate::detect::identify::{Identification, identify};
use crate::detect::topology::tests::{REFERENCE_VALUES, reference_devices, values};
use crate::detect::values::PreflightValues;
use crate::detect::{BusDevice, SystemConfig};

/// Templates of the reference installation with a few parameters each.
///
/// - Busconfig converters: 180001 (10033), 180002 and 180004 (both 10075), 220001 (10185),
///   40001 (2593). 170001 reads 10033 for another template, 180003 is 32-bit.
/// - Preload parameters: 40001 (also a busconfig value), 40002 (firmware), 180010 (serial),
///   180011 (production year), 360001 (9024, cooling).
/// - Views: see the `views` array.
pub(crate) const CATALOG: &str = r##"{
  "format": 1,
  "source": "test",
  "devices": [
    { "dtid": 190000, "name": "ISM", "parameters": [
      { "ptid": 190001, "expert_only": false }
    ] },
    { "dtid": 180000, "name": "CGB-2", "parameters": [
      { "ptid": 180001 },
      { "ptid": 180002 },
      { "ptid": 180005, "expert_only": false },
      { "ptid": 180006 },
      { "ptid": 180007, "expert_only": false },
      { "ptid": 180008, "expert_only": false },
      { "ptid": 180009 },
      { "ptid": 180012 },
      { "ptid": 180010, "preload": true },
      { "ptid": 180011, "preload": true }
    ] },
    { "dtid": 220000, "name": "BM-2", "parameters": [
      { "ptid": 220001 },
      { "ptid": 220105, "expert_only": false },
      { "ptid": 220106, "expert_only": false }
    ] },
    { "dtid": 40000, "name": "MM", "parameters": [
      { "ptid": 40001, "preload": true },
      { "ptid": 40002, "preload": true },
      { "ptid": 40007, "expert_only": false },
      { "ptid": 40038, "expert_only": false }
    ] },
    { "dtid": 360000, "name": "MK_BM-2", "parameters": [
      { "ptid": 360001, "preload": true },
      { "ptid": 360002, "expert_only": false },
      { "ptid": 360003, "expert_only": false }
    ] },
    { "dtid": 350000, "name": "WWSystem_BM-2", "parameters": [] },
    { "dtid": 660000, "name": "MODBUS_WOLF_CLIMATE", "parameters": [
      { "ptid": 660001 },
      { "ptid": 660002 }
    ] }
  ],
  "parameters": [
    { "ptid": 190001, "kind": "text", "name": "Gateway", "control": "TextOutput",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 180001, "kind": "numeric", "name": "A", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False" },
    { "ptid": 180002, "kind": "numeric", "name": "B", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False" },
    { "ptid": 180005, "kind": "numeric", "name": "Pushed", "control": "NumericInput", "sort": 7,
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False" },
    { "ptid": 180006, "kind": "numeric", "name": "Polled", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "C_RO", "inactive_condition": "False" },
    { "ptid": 180007, "kind": "numeric", "name": "Hidden", "control": "NO_DISPLAY",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False" },
    { "ptid": 180008, "kind": "numeric", "name": "Removed", "control": "NumericInput",
      "remove_condition": "True", "read_only_condition": "False", "inactive_condition": "False" },
    { "ptid": 180009, "kind": "other", "name": "Button", "control": "Button", "no_data_point": true,
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False" },
    { "ptid": 180012, "kind": "numeric", "name": "Variants", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False" },
    { "ptid": 180010, "kind": "numeric", "name": "Serial", "control": "NO_DISPLAY",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 180011, "kind": "numeric", "name": "Year", "control": "NO_DISPLAY",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 220001, "kind": "numeric", "name": "Firmware", "control": "NO_DISPLAY",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 220105, "kind": "numeric", "name": "Wartung %", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False" },
    { "ptid": 220106, "kind": "text", "name": "Wartung Datum", "control": "DateInput",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False" },
    { "ptid": 40001, "kind": "numeric", "name": "Config", "control": "NO_DISPLAY",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 40002, "kind": "numeric", "name": "Firmware", "control": "NO_DISPLAY",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 40007, "kind": "list", "name": "MI03 a", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False" },
    { "ptid": 40038, "kind": "list", "name": "MI03 b", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False" },
    { "ptid": 360001, "kind": "list", "name": "Kuehlen", "control": "NO_DISPLAY",
      "remove_condition": "False", "read_only_condition": "True", "inactive_condition": "False" },
    { "ptid": 360002, "kind": "numeric", "name": "Mischer", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False" },
    { "ptid": 360003, "kind": "numeric", "name": "Master only", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False" },
    { "ptid": 660001, "kind": "numeric", "name": "Modbus A", "control": "NumericInput",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False" },
    { "ptid": 660002, "kind": "other", "name": "Modbus B", "control": "Button", "no_data_point": true,
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False" }
  ],
  "converters": [
    { "ctid": 170001, "kind": "numeric16", "telegram": 10033, "format": "US" },
    { "ctid": 180003, "kind": "numeric32", "low": 10033, "high": 10034 },
    { "ctid": 180001, "kind": "numeric16", "telegram": 10033, "format": "US" },
    { "ctid": 180002, "kind": "numeric16", "telegram": 10075, "format": "US" },
    { "ctid": 180004, "kind": "numeric16", "telegram": 10075, "format": "SS" },
    { "ctid": 180005, "kind": "numeric16", "telegram": 1, "format": "SS10" },
    { "ctid": 180006, "kind": "numeric16", "telegram": 2, "format": "SS10" },
    { "ctid": 180007, "kind": "numeric16", "telegram": 3, "format": "US" },
    { "ctid": 180008, "kind": "numeric16", "telegram": 4, "format": "US" },
    { "ctid": 180012, "kind": "numeric16", "telegram": 5, "format": "US" },
    { "ctid": 180010, "kind": "numeric32", "low": 10880, "high": 10881, "processing": "SerialNumber" },
    { "ctid": 180011, "kind": "numeric16", "telegram": 10878, "format": "US", "processing": "ProductionYear" },
    { "ctid": 190001, "kind": "gateway", "field": "Name", "format": "" },
    { "ctid": 220001, "kind": "numeric16", "telegram": 10185, "format": "US", "processing": "Firmware" },
    { "ctid": 220105, "kind": "numeric16", "telegram": 105, "format": "US" },
    { "ctid": 220106, "kind": "bm2_date", "telegram": 106 },
    { "ctid": 40001, "kind": "numeric16", "telegram": 2593, "format": "US" },
    { "ctid": 40002, "kind": "numeric16", "telegram": 410, "format": "US", "processing": "Firmware" },
    { "ctid": 40007, "kind": "numeric16", "telegram": 7, "format": "US" },
    { "ctid": 40038, "kind": "numeric16", "telegram": 38, "format": "US" },
    { "ctid": 360001, "kind": "numeric16", "telegram": 9024, "format": "US" },
    { "ctid": 360002, "kind": "numeric16", "telegram": 20, "format": "US" },
    { "ctid": 360003, "kind": "numeric16", "telegram": 21, "format": "US" },
    { "ctid": 660001, "kind": "unsupported", "template": "ModbusNumericConverterTemplate" }
  ],
  "views": [
    { "id": "gw", "tab": "Gateway", "group": "Info", "menu": "Benutzer", "sort": 1,
      "refs": [ { "ptid": 190001, "dtid": 190000, "choose": "True", "read_only": "True" } ] },
    { "id": "hg", "tab": "Wärmeerzeuger #X#", "group": "Werte #X#", "menu": "Fachmann",
      "sub_menu": "Wärmeerzeuger", "sort": 3, "expert": true,
      "refs": [
        { "ptid": 180005, "dtid": 180000, "choose": "True", "read_only": "False" },
        { "ptid": 180006, "dtid": 180000, "choose": "True", "read_only": "False" },
        { "ptid": 180007, "dtid": 180000, "choose": "True", "read_only": "False" },
        { "ptid": 180008, "dtid": 180000, "choose": "True", "read_only": "False" },
        { "ptid": 180009, "dtid": 180000, "choose": "True", "read_only": "False" },
        { "ptid": 180005, "dtid": 180000, "choose": "True", "read_only": "True" },
        { "ptid": 180012, "dtid": 180000, "choose": "C_APP", "read_only": "True" },
        { "ptid": 180012, "dtid": 180000, "choose": "C_WEB", "read_only": "False" }
      ] },
    { "id": "bm", "tab": "Bedienmodul", "group": "Wartung", "menu": "Benutzer", "sort": 4,
      "refs": [ { "ptid": 220106, "dtid": 220000, "choose": "True", "read_only": "C_RO" } ] },
    { "id": "mm", "tab": "Mischer #X#", "group": "Konfiguration", "menu": "Fachmann", "sort": 5,
      "refs": [
        { "ptid": 40007, "dtid": 40000, "choose": "C_MI_8", "read_only": "False" },
        { "ptid": 40038, "dtid": 40000, "choose": "C_MI_9", "read_only": "False" }
      ] },
    { "id": "mk", "tab": "Mischerkreis #X#", "group": "Heizkreis #X#", "menu": "Benutzer", "sort": 6,
      "refs": [
        { "ptid": 360002, "dtid": 360000, "choose": "True", "read_only": "False" },
        { "ptid": 360003, "dtid": 360000, "choose": "C_MASTER", "read_only": "False" }
      ] }
  ],
  "conditions": {
    "C_RO": "User == null || User.HasReadOnly()",
    "C_APP": "User == null || User.IsApp()",
    "C_WEB": "User == null || !User.IsApp()",
    "C_MI_8": "This.CfgIdx() == 8",
    "C_MI_9": "This.CfgIdx() == 9",
    "C_MASTER": "Busconfig.IsBM0Master()"
  }
}"##;

pub(crate) fn catalog() -> Catalog {
    Catalog::from_json(CATALOG).expect("test catalog")
}

/// The test catalog without one device template.
pub(crate) fn catalog_without(template: u32) -> Catalog {
    let mut data: CatalogData = serde_json::from_str(CATALOG).expect("test catalog");
    data.devices.retain(|d| d.dtid != template);
    Catalog::new(data).expect("test catalog")
}

pub(crate) fn reference_identification() -> Identification {
    identification(reference_devices())
}

pub(crate) fn identification(bus_devices: Vec<BusDevice>) -> Identification {
    identify(&SystemConfig {
        gateway_firmware: 450,
        bus_devices,
        modbus_devices: vec![],
    })
}

pub(crate) fn reference_preflight() -> PreflightValues {
    values(REFERENCE_VALUES)
}
