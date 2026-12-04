//! Coverage of the role rules on the real WOLF catalog, as documented in
//! docs/heating-check.md. Uses `data/catalog.json` (see docs/data.md); set `WISM_CATALOG` to
//! check another catalog.

#![allow(clippy::panic, clippy::unwrap_used)]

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
#[expect(clippy::struct_excessive_bools, reason = "one column per role")]
struct Coverage {
    burner: bool,
    flow: bool,
    return_temp: bool,
    modulation: bool,
    dhw_setpoint: bool,
    dhw_temp: bool,
    dhw_charging: bool,
    hg23: bool,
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
            dhw_temp: r.dhw_temp.is_some(),
            dhw_charging: !r.dhw_charging.is_empty(),
            hg23: r.hg23.is_some(),
            hg25: r.hg25.is_some(),
            hg40: r.hg40.is_some(),
            gas_type: !r.gas_type.is_empty(),
        }
    }
}

/// `[burner, flow, return, modulation, DHW setpoint, DHW temperature, DHW charging, HG23, HG25,
/// HG40, gas type]`
fn coverage(c: [u8; 11]) -> Coverage {
    let [
        burner,
        flow,
        return_temp,
        modulation,
        dhw_setpoint,
        dhw_temp,
        dhw_charging,
        hg23,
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
        dhw_temp,
        dhw_charging,
        hg23,
        hg25,
        hg40,
        gas_type,
    }
}

const BOILER: Option<Generator> = Some(Generator::Boiler);
const HEAT_PUMP: Option<Generator> = Some(Generator::HeatPump);

/// The coverage table of docs/heating-check.md.
const TABLE: [(&str, Option<Generator>, [u8; 11]); 16] = [
    ("CGB-2", BOILER, [1, 1, 1, 1, 1, 1, 1, 0, 1, 1, 1]),
    ("CGB-2-3855", BOILER, [1, 1, 1, 1, 1, 1, 1, 0, 1, 1, 0]),
    ("CGB-2-75100", BOILER, [1, 1, 1, 1, 1, 1, 1, 0, 1, 1, 0]),
    ("MGK-2", BOILER, [1, 1, 1, 1, 1, 1, 1, 0, 1, 1, 0]),
    ("TGB-2", BOILER, [1, 1, 1, 1, 1, 1, 1, 0, 1, 1, 0]),
    ("TOB", BOILER, [1, 1, 1, 1, 1, 1, 1, 0, 1, 1, 0]),
    ("CGG-3", BOILER, [1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0]),
    ("FGB", BOILER, [1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1]),
    ("COB-2", BOILER, [1, 1, 0, 0, 1, 1, 1, 0, 1, 1, 0]),
    ("CGG-2", BOILER, [1, 1, 0, 1, 1, 1, 1, 1, 1, 0, 0]),
    ("CGU-2", BOILER, [1, 1, 0, 1, 1, 1, 1, 1, 1, 0, 0]),
    ("CGB", BOILER, [1, 1, 1, 0, 1, 1, 1, 0, 0, 0, 0]),
    ("COB", BOILER, [1, 1, 0, 0, 1, 1, 1, 1, 1, 0, 0]),
    ("CHA", HEAT_PUMP, [1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0]),
    ("FHA", HEAT_PUMP, [1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0]),
    ("BWL-1S", HEAT_PUMP, [1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0]),
];

#[test]
fn coverage_matches_the_documented_table() {
    let c = catalog();
    for (name, generator, expected) in TABLE {
        let r = resolve(&c, c.device_by_name(name).unwrap());
        assert_eq!(r.generator, generator, "{name}");
        assert_eq!(Coverage::from(&r), coverage(expected), "{name}");
    }
}

#[test]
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

/// Templates on which a role resolves.
fn templates_with(role: impl Fn(&Roles) -> bool) -> Vec<String> {
    let c = catalog();
    let mut found: Vec<String> = c
        .devices()
        .iter()
        .filter(|d| role(&resolve(&c, d)))
        .map(|d| d.name.clone())
        .collect();
    found.sort_unstable();
    found
}

