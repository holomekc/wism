//! The translation files of the Home Assistant integration, generated from the catalog.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;

use serde_json::{Value, json};
use wism_bridge::translation::{Registry, Section};
use wism_model::catalog::CatalogData;
use wism_translations::{Input, Output, generate};

fn catalog(texts: &Value) -> CatalogData {
    serde_json::from_value(catalog_json(texts)).unwrap()
}

fn catalog_json(texts: &Value) -> Value {
    let mut catalog = json!({
      "format": 1, "source": "test", "conditions": {},
      "devices": [ { "dtid": 1, "name": "MM", "parameters": [
        { "ptid": 1, "expert_only": false },
        { "ptid": 2, "expert_only": false },
        { "ptid": 3, "expert_only": false }
      ] } ],
      "views": [
        { "id": "v1", "tab": "t", "group": "Mischerkreis #X#", "menu": "Benutzer", "sort": 0,
          "refs": [ { "ptid": 1, "dtid": 1, "choose": "True", "read_only": "True" },
                    { "ptid": 2, "dtid": 1, "choose": "True", "read_only": "True" },
                    { "ptid": 3, "dtid": 1, "choose": "True", "read_only": "True" },
                    { "ptid": 9, "dtid": 1, "choose": "True", "read_only": "True" } ] },
        { "id": "v2", "tab": "t", "group": "Anzeige", "menu": "Fachmann",
          "sub_menu": "Mischermodul MM#X#/Anzeige", "sort": 0,
          "refs": [ { "ptid": 4, "dtid": 1, "choose": "True", "read_only": "True" } ] }
      ],
      "parameters": [
        { "ptid": 1, "kind": "numeric", "name": "Vorlauftemperatur", "unit": "°C",
          "control": "NumericInput", "remove_condition": "False",
          "read_only_condition": "True", "inactive_condition": "False" },
        { "ptid": 2, "kind": "list", "name": "Betriebsart", "control": "ComboBoxText",
          "remove_condition": "False", "read_only_condition": "False",
          "inactive_condition": "False",
          "options": [ { "value": 0, "text": "Standby" }, { "value": 1, "text": "Automatik" },
                       { "value": 2, "text": "Automatik" } ] },
        { "ptid": 3, "kind": "list", "name": "Pumpe", "control": "ComboBoxText",
          "remove_condition": "False", "read_only_condition": "True",
          "inactive_condition": "False",
          "options": [ { "value": 0, "text": "Aus" }, { "value": 1, "text": "Ein" } ] },
        { "ptid": 4, "kind": "numeric", "name": "Heizkurvenabstand", "service_code": "MI03",
          "control": "NumericInput", "remove_condition": "False",
          "read_only_condition": "False", "inactive_condition": "False" },
        { "ptid": 5, "kind": "numeric", "name": "Nicht gezeigt", "control": "NumericInput",
          "remove_condition": "False", "read_only_condition": "True",
          "inactive_condition": "False" },
        { "ptid": 9, "kind": "numeric", "name": "Intern", "control": "NO_DISPLAY",
          "remove_condition": "False", "read_only_condition": "True",
          "inactive_condition": "False" }
      ],
      "converters": [
        { "ctid": 1, "kind": "numeric16", "telegram": 1, "format": "SS10" },
        { "ctid": 2, "kind": "numeric16", "telegram": 2, "format": "US" },
        { "ctid": 3, "kind": "numeric16", "telegram": 3, "format": "US" },
        { "ctid": 4, "kind": "numeric16", "telegram": 4, "format": "SS10" },
        { "ctid": 5, "kind": "numeric16", "telegram": 5, "format": "SS10" },
        { "ctid": 9, "kind": "numeric16", "telegram": 9, "format": "SS10" }
      ]
    });
    catalog["texts"] = texts.clone();
    catalog
}

/// Adds writable option lists to the catalog's device and user view.
/// `(ptid, name, options)`.
type List<'a> = (u32, &'a str, &'a [(i64, &'a str)]);

fn add_lists(catalog: &mut Value, lists: &[List]) {
    for (ptid, name, options) in lists {
        let options: Vec<_> = options
            .iter()
            .map(|(value, text)| json!({ "value": value, "text": text }))
            .collect();
        catalog["parameters"].as_array_mut().unwrap().push(json!({
            "ptid": ptid, "kind": "list", "name": name, "control": "ComboBoxText",
            "remove_condition": "False", "read_only_condition": "False",
            "inactive_condition": "False", "options": options
        }));
        catalog["converters"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "ctid": ptid, "kind": "numeric16", "telegram": ptid, "format": "US" }));
        catalog["devices"][0]["parameters"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "ptid": ptid, "expert_only": false }));
        catalog["views"][0]["refs"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "ptid": ptid, "dtid": 1, "choose": "True", "read_only": "True" }));
    }
}

