//! Translation keys for Home Assistant: derived once, kept in a registry.

#![allow(clippy::unwrap_used)]

use wism_bridge::entities::{Category, Entity, EntityKind, Options};
use wism_bridge::sampling::SamplingClass;
use wism_bridge::translation::{
    Registry, RegistryError, Section, StateKey, Translation, derive, device_source, entity,
    name_source,
};
use wism_model::catalog::{Catalog, ListOption, ParameterDescriptor};

#[test]
fn keys_are_lowercase_words_joined_by_underscores() {
    assert_eq!(derive("Boiler temperature"), "boiler_temperature");
    assert_eq!(derive("0 - 10 V input"), "0_10_v_input");
    assert_eq!(
        derive("Flue gas damper / supply air damper"),
        "flue_gas_damper_supply_air_damper"
    );
    assert_eq!(derive("28\u{a0}kW"), "28_kw");
    assert_eq!(derive("Max. Speicherladezeit"), "max_speicherladezeit");
    assert_eq!(
        derive("Heating curve offset ({code})"),
        "heating_curve_offset_code"
    );
}

#[test]
fn keys_spell_out_umlauts_accents_and_symbols() {
    assert_eq!(
        derive("Kälte Außen Übergröße"),
        "kaelte_aussen_uebergroesse"
    );
    assert_eq!(derive("Café Šumava"), "cafe_sumava");
    assert_eq!(
        derive("Heating circuit + cooling circuit"),
        "heating_circuit_plus_cooling_circuit"
    );
    assert_eq!(derive("ISO ePM1 ≥ 50%(F7)"), "iso_epm1_ge_50_percent_f7");
    assert_eq!(derive("Add HG < 10 l"), "add_hg_lt_10_l");
    assert_eq!(derive("FL/RT > max."), "fl_rt_gt_max");
    assert_eq!(derive("≤ 5"), "le_5");
}

#[test]
fn texts_without_letters_or_digits_give_no_key() {
    assert_eq!(derive("---"), "");
    assert_eq!(derive("温度"), "");
}

#[test]
fn a_new_text_gets_the_key_of_its_english_text() {
    let mut registry = Registry::default();
    let key = registry.assign(Section::Names, "Kesseltemperatur", "Boiler temperature");
    assert_eq!(key, "boiler_temperature");
    assert_eq!(
        registry.key(Section::Names, "Kesseltemperatur"),
        Some("boiler_temperature")
    );
    assert_eq!(registry.key(Section::States, "Kesseltemperatur"), None);
}

#[test]
fn a_known_text_keeps_its_key_when_the_english_text_changes() {
    let mut registry = Registry::default();
    registry.assign(Section::Names, "Kesseltemperatur", "Boiler temperature");
    let key = registry.assign(
        Section::Names,
        "Kesseltemperatur",
        "Heating appliance temperature",
    );
    assert_eq!(key, "boiler_temperature");
}

#[test]
fn texts_with_the_same_english_key_are_numbered_in_order_of_assignment() {
    let mut registry = Registry::default();
    registry.assign(Section::Names, "Betriebsart", "Operating mode");
    let second = registry.assign(Section::Names, "Betriebsmodus", "Operating mode");
    let third = registry.assign(Section::Names, "Betriebsweise", "Operating  mode");
    assert_eq!(
        (second.as_str(), third.as_str()),
        ("operating_mode_2", "operating_mode_3")
    );
    // Sections are separate namespaces.
    let state = registry.assign(Section::States, "Betriebsart", "Operating mode");
    assert_eq!(state, "operating_mode");
}

#[test]
fn a_text_without_an_english_key_falls_back_to_the_german_text() {
    let mut registry = Registry::default();
    assert_eq!(registry.assign(Section::Names, "Kälte", "温度"), "kaelte");
    assert_eq!(registry.assign(Section::Names, "---", "---"), "text");
    assert_eq!(registry.assign(Section::Names, "???", "???"), "text_2");
}

#[test]
fn states_with_the_same_english_key_share_it() {
    // State keys only need to be unique per entity (see `assign_scope`).
    let mut registry = Registry::default();
    assert_eq!(registry.assign(Section::States, "Eco", "Eco"), "eco");
    assert_eq!(registry.assign(Section::States, "ECO", "ECO"), "eco");
    assert_eq!(registry.assign(Section::States, "---", "---"), "text");
    assert_eq!(registry.assign(Section::States, "???", "???"), "text");
}