#[test]
fn the_anti_legionella_function_is_on_the_control_modules() {
    assert_eq!(
        templates_with(|r| r.anti_legionella.is_some()),
        ["BM", "BM-2"]
    );
    assert_eq!(
        templates_with(|r| r.anti_legionella_start.is_some()),
        ["BM-2"]
    );
}

#[test]
fn anti_legionella_is_off_only_for_aus() {
    let c = catalog();
    let bm2 = resolve(&c, c.device_by_name("BM-2").unwrap());
    let alf = bm2.anti_legionella.unwrap();
    assert_eq!(alf.on, [1, 2, 3, 4, 5, 6, 7, 8], "Monday … Sunday, daily");
}

/// The hygiene coverage table of docs/heating-check.md: every template with a DHW storage
/// temperature, with `[DHW setpoint, DHW charging, HG23]`.
const HYGIENE: [(&str, [u8; 3]); 24] = [
    ("CGB-2", [1, 1, 0]),
    ("CGB-2-3855", [1, 1, 0]),
    ("CGB-2-75100", [1, 1, 0]),
    ("MGK-2", [1, 1, 0]),
    ("TGB-2", [1, 1, 0]),
    ("TOB", [1, 1, 0]),
    ("COB-2", [1, 1, 0]),
    ("CGB", [1, 1, 0]),
    ("CGG-3", [1, 1, 1]),
    ("FGB", [1, 1, 1]),
    ("CGG-2", [1, 1, 1]),
    ("CGU-2", [1, 1, 1]),
    ("COB", [1, 1, 1]),
    ("CHA", [1, 1, 0]),
    ("FHA", [1, 1, 0]),
    ("BWL-1S", [1, 1, 0]),
    ("BWS-1", [1, 0, 0]),
    ("BWL-1", [1, 0, 0]),
    ("BWW-1", [1, 0, 0]),
    ("R1-2", [1, 0, 1]),
    ("R3", [1, 0, 1]),
    ("R21", [1, 0, 1]),
    ("MM", [1, 1, 0]),
    ("KM", [0, 1, 0]),
];

#[test]
fn hygiene_coverage_matches_the_documented_table() {
    let c = catalog();
    for (name, expected) in HYGIENE {
        let r = resolve(&c, c.device_by_name(name).unwrap());
        assert!(r.dhw_temp.is_some(), "{name}");
        let found = [
            r.dhw_setpoint.is_some(),
            !r.dhw_charging.is_empty(),
            r.hg23.is_some(),
        ];
        assert_eq!(found, expected.map(|x| x == 1), "{name}");
    }
}

#[test]
fn only_the_documented_templates_feed_the_hygiene_rules() {
    let mut expected: Vec<&str> = HYGIENE.iter().map(|(name, _)| *name).collect();
    expected.sort_unstable();
    assert_eq!(templates_with(|r| r.dhw_temp.is_some()), expected);
}

#[test]
fn every_heat_generator_has_a_dhw_storage_temperature() {
    for (name, _, _) in TABLE {
        assert!(HYGIENE.iter().any(|(n, _)| *n == name), "{name}");
    }
}

/// The time series the heating check analyses, e.g. to sample them more often.
#[test]
fn series_are_the_measured_roles() {
    let c = catalog();
    let cgb2 = resolve(&c, c.device_by_name("CGB-2").unwrap());
    let series = cgb2.series();
    // flow, DHW, return, modulation, burner, 3-way valve, charging pump, DHW setpoint
    assert_eq!(
        series,
        [
            180005, 180006, 180008, 180012, 180016, 180026, 180028, 180155
        ]
    );
    // settings are not series
    assert!(!series.contains(&cgb2.hg25.unwrap()));

    let circuit = resolve(&c, c.device_by_name("MK_BM-2").unwrap());
    assert_eq!(circuit.series(), [360011], "the circuit's flow temperature");
}