fn texts() -> Value {
    json!({
      "Vorlauftemperatur": { "en": "Flow temperature", "fr": "Température départ" },
      "Betriebsart": { "en": "Operating mode", "fr": "Mode de fonctionnement" },
      "Standby": { "en": "Standby", "fr": "Standby" },
      "Automatik": { "en": "Automatic", "fr": "Automatique" },
      "Pumpe": { "en": "Pump", "fr": "Pompe" },
      "Heizkurvenabstand": { "en": "Heating curve offset", "fr": "Décalage courbe" },
      "Nicht gezeigt": { "en": "Not shown", "fr": "Pas montré" },
      "Mischerkreis 1": { "en": "Mixer circuit 1", "fr": "Circuit mélangeur 1", "zh": "混合回路 1" },
      "Mischermodul MM1": { "en": "Mixer module MM1", "fr": "Mixer module MM1" }
    })
}

fn strings() -> Value {
    json!({ "config": { "step": { "user": { "title": "Connect" } } } })
}

fn input(texts: &Value, registry: Registry) -> Input {
    Input {
        catalog: catalog(texts),
        registry,
        strings: strings(),
        existing: BTreeMap::from([
            (
                "fr".to_owned(),
                json!({ "config": { "step": { "user": { "title": "Connecter" } } },
                        "entity": { "sensor": { "stale": { "name": "Vieux" } } } }),
            ),
            (
                "de".to_owned(),
                json!({ "config": { "step": { "user": { "title": "Verbinden" } } } }),
            ),
        ]),
    }
}

fn file(output: &Output, language: &str) -> Value {
    serde_json::from_str(&output.files[language]).unwrap()
}

#[test]
fn english_names_every_entity_and_device_for_each_platform_it_can_be_on() {
    let output = generate(input(&texts(), Registry::default())).unwrap();
    let en = file(&output, "en");
    assert_eq!(
        en["entity"],
        json!({
          "sensor": {
            "flow_temperature": { "name": "Flow temperature" },
            "operating_mode": { "name": "Operating mode", "state": {
              "standby": "Standby", "automatic_1": "Automatic (1)", "automatic_2": "Automatic (2)"
            } },
            "heating_curve_offset_code": { "name": "Heating curve offset ({code})" }
          },
          "number": {
            "flow_temperature": { "name": "Flow temperature" },
            "heating_curve_offset_code": { "name": "Heating curve offset ({code})" }
          },
          "select": {
            "operating_mode": { "name": "Operating mode", "state": {
              "standby": "Standby", "automatic_1": "Automatic (1)", "automatic_2": "Automatic (2)"
            } }
          },
          "binary_sensor": { "pump": { "name": "Pump" } },
          "switch": { "pump": { "name": "Pump" } }
        })
    );
    assert_eq!(
        en["device"],
        json!({
          "mixer_circuit_1": { "name": "Mixer circuit 1" },
          "mixer_circuit_1_index": { "name": "Mixer circuit 1 {index}" },
          "mixer_module_mm1": { "name": "Mixer module MM1" },
          "mixer_module_mm1_index": { "name": "Mixer module MM1 {index}" }
        })
    );
    // The hand-written English texts come from strings.json.
    assert_eq!(en["config"], strings()["config"]);
}

#[test]
fn other_languages_carry_only_what_differs_from_english() {
    let output = generate(input(&texts(), Registry::default())).unwrap();
    let fr = file(&output, "fr");
    assert_eq!(
        fr["entity"]["sensor"]["operating_mode"],
        json!({ "name": "Mode de fonctionnement", "state": {
          "automatic_1": "Automatique (1)", "automatic_2": "Automatique (2)"
        } })
    );
    assert_eq!(fr["entity"]["binary_sensor"]["pump"]["name"], "Pompe");
    assert_eq!(
        fr["entity"]["sensor"]["heating_curve_offset_code"]["name"],
        "Décalage courbe ({code})"
    );
    assert_eq!(
        fr["device"],
        json!({
          "mixer_circuit_1": { "name": "Circuit mélangeur 1" },
          "mixer_circuit_1_index": { "name": "Circuit mélangeur 1 {index}" }
        })
    );
    // German is the catalog's own language.
    let de = file(&output, "de");
    assert_eq!(
        de["entity"]["select"]["operating_mode"]["state"]["standby"],
        Value::Null
    );
    assert_eq!(
        de["entity"]["select"]["operating_mode"]["state"]["automatic_2"],
        "Automatik (2)"
    );
    assert_eq!(
        de["device"]["mixer_module_mm1_index"]["name"],
        "Mischermodul MM1 {index}"
    );
}

#[test]
fn hand_written_sections_are_kept_and_generated_ones_replaced() {
    let output = generate(input(&texts(), Registry::default())).unwrap();
    let fr = file(&output, "fr");
    assert_eq!(fr["config"]["step"]["user"]["title"], "Connecter");
    assert_eq!(fr["entity"]["sensor"]["stale"], Value::Null);
    assert_eq!(
        file(&output, "de")["config"]["step"]["user"]["title"],
        "Verbinden"
    );
}

