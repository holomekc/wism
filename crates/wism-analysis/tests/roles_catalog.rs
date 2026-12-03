//! Coverage of the role rules on the real WOLF catalog. The catalog is generated from the
//! official client and not part of the repository (see docs/data.md), so this test only runs on
//! request: `WISM_CATALOG=path/to/catalog.json cargo test -p wism-analysis -- --ignored`
//! (default path: `data/catalog.json` in the workspace).

use std::path::PathBuf;

use wism_analysis::roles::{Generator, Roles, resolve};
use wism_model::catalog::Catalog;

fn catalog() -> Catalog {
    let path = std::env::var_os("WISM_CATALOG").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/catalog.json"),
        PathBuf::from,
    );
    let json = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e} (generate it, see docs/data.md)", path.display()));
    Catalog::from_json(&json).unwrap()
}

fn roles(c: &Catalog, name: &str) -> Roles {
    resolve(c, c.device_by_name(name).unwrap())
}

/// Condensing boilers with every signal and setting the check uses.
const FULL: [&str; 8] = [
    "CGB-2",
    "CGB-2-3855",
    "CGB-2-75100",
    "MGK-2",
    "TGB-2",
    "TOB",
    "CGG-3",
    "FGB",
];
/// Older boilers: burner, flow and DHW, but no return temperature or modulation or HG40.
const PARTIAL: [&str; 5] = ["CGB", "COB", "COB-2", "CGG-2", "CGU-2"];
const HEAT_PUMPS: [&str; 3] = ["CHA", "FHA", "BWL-1S"];

#[test]
#[ignore = "needs the generated WOLF catalog"]
fn condensing_boilers_have_every_role() {
    let c = catalog();
    for name in FULL {
        let r = roles(&c, name);
        assert_eq!(r.generator, Some(Generator::Boiler), "{name}");
        assert!(r.burner.is_some(), "{name}: burner");
        assert!(r.flow.is_some(), "{name}: flow");
        assert!(r.return_temp.is_some(), "{name}: return");
        assert!(r.modulation.is_some(), "{name}: modulation");
        assert!(r.dhw_setpoint.is_some(), "{name}: DHW setpoint");
        assert!(!r.dhw_charging.is_empty(), "{name}: DHW charging");
        assert!(r.hg25.is_some(), "{name}: HG25");
        assert!(r.hg40.is_some(), "{name}: HG40");
    }
}

#[test]
#[ignore = "needs the generated WOLF catalog"]
fn older_boilers_have_the_basic_roles() {
    let c = catalog();
    for name in PARTIAL {
        let r = roles(&c, name);
        assert_eq!(r.generator, Some(Generator::Boiler), "{name}");
        assert!(r.flow.is_some(), "{name}: flow");
        assert!(r.dhw_setpoint.is_some(), "{name}: DHW setpoint");
        assert!(!r.dhw_charging.is_empty(), "{name}: DHW charging");
    }
}

#[test]
#[ignore = "needs the generated WOLF catalog"]
fn hg40_codes_are_the_configuration_numbers() {
    let c = catalog();
    for name in FULL {
        let hg40 = roles(&c, name).hg40.unwrap();
        assert!(
            hg40.codes.iter().any(|(_, code)| *code == 1),
            "{name}: {hg40:?}"
        );
    }
}

#[test]
#[ignore = "needs the generated WOLF catalog"]
fn only_heat_generators_get_a_generator() {
    let c = catalog();
    let mut found: Vec<(&str, Generator)> = c
        .devices()
        .iter()
        .filter_map(|d| resolve(&c, d).generator.map(|g| (d.name.as_str(), g)))
        .collect();
    found.sort_unstable_by_key(|(name, _)| *name);
    let mut expected: Vec<(&str, Generator)> = FULL
        .iter()
        .chain(&PARTIAL)
        .map(|n| (*n, Generator::Boiler))
        .chain(HEAT_PUMPS.iter().map(|n| (*n, Generator::HeatPump)))
        .collect();
    expected.sort_unstable_by_key(|(name, _)| *name);
    assert_eq!(found, expected);
}
