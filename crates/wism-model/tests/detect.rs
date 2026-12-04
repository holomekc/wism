//! Detection against the real catalog, `data/catalog.json` (see docs/data.md); set
//! `WISM_CATALOG` to check another one. Without a catalog these tests print a note and pass.

#![allow(clippy::expect_used)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use rust_decimal::Decimal;
use wism_model::catalog::{Catalog, Languages};
use wism_model::detect::template::dtid;
use wism_model::detect::{
    BusDevice, Installation, Issue, PreflightValues, PreloadValues, Refresh, SystemConfig,
    build_topology, finish, identify,
};
use wism_model::value::Value;

fn catalog() -> Option<Catalog> {
    let path = std::env::var_os("WISM_CATALOG").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/catalog.json"),
        PathBuf::from,
    );
    let Ok(json) = std::fs::read_to_string(&path) else {
        eprintln!("note: no catalog at {}, skipping", path.display());
        return None;
    };
    Some(Catalog::from_json(&json).expect("catalog"))
}

fn bus(ba: u8, did: u8, sv: u8, sr: u8, cfg: u16) -> BusDevice {
    BusDevice {
        bus_address: ba,
        device_id: did,
        software_version: sv,
        software_revision: sr,
        config: cfg,
    }
}

/// The reference installation of the research notes: CGB-2, BM-2 and one mixer module.
fn reference_devices() -> Vec<BusDevice> {
    vec![
        bus(0x08, 0x21, 0x70, 0x01, 0x405A),
        bus(0x35, 0x20, 0x02, 0x04, 0xC000),
        bus(0x51, 0x14, 0x02, 0x08, 0x10),
    ]
}