#[test]
fn languages_get_home_assistant_codes() {
    let output = generate(input(&texts(), Registry::default())).unwrap();
    let languages: Vec<_> = output.files.keys().map(String::as_str).collect();
    assert_eq!(languages, ["de", "en", "fr", "zh-Hans", "zh-Hant"]);
    assert_eq!(
        file(&output, "zh-Hans")["device"]["mixer_circuit_1"]["name"],
        "混合回路 1"
    );
}

#[test]
fn regional_languages_read_as_their_language() {
    // Home Assistant falls back from a regional language straight to English.
    let mut texts = texts();
    texts["Pumpe"]["pt"] = "Bomba".into();
    texts["Pumpe"]["es"] = "Bomba".into();
    let output = generate(input(&texts, Registry::default())).unwrap();
    assert_eq!(output.files["pt-BR"], output.files["pt"]);
    assert_eq!(output.files["es-419"], output.files["es"]);
    assert_eq!(output.files["zh-Hant"], output.files["zh-Hans"]);
}

#[test]
fn a_state_text_has_one_key_and_is_numbered_only_within_its_entity() {
    let mut texts = texts();
    texts["Eco"] = json!({ "en": "Eco" });
    texts["ECO"] = json!({ "en": "ECO" });
    texts["Modus"] = json!({ "en": "Mode" });
    let mut catalog = catalog_json(&texts);
    add_lists(
        &mut catalog,
        &[
            // Two more operating modes: they share the entity translation operating_mode.
            (6, "Betriebsart", &[(0, "Eco"), (1, "Standby")]),
            (8, "Betriebsart", &[(0, "ECO")]),
            (7, "Modus", &[(0, "Eco"), (1, "Automatik")]),
        ],
    );
    let mut input = input(&texts, Registry::default());
    input.catalog = serde_json::from_value(catalog).unwrap();
    let output = generate(input).unwrap();

    let en = file(&output, "en");
    assert_eq!(
        en["entity"]["select"]["operating_mode"]["state"],
        json!({
          "standby": "Standby", "automatic_1": "Automatic (1)", "automatic_2": "Automatic (2)",
          "eco": "ECO", "eco_2": "Eco"
        })
    );
    assert_eq!(
        en["entity"]["select"]["mode"]["state"],
        json!({ "eco": "Eco", "automatic": "Automatic" })
    );
    assert_eq!(output.registry.key(Section::States, "Eco"), Some("eco"));
    assert_eq!(output.registry.key(Section::States, "ECO"), Some("eco"));
    assert_eq!(output.registry.state_keys["operating_mode"]["Eco"], "eco_2");
    assert_eq!(output.registry.state_keys["mode"]["Eco"], "eco");
}

#[test]
fn registered_keys_are_kept_and_new_texts_added() {
    let mut registry = Registry::default();
    registry.assign(Section::Names, "Vorlauftemperatur", "Supply temperature");
    // A text that is gone from the catalog keeps its key, so it is never reused.
    registry.assign(Section::Names, "Alt", "Pump");
    let output = generate(input(&texts(), registry)).unwrap();
    let en = file(&output, "en");
    assert_eq!(
        en["entity"]["sensor"]["supply_temperature"]["name"],
        "Flow temperature"
    );
    assert_eq!(en["entity"]["switch"]["pump_2"]["name"], "Pump");
    assert_eq!(output.registry.key(Section::Names, "Alt"), Some("pump"));
    assert_eq!(
        output
            .registry
            .key(Section::Names, "Heizkurvenabstand ({code})"),
        Some("heating_curve_offset_code")
    );
    assert_eq!(
        output.registry.key(Section::States, "Automatik"),
        Some("automatic")
    );
    assert_eq!(
        output
            .registry
            .key(Section::Devices, "Mischerkreis 1 {index}"),
        Some("mixer_circuit_1_index")
    );

    // Generating again from the result changes nothing.
    let again = generate(input(&texts(), output.registry.clone())).unwrap();
    assert_eq!(again.registry, output.registry);
    assert_eq!(again.files, output.files);
}

#[test]
fn only_shown_parameters_are_named() {
    let output = generate(input(&texts(), Registry::default())).unwrap();
    assert_eq!(output.registry.key(Section::Names, "Nicht gezeigt"), None);
    assert_eq!(output.registry.key(Section::Names, "Intern"), None);
    assert!(!output.files["en"].contains("Not shown"));
}

#[test]
fn texts_home_assistant_would_refuse_are_refused() {
    for bad in ["<b>Pump</b>", "Pump {x}", "Pump }"] {
        let mut texts = texts();
        texts["Pumpe"]["fr"] = bad.into();
        let error = generate(input(&texts, Registry::default())).unwrap_err();
        assert!(error.to_string().contains("Pumpe"), "{bad}: {error}");
    }
}

#[test]
fn files_are_sorted_pretty_json_with_a_final_newline() {
    let output = generate(input(&texts(), Registry::default())).unwrap();
    let en = &output.files["en"];
    assert!(en.starts_with("{\n  \"config\""));
    assert!(en.ends_with("}\n"));
}