#[test]
fn the_registry_round_trips_as_sorted_json() {
    let mut registry = Registry::default();
    registry.assign(Section::Names, "Zeta", "Zeta");
    registry.assign(Section::Names, "Alpha", "Alpha");
    registry.assign(Section::Devices, "Heizgerät", "Heating appliance");
    let json = registry.to_json();
    assert!(json.ends_with("}\n"));
    assert!(json.find("\"Alpha\"").unwrap() < json.find("\"Zeta\"").unwrap());
    assert_eq!(Registry::from_json(&json).unwrap(), registry);
}

#[test]
fn a_registry_with_repeated_or_invalid_keys_is_refused() {
    let repeated = r#"{"format": 1, "devices": {}, "names": {"A": "a", "B": "a"}, "states": {}}"#;
    assert!(matches!(
        Registry::from_json(repeated),
        Err(RegistryError::Repeated { .. })
    ));
    let in_scope = r#"{"format": 1, "devices": {}, "names": {}, "states": {},
        "state_keys": {"mode": {"A": "a", "B": "a"}}}"#;
    assert!(matches!(
        Registry::from_json(in_scope),
        Err(RegistryError::Repeated { .. })
    ));
    // States share keys across texts.
    let shared = r#"{"format": 1, "devices": {}, "names": {}, "states": {"A": "a", "B": "a"},
        "state_keys": {"x": {"A": "a"}, "y": {"B": "a"}}}"#;
    assert!(Registry::from_json(shared).is_ok());
    for key in ["", "_a", "a_", "a__b", "A", "a-b", "ä"] {
        let json = format!(
            r#"{{"format": 1, "devices": {{}}, "names": {{"A": "{key}"}}, "states": {{}}}}"#
        );
        assert!(
            matches!(
                Registry::from_json(&json),
                Err(RegistryError::Invalid { .. })
            ),
            "{key:?}"
        );
    }
    let format = r#"{"format": 2, "devices": {}, "names": {}, "states": {}}"#;
    assert!(matches!(
        Registry::from_json(format),
        Err(RegistryError::Format(2))
    ));
}

fn parameter(
    name: &str,
    service_code: Option<&str>,
    options: &[(i64, &str)],
) -> ParameterDescriptor {
    let mut json = serde_json::json!({
        "ptid": 1, "kind": "list", "name": name, "control": "ComboBoxText",
        "remove_condition": "False", "read_only_condition": "False",
        "inactive_condition": "False",
        "options": options.iter().map(|(value, text)| serde_json::json!({"value": value, "text": text})).collect::<Vec<_>>(),
    });
    if let Some(code) = service_code {
        json["service_code"] = code.into();
    }
    serde_json::from_value(json).unwrap()
}

#[test]
fn installer_parameters_show_their_service_code_through_a_placeholder() {
    let p = parameter("Heizkurvenabstand", Some("MI03"), &[]);
    assert_eq!(
        name_source(&p, true),
        (
            "Heizkurvenabstand ({code})".to_owned(),
            vec![("code", "MI03".to_owned())]
        )
    );
    assert_eq!(
        name_source(&p, false),
        ("Heizkurvenabstand".to_owned(), vec![])
    );
    let without_code = parameter("Heizkurvenabstand", None, &[]);
    assert_eq!(
        name_source(&without_code, true),
        ("Heizkurvenabstand".to_owned(), vec![])
    );

    let mut registry = Registry::default();
    registry.assign(
        Section::Names,
        "Heizkurvenabstand ({code})",
        "Heating curve offset ({code})",
    );
    assert_eq!(
        registry.entity_name(&p, true),
        Translation {
            key: Some("heating_curve_offset_code".to_owned()),
            placeholders: vec![("code", "MI03".to_owned())],
        }
    );
    // Not in the registry (a catalog other than the built-in one): no key.
    assert_eq!(registry.entity_name(&p, false), Translation::default());
}