const REFERENCE_VALUES: &[(u8, u16, i64)] = &[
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

fn detect(catalog: &Catalog, devices: Vec<BusDevice>, values: &[(u8, u16, i64)]) -> Installation {
    let step1 = identify(&SystemConfig {
        gateway_firmware: 450,
        bus_devices: devices,
        modbus_devices: vec![],
    });
    let preflight: PreflightValues = values
        .iter()
        .map(|&(ba, inf, v)| ((ba, inf), Value::Number(Decimal::from(v))))
        .collect();
    let step2 = build_topology(&step1, &preflight, catalog);
    assert!(step2.issues.is_empty(), "{:?}", step2.issues);
    // No preload values: conditions on them see "no value", as for a device that does not
    // answer.
    finish(step2, &PreloadValues::new(), catalog)
}

/// Per device ("template/index"): all selected parameters, and those the official GUI shows
/// (neither `NO_DISPLAY` nor `Client_NO_DISPLAY`).
fn counts(c: &Catalog, i: &Installation) -> BTreeMap<String, (usize, usize)> {
    let mut out = BTreeMap::new();
    for d in &i.devices {
        let selected: Vec<_> = i.parameters.iter().filter(|p| p.device == d.key).collect();
        let shown = selected
            .iter()
            .filter(|p| {
                c.parameter(p.ptid)
                    .is_some_and(|x| x.control != "NO_DISPLAY" && x.control != "Client_NO_DISPLAY")
            })
            .count();
        out.insert(
            format!("{}/{}", d.template, d.key.index),
            (selected.len(), shown),
        );
    }
    out
}

fn print(name: &str, c: &Catalog, i: &Installation) {
    let refresh = |r: Refresh| i.parameters.iter().filter(|p| p.refresh == r).count();
    eprintln!(
        "{name}: {} parameters (push {}, poll {}, none {}), {} writable, {} issues",
        i.parameters.len(),
        refresh(Refresh::Push),
        refresh(Refresh::Poll),
        refresh(Refresh::None),
        i.parameters.iter().filter(|p| p.writable).count(),
        i.issues.len()
    );
    for (device, (all, shown)) in counts(c, i) {
        eprintln!("  {device}: {all} selected, {shown} shown");
    }
}

#[test]
fn reference_installation() {
    let Some(c) = catalog() else { return };
    let i = detect(&c, reference_devices(), REFERENCE_VALUES);
    print("reference", &c, &i);

    let devices: Vec<(&str, u8)> = i
        .devices
        .iter()
        .map(|d| (d.template.as_str(), d.key.index))
        .collect();
    assert_eq!(
        devices,
        vec![
            ("CGB-2", 1),
            ("BM-2", 0),
            ("MM", 1),
            ("ISM", 0),
            ("MK_BM-2", 1),
            ("WWSystem_BM-2", 0),
        ]
    );
    assert!(i.bm0_master);
    let mk = i
        .devices
        .iter()
        .find(|d| d.key.dtid == dtid::MK_BM_2)
        .expect("MK_BM-2");
    assert_eq!((mk.read_bus_address, mk.write_bus_address), (0x85, 0x85));

    // Exactly one of the four MI03 variants survives.
    let mi03: Vec<u32> = i
        .parameters
        .iter()
        .map(|p| p.ptid)
        .filter(|p| [40007, 40038, 40060, 40089].contains(p))
        .collect();
    assert_eq!(mi03, vec![40007]);

    // The research simulation counted the parameters the GUI shows: 158 in total. The server
    // also registers hidden ones (preload values, busconfig values, client-hidden variants).
    let shown: BTreeMap<String, usize> = counts(&c, &i)
        .into_iter()
        .map(|(d, (_, shown))| (d, shown))
        .collect();
    let expected: BTreeMap<String, usize> = [
        ("ISM/0", 14),
        ("BM-2/0", 25),
        ("CGB-2/1", 77),
        ("MM/1", 13),
        ("MK_BM-2/1", 25),
        ("WWSystem_BM-2/0", 4),
    ]
    .into_iter()
    .map(|(d, n)| (d.to_owned(), n))
    .collect();
    assert_eq!(shown, expected);
    let n = i.parameters.len();
    assert!((158..=200).contains(&n), "{n} parameters");

    // Only the dependents of time programs and similar dialogs are missing.
    assert!(
        i.issues
            .iter()
            .all(|x| matches!(x, Issue::UnportedDependents { .. })),
        "{:?}",
        i.issues
    );
    let mi03 = i.parameters.iter().find(|p| p.ptid == 40007).expect("MI03");
    assert!(mi03.writable && mi03.expert_only);
    assert_eq!(mi03.refresh, Refresh::Poll);
    assert_eq!(
        (mi03.read_bus_address, mi03.telegrams.as_slice()),
        (0x51, &[273][..])
    );
}

/// A parameter is writable when any view reference the installer sees allows editing, as the
/// installer can change it there in the official client. The heating curve of the mixer
/// circuit is display-only in its first reference but editable in the BM-2 installer menu.
/// Loading one language changes nothing but the texts.
#[test]
fn reference_installation_with_one_language() {
    let Some(all) = catalog() else { return };
    let path = std::env::var_os("WISM_CATALOG").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/catalog.json"),
        PathBuf::from,
    );
    let file = std::io::BufReader::new(std::fs::File::open(path).expect("catalog"));
    let one = Catalog::from_reader(file, Languages::Preferred(&["en"])).expect("catalog");
    assert_eq!(one.language(), Some("en"));
    assert_eq!(one.languages(), all.languages());
    assert_eq!(
        detect(&one, reference_devices(), REFERENCE_VALUES),
        detect(&all, reference_devices(), REFERENCE_VALUES)
    );
}

#[test]
fn writable_where_any_installer_reference_allows_it() {
    let Some(c) = catalog() else { return };
    let i = detect(&c, reference_devices(), REFERENCE_VALUES);
    let mk = |ptid: u32| {
        i.parameters
            .iter()
            .find(|p| p.ptid == ptid && p.device.dtid == dtid::MK_BM_2)
            .unwrap_or_else(|| panic!("{ptid}"))
    };
    for ptid in [
        360006, 360007, 360008, 360010, 360012, 360013, 360014, 360015, 360131, 360147, 360148,
        360149, 360150,
    ] {
        assert!(mk(ptid).writable, "{ptid} should be writable");
    }
    // Values without any editable reference stay read-only.
    assert!(!mk(360011).writable);
}

