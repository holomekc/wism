//! Coverage of the role rules on the real WOLF catalog, as documented in
//! docs/heating-check.md. The catalog is generated from the official client and not part of the
//! repository (see docs/data.md), so this test only runs on request:
//! `WISM_CATALOG=path/to/catalog.json cargo test -p wism-analysis -- --ignored`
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

/// Which roles resolve, in the column order of the coverage table.
#[derive(Debug, PartialEq, Eq)]
struct Coverage {
    burner: bool,
    flow: bool,
    return_temp: bool,
    modulation: bool,
    dhw_setpoint: bool,
    dhw_charging: bool,
    hg25: bool,
    hg40: bool,
    gas_type: bool,
}

impl From<&Roles> for Coverage {
    fn from(r: &Roles) -> Self {
        Self {
            burner: r.burner.is_some(),
            flow: r.flow.is_some(),
            return_temp: r.return_temp.is_some(),
            modulation: r.modulation.is_some(),
            dhw_setpoint: r.dhw_setpoint.is_some(),
            dhw_charging: !r.dhw_charging.is_empty(),
            hg25: r.hg25.is_some(),
            hg40: r.hg40.is_some(),
            gas_type: !r.gas_type.is_empty(),
        }
    }
}

/// `[burner, flow, return, modulation, DHW setpoint, DHW charging, HG25, HG40, gas type]`
fn coverage(c: [u8; 9]) -> Coverage {
    let [
        burner,
        flow,
        return_temp,
        modulation,
        dhw_setpoint,
        dhw_charging,
        hg25,
        hg40,
        gas_type,
    ] = c.map(|x| x == 1);
    Coverage {
        burner,
        flow,
        return_temp,
        modulation,
        dhw_setpoint,
        dhw_charging,
        hg25,
        hg40,
        gas_type,
    }
}

const BOILER: Option<Generator> = Some(Generator::Boiler);
const HEAT_PUMP: Option<Generator> = Some(Generator::HeatPump);

/// The coverage table of docs/heating-check.md.
const TABLE: [(&str, Option<Generator>, [u8; 9]); 16] = [
    ("CGB-2", BOILER, [1, 1, 1, 1, 1, 1, 1, 1, 1]),
    ("CGB-2-3855", BOILER, [1, 1, 1, 1, 1, 1, 1, 1, 0]),
    ("CGB-2-75100", BOILER, [1, 1, 1, 1, 1, 1, 1, 1, 0]),
    ("MGK-2", BOILER, [1, 1, 1, 1, 1, 1, 1, 1, 0]),
    ("TGB-2", BOILER, [1, 1, 1, 1, 1, 1, 1, 1, 0]),
    ("TOB", BOILER, [1, 1, 1, 1, 1, 1, 1, 1, 0]),
    ("CGG-3", BOILER, [1, 1, 1, 1, 1, 1, 1, 1, 0]),
    ("FGB", BOILER, [1, 1, 1, 1, 1, 1, 1, 1, 1]),
    ("COB-2", BOILER, [1, 1, 0, 0, 1, 1, 1, 1, 0]),
    ("CGG-2", BOILER, [1, 1, 0, 1, 1, 1, 1, 0, 0]),
    ("CGU-2", BOILER, [1, 1, 0, 1, 1, 1, 1, 0, 0]),
    ("CGB", BOILER, [1, 1, 1, 0, 1, 1, 0, 0, 0]),
    ("COB", BOILER, [1, 1, 0, 0, 1, 1, 1, 0, 0]),
    ("CHA", HEAT_PUMP, [1, 1, 1, 1, 1, 1, 0, 0, 0]),
    ("FHA", HEAT_PUMP, [1, 1, 1, 1, 1, 1, 0, 0, 0]),
    ("BWL-1S", HEAT_PUMP, [1, 1, 1, 1, 1, 1, 0, 0, 0]),
];

#[test]
#[ignore = "needs the generated WOLF catalog"]
fn coverage_matches_the_documented_table() {
    let c = catalog();
    for (name, generator, expected) in TABLE {
        let r = resolve(&c, c.device_by_name(name).unwrap());
        assert_eq!(r.generator, generator, "{name}");
        assert_eq!(Coverage::from(&r), coverage(expected), "{name}");
    }
}

#[test]
#[ignore = "needs the generated WOLF catalog"]
fn only_the_documented_templates_get_a_generator() {
    let c = catalog();
    let mut found: Vec<&str> = c
        .devices()
        .iter()
        .filter(|d| resolve(&c, d).generator.is_some())
        .map(|d| d.name.as_str())
        .collect();
    found.sort_unstable();
    let mut expected: Vec<&str> = TABLE.iter().map(|(name, _, _)| *name).collect();
    expected.sort_unstable();
    assert_eq!(found, expected);
}

#[test]
#[ignore = "needs the generated WOLF catalog"]
fn hg40_codes_are_the_configuration_numbers() {
    let c = catalog();
    for (name, _, _) in TABLE {
        if let Some(hg40) = resolve(&c, c.device_by_name(name).unwrap()).hg40 {
            assert!(
                hg40.codes.iter().any(|(_, code)| *code == 1),
                "{name}: {hg40:?}"
            );
        }
    }
}