#[test]
fn devices_that_share_a_name_show_their_index_through_a_placeholder() {
    assert_eq!(
        device_source("Heizgerät", None),
        ("Heizgerät".to_owned(), vec![])
    );
    assert_eq!(
        device_source("Heizgerät", Some(1)),
        (
            "Heizgerät {index}".to_owned(),
            vec![("index", "1".to_owned())]
        )
    );
    let mut registry = Registry::default();
    registry.assign(
        Section::Devices,
        "Heizgerät {index}",
        "Heating appliance {index}",
    );
    assert_eq!(
        registry.device_name("Heizgerät", Some(1)),
        Translation {
            key: Some("heating_appliance_index".to_owned()),
            placeholders: vec![("index", "1".to_owned())],
        }
    );
    assert_eq!(
        registry.device_name("Heizgerät", None),
        Translation::default()
    );
}

fn option(value: i64, text: &str) -> ListOption {
    ListOption {
        value,
        text: text.to_owned(),
    }
}

#[test]
fn states_are_keys_unique_within_their_list() {
    let mut registry = Registry::default();
    registry.assign(Section::States, "Standby", "Standby");
    registry.assign(Section::States, "Ein", "On");
    // Without a scope (a catalog other than the built-in one) keys come from the list alone.
    let states = registry.states(
        None,
        &[
            option(0, "Standby"),
            option(1, "Ein"),
            option(10, "Ein"),
            option(-1, "Ein"),
            option(3, "Unbekannt"),
        ],
    );
    let state = |value, key: &str, repeated| StateKey {
        value,
        key: key.to_owned(),
        repeated,
    };
    assert_eq!(
        states,
        [
            state(0, "standby", false),
            state(1, "on_1", true),
            state(10, "on_10", true),
            state(-1, "on_minus_1", true),
            // Not in the registry: from the German text.
            state(3, "unbekannt", false),
        ]
    );
}

#[test]
fn a_repeated_state_never_takes_the_key_of_another_state_in_its_list() {
    let mut registry = Registry::default();
    registry.assign(Section::States, "Ein", "On");
    registry.assign(Section::States, "Ein 1", "On 1");
    let keys: Vec<_> = registry
        .states(
            None,
            &[option(1, "Ein 1"), option(1, "Ein"), option(2, "Ein")],
        )
        .into_iter()
        .map(|s| s.key)
        .collect();
    assert_eq!(keys, ["on_1", "on_1_1", "on_2"]);
}

fn keys(registry: &Registry, scope: &str, options: &[ListOption]) -> Vec<String> {
    registry
        .states(Some(scope), options)
        .into_iter()
        .map(|s| s.key)
        .collect()
}

fn states_registry() -> Registry {
    let mut registry = Registry::default();
    for (text, english) in [
        ("Standby", "Standby"),
        ("Eco", "Eco"),
        ("ECO", "ECO"),
        ("Aus", "Off"),
        ("Ein", "On"),
        ("Ein 5", "On 5"),
    ] {
        registry.assign(Section::States, text, english);
    }
    registry
}

#[test]
fn the_same_text_has_the_same_key_in_every_entity() {
    let mut registry = states_registry();
    let mode = [option(0, "Standby"), option(1, "Eco")];
    let program = [option(0, "Eco"), option(1, "Aus")];
    registry.assign_scope("mode", &[&mode]);
    registry.assign_scope("program", &[&program]);
    assert_eq!(keys(&registry, "mode", &mode), ["standby", "eco"]);
    assert_eq!(keys(&registry, "program", &program), ["eco", "off"]);
}

#[test]
fn texts_with_one_key_in_one_entity_are_numbered() {
    // Parameters that share a name share the states of their entity translation.
    let mut registry = states_registry();
    let first = [option(0, "Standby"), option(1, "Eco")];
    let second = [option(0, "ECO"), option(1, "Standby")];
    registry.assign_scope("mode", &[&first, &second]);
    assert_eq!(keys(&registry, "mode", &first), ["standby", "eco_2"]);
    assert_eq!(keys(&registry, "mode", &second), ["eco", "standby"]);
    // Only there: elsewhere "Eco" keeps its key.
    registry.assign_scope("program", &[&first]);
    assert_eq!(keys(&registry, "program", &first), ["standby", "eco"]);
}

#[test]
fn the_text_most_lists_of_a_scope_have_keeps_the_key() {
    let mut registry = states_registry();
    let first = [option(0, "ECO")];
    let second = [option(0, "Eco")];
    let third = [option(1, "Eco")];
    registry.assign_scope("mode", &[&first, &second, &third]);
    assert_eq!(keys(&registry, "mode", &first), ["eco_2"]);
    assert_eq!(keys(&registry, "mode", &second), ["eco"]);
}