#[test]
fn two_mixer_modules() {
    let Some(c) = catalog() else { return };
    let mut devices = reference_devices();
    devices.push(bus(0x52, 0x14, 0x02, 0x08, 0x10));
    let mut values = REFERENCE_VALUES.to_vec();
    values.push((0x52, 2593, 8));
    let i = detect(&c, devices, &values);
    print("two mixer modules", &c, &i);

    // The research notes estimated 25 shown parameters per mixed circuit and 21 per mixer
    // module. The conditions give the second circuit fewer: eight parameters of the BM0
    // master mode exist for circuit 1 only (`!This.IsDeviceIndex1()` in their remove
    // conditions), four views exist for circuit 2 only. Both mixer modules match the
    // reference installation.
    let counts = counts(&c, &i);
    assert_eq!(counts["MK_BM-2/1"], (31, 25));
    assert_eq!(counts["MK_BM-2/2"], (27, 21));
    assert_eq!(counts["MM/1"], (14, 13));
    assert_eq!(counts["MM/2"], (14, 13));
    let mi03: Vec<(u32, u8)> = i
        .parameters
        .iter()
        .filter(|p| [40007, 40038, 40060, 40089].contains(&p.ptid))
        .map(|p| (p.ptid, p.device.index))
        .collect();
    assert_eq!(mi03, vec![(40007, 1), (40007, 2)]);
    let mk2 = i
        .devices
        .iter()
        .find(|d| d.key.dtid == dtid::MK_BM_2 && d.key.index == 2)
        .expect("MK_BM-2/2");
    assert_eq!((mk2.read_bus_address, mk2.write_bus_address), (0x86, 0x86));
    // Parameters of the second circuit are addressed to it.
    assert!(
        i.parameters
            .iter()
            .filter(|p| p.device == mk2.key)
            .all(|p| p.read_bus_address == 0x86 && p.instance_id % 100_000 == 2)
    );
}

#[test]
fn direct_circuit_added_by_heat_generator_and_mixer_module() {
    let Some(c) = catalog() else { return };
    // CGB-2 with 0/5 adds the direct heating circuit, the mixer module with configuration 9
    // adds it again. The official client keeps one device with the properties of the last
    // copy: the mixer module hosts it.
    let values: Vec<(u8, u16, i64)> = REFERENCE_VALUES
        .iter()
        .map(|&(ba, inf, v)| match (ba, inf) {
            (0x08, 10033) => (ba, inf, 0),
            (0x08, 10075) => (ba, inf, 5),
            (0x51, 2593) => (ba, inf, 9),
            _ => (ba, inf, v),
        })
        .collect();
    let i = detect(&c, reference_devices(), &values);
    print("direct circuit twice", &c, &i);

    let devices: Vec<(&str, u8)> = i
        .devices
        .iter()
        .map(|d| (d.template.as_str(), d.key.index))
        .collect();
    assert_eq!(
        devices,
        vec![
            ("CGB-2", 1),
            ("BM-2", 0),
            ("MM", 1),
            ("ISM", 0),
            ("DHK_BM-2", 0),
            ("WWSystem_BM-2", 0),
        ]
    );
    let dhk = i
        .devices
        .iter()
        .find(|d| d.key.dtid == dtid::DHK_BM_2)
        .expect("DHK_BM-2");
    assert_eq!(dhk.host.map(|h| (h.dtid, h.index)), Some((dtid::MM, 1)));

    // The installer views of the circuit are those of the mixer module, not those of the
    // heat generator (`This.IsHostHG()` is false).
    let views: BTreeMap<&str, usize> = i
        .parameters
        .iter()
        .filter(|p| p.device == dhk.key)
        .filter_map(|p| p.view.as_ref())
        .fold(BTreeMap::new(), |mut m, v| {
            *m.entry(v.view_id.as_str()).or_insert(0) += 1;
            m
        });
    assert_eq!(
        views.get("Fachmann_Mischermodul_MM1_Mischermodul_MM1_Direkter_Heizkreis"),
        Some(&11)
    );
    assert!(
        !views.keys().any(|v| v.starts_with("Fachmann_Heizgerät")),
        "{views:?}"
    );
    assert_eq!(views.values().sum::<usize>(), 27);
}