#[test]
fn keys_of_a_scope_are_kept_when_texts_join_it() {
    let mut registry = states_registry();
    let first = [option(0, "Eco")];
    registry.assign_scope("mode", &[&first]);
    // "ECO" sorts first, but "Eco" had the key.
    let second = [option(0, "ECO")];
    registry.assign_scope("mode", &[&first, &second]);
    assert_eq!(keys(&registry, "mode", &first), ["eco"]);
    assert_eq!(keys(&registry, "mode", &second), ["eco_2"]);
}

#[test]
fn a_text_repeated_in_its_list_gets_the_option_value() {
    let mut registry = states_registry();
    let status = [
        option(0, "Standby"),
        option(5, "Ein"),
        option(10, "Ein"),
        option(-1, "Ein"),
        option(7, "Ein 5"),
    ];
    let pump = [option(0, "Aus"), option(1, "Ein")];
    registry.assign_scope("status", &[&status, &pump]);
    let found: Vec<_> = registry
        .states(Some("status"), &status)
        .into_iter()
        .map(|s| (s.key, s.repeated))
        .collect();
    assert_eq!(
        found,
        [
            ("standby".to_owned(), false),
            ("on_5_2".to_owned(), true),
            ("on_10".to_owned(), true),
            ("on_minus_1".to_owned(), true),
            // Texts that are not repeated keep their key.
            ("on_5".to_owned(), false),
        ]
    );
    assert_eq!(keys(&registry, "status", &pump), ["off", "on"]);
}

#[test]
fn a_list_the_scope_does_not_know_gets_keys_from_the_list() {
    let mut registry = states_registry();
    registry.assign_scope("mode", &[&[option(0, "Eco")]]);
    assert_eq!(
        keys(&registry, "mode", &[option(0, "Eco"), option(1, "Neu")]),
        ["eco", "neu"]
    );
    assert_eq!(keys(&registry, "other", &[option(0, "ECO")]), ["eco"]);
}

fn served(key: &str, kind: EntityKind, category: Option<Category>) -> Entity {
    Entity {
        key: key.to_owned(),
        unique_id: format!("x_{key}"),
        name: String::new(),
        kind,
        category,
        enabled_by_default: category.is_none(),
        sampling: SamplingClass::Slow,
    }
}

#[test]
fn served_entities_are_named_by_their_parameter() {
    let catalog = Catalog::from_json(
        r#"{
      "format": 1, "source": "test", "devices": [], "views": [], "conditions": {},
      "converters": [],
      "parameters": [
        { "ptid": 7, "kind": "list", "name": "Betriebsart", "service_code": "HG07",
          "control": "ComboBoxText", "remove_condition": "False",
          "read_only_condition": "False", "inactive_condition": "False",
          "options": [ { "value": 0, "text": "Standby" }, { "value": 2, "text": "Ein" } ] }
      ]
    }"#,
    )
    .unwrap();
    let mut registry = Registry::default();
    registry.assign(Section::Names, "Betriebsart", "Operating mode");
    registry.assign(
        Section::Names,
        "Betriebsart ({code})",
        "Operating mode ({code})",
    );
    registry.assign(Section::States, "Standby", "Standby");
    registry.assign(Section::States, "Ein", "On");
    let select = EntityKind::Select {
        options: Options(vec![(0, "Standby".into()), (2, "On".into())]),
    };

    let (name, states) = entity(&registry, &catalog, &served("7", select.clone(), None));
    assert_eq!(name.key.as_deref(), Some("operating_mode"));
    let keys: Vec<_> = states
        .unwrap()
        .into_iter()
        .map(|s| (s.value, s.key))
        .collect();
    assert_eq!(keys, [(0, "standby".to_owned()), (2, "on".to_owned())]);

    // Installer parameters (they have a category) show their service code.
    let (name, _) = entity(
        &registry,
        &catalog,
        &served("7", select, Some(Category::Config)),
    );
    assert_eq!(name.key.as_deref(), Some("operating_mode_code"));
    assert_eq!(name.placeholders, [("code", "HG07".to_owned())]);

    // Not an option list: no states. Unknown parameter: nothing.
    let (_, states) = entity(&registry, &catalog, &served("7", EntityKind::Switch, None));
    assert_eq!(states, None);
    let (name, states) = entity(&registry, &catalog, &served("8", EntityKind::Switch, None));
    assert_eq!((name, states), (Translation::default(), None));
}
