//! The catalog is the WOLF data set (devices, parameters, converters, views, conditions,
//! texts) in the compact form produced by `wism-datagen`.

#![allow(clippy::unwrap_used)]

use rust_decimal::Decimal;
use wism_model::catalog::{Catalog, CatalogError, ConverterSpec, DescriptorKind, Languages};
use wism_model::convert::{BinaryWidth, Converter, Numeric16Kind};

const SAMPLE: &str = r#"{
  "format": 1,
  "source": "test",
  "devices": [
    { "dtid": 180000, "name": "CGB-2", "parameters": [
      { "ptid": 180001, "expert_only": false, "schematic": true },
      { "ptid": 180002, "preload": true }
    ] }
  ],
  "parameters": [
    { "ptid": 180001, "kind": "numeric", "name": "Kesseltemperatur", "service_code": "HG01",
      "unit": "°C", "control": "NumericInput", "remove_condition": "C_1",
      "read_only_condition": "True", "inactive_condition": "False",
      "min": "5", "max": "30", "step": "0.5", "decimals": 1 },
    { "ptid": 180002, "kind": "list", "name": "Betriebsart", "control": "ComboBoxText",
      "remove_condition": "False", "read_only_condition": "False", "inactive_condition": "False",
      "options": [ { "value": 0, "text": "Aus" }, { "value": 1, "text": "Ein" } ] }
  ],
  "converters": [
    { "ctid": 180001, "kind": "numeric16", "telegram": 5, "format": "SS10", "service_read": 7 },
    { "ctid": 180002, "kind": "numeric32", "low": 552, "high": 553, "processing": "Firmware" },
    { "ctid": 180003, "kind": "bit", "telegram": 370, "bit": 3, "on_value": 1, "format": "US" },
    { "ctid": 180004, "kind": "mixer", "open": 86, "close": 87 },
    { "ctid": 180005, "kind": "timeprog", "telegrams": [5248, 5249, 5250] },
    { "ctid": 180006, "kind": "unsupported", "template": "ModbusNumericConverterTemplate" },
    { "ctid": 180007, "kind": "numeric16", "telegram": 101, "format": "READONLY_Bit4to7" }
  ],
  "views": [
    { "id": "v1", "tab": "Wärmeerzeuger #X#", "group": "Anzeigewerte", "menu": "Benutzer",
      "sort": 2, "refs": [ { "ptid": 180001, "dtid": 180000, "choose": "True", "read_only": "C_0" } ] }
  ],
  "conditions": {
    "C_0": "User == null || User.HasReadOnly()",
    "C_1": "Busconfig.HasMK(1)"
  },
  "faults": [ { "id": 1, "code": 1, "dtids": [180000], "text": "STB Übertemperatur" } ],
  "texts": { "Kesseltemperatur": { "en": "Boiler temperature", "fr": "Température chaudière" } }
}"#;

#[test]
fn loads_and_indexes_the_data() {
    let catalog = Catalog::from_json(SAMPLE).unwrap();
    let device = catalog.device(180000).unwrap();
    assert_eq!(device.name, "CGB-2");
    // ExpertOnly defaults to true, Preload to false
    assert!(!device.parameters[0].expert_only && !device.parameters[0].preload);
    assert!(device.parameters[1].expert_only && device.parameters[1].preload);
    // Schematic (shown in the plant schematic) defaults to false
    assert!(device.parameters[0].schematic && !device.parameters[1].schematic);
    // A parameter the template does not list counts as installer parameter
    assert!(!device.expert_only(180001));
    assert!(device.expert_only(180002));
    assert!(device.expert_only(180003));

    let p = catalog.parameter(180001).unwrap();
    assert_eq!(p.kind, DescriptorKind::Numeric);
    assert_eq!(p.service_code.as_deref(), Some("HG01"));
    assert_eq!(p.step, Some(Decimal::new(5, 1)));
    assert_eq!(catalog.parameter(180002).unwrap().options[1].text, "Ein");
    assert!(catalog.parameter(999).is_none());

    assert_eq!(catalog.views_for(180000).count(), 1);
    assert_eq!(catalog.views_for(170000).count(), 0);
    assert_eq!(
        catalog.faults_for(180000, 1).unwrap().text,
        "STB Übertemperatur"
    );
}

#[test]
fn compiles_conditions_once() {
    let catalog = Catalog::from_json(SAMPLE).unwrap();
    assert!(catalog.condition("C_1").is_some());
    assert!(
        catalog.condition("True").is_some(),
        "constants are built in"
    );
    assert!(catalog.condition("C_404").is_none());
}

#[test]
fn rejects_references_to_unknown_or_invalid_conditions() {
    let broken = SAMPLE.replace(
        "\"C_1\": \"Busconfig.HasMK(1)\"",
        "\"C_1\": \"Busconfig.Nope()\"",
    );
    assert!(matches!(
        Catalog::from_json(&broken),
        Err(CatalogError::Condition { .. })
    ));
    let dangling = SAMPLE.replace(
        "\"remove_condition\": \"C_1\"",
        "\"remove_condition\": \"C_9\"",
    );
    assert!(matches!(
        Catalog::from_json(&dangling),
        Err(CatalogError::UnknownCondition { .. })
    ));
    let unknown_format = SAMPLE.replace("\"format\": 1", "\"format\": 99");
    assert!(matches!(
        Catalog::from_json(&unknown_format),
        Err(CatalogError::Format(99))
    ));
}

#[test]
fn maps_converter_templates_to_converters_and_telegrams() {
    let catalog = Catalog::from_json(SAMPLE).unwrap();
    let c = |ctid| catalog.converter(ctid).unwrap();

    assert_eq!(
        c(180001).spec.converter(),
        Some(Converter::Numeric16(Numeric16Kind::Ss10))
    );
    assert_eq!(c(180001).spec.telegrams(), vec![5]);
    assert_eq!(c(180001).service_read, Some(7));

    // multi-telegram values are read high word first, as the converters expect
    assert_eq!(c(180002).spec.converter(), Some(Converter::Numeric32));
    assert_eq!(c(180002).spec.telegrams(), vec![553, 552]);
    assert_eq!(c(180002).processing.as_deref(), Some("Firmware"));

    assert_eq!(
        c(180003).spec.converter(),
        Some(Converter::BinaryReadOnly {
            width: BinaryWidth::Word,
            bit: Some(3),
            on_value: 1
        })
    );
    assert_eq!(c(180004).spec.converter(), Some(Converter::MixerState));
    assert_eq!(c(180004).spec.telegrams(), vec![86, 87]);
    assert_eq!(c(180005).spec.telegrams(), vec![5248, 5249, 5250]);
    assert_eq!(c(180006).spec.converter(), None);
    assert!(c(180006).spec.telegrams().is_empty());
    assert_eq!(c(180007).spec.converter(), Some(Converter::HighNibble));
    assert!(matches!(c(180007).spec, ConverterSpec::Numeric16 { .. }));
}

#[test]
fn translates_with_german_fallback() {
    let catalog = Catalog::from_json(SAMPLE).unwrap();
    assert_eq!(
        catalog.translate("Kesseltemperatur", "en"),
        "Boiler temperature"
    );
    assert_eq!(
        catalog.translate("Kesseltemperatur", "de"),
        "Kesseltemperatur"
    );
    assert_eq!(
        catalog.translate("Kesseltemperatur", "xx"),
        "Kesseltemperatur"
    );
    assert_eq!(catalog.translate("Unbekannt", "en"), "Unbekannt");
}

#[test]
fn rejects_duplicate_ids() {
    let dup_param = SAMPLE.replace(
        "\"ptid\": 180002, \"kind\": \"list\"",
        "\"ptid\": 180001, \"kind\": \"list\"",
    );
    assert!(matches!(
        Catalog::from_json(&dup_param),
        Err(CatalogError::Duplicate { .. })
    ));
    let dup_converter = SAMPLE.replace("\"ctid\": 180002", "\"ctid\": 180001");
    assert!(matches!(
        Catalog::from_json(&dup_converter),
        Err(CatalogError::Duplicate { .. })
    ));
}

#[test]
fn binary_converter_width_follows_the_format() {
    let json = SAMPLE.replace(
        r#"{ "ctid": 180003, "kind": "bit", "telegram": 370, "bit": 3, "on_value": 1, "format": "US" }"#,
        r#"{ "ctid": 180003, "kind": "bit", "telegram": 370, "on_value": 2, "format": "UC" }"#,
    );
    let catalog = Catalog::from_json(&json).unwrap();
    assert_eq!(
        catalog.converter(180003).unwrap().spec.converter(),
        Some(Converter::BinaryReadOnly {
            width: BinaryWidth::Byte,
            bit: None,
            on_value: 2
        })
    );
}

fn only(json: &str, languages: &[&str]) -> Catalog {
    Catalog::from_reader(json.as_bytes(), Languages::Preferred(languages)).unwrap()
}

#[test]
fn keeps_the_texts_of_one_language_only() {
    let catalog = only(SAMPLE, &["en"]);
    assert_eq!(catalog.language(), Some("en"));
    assert_eq!(
        catalog.translate("Kesseltemperatur", "en"),
        "Boiler temperature"
    );
    // other languages are not loaded: German, as for a language the catalog lacks
    assert_eq!(
        catalog.translate("Kesseltemperatur", "fr"),
        "Kesseltemperatur"
    );
    assert!(catalog.loaded("en") && catalog.loaded("de") && !catalog.loaded("fr"));
    // every language of the data is still known
    assert_eq!(catalog.languages(), ["de", "en", "fr"]);
}

#[test]
fn keeps_the_first_preferred_language_the_data_has() {
    assert_eq!(only(SAMPLE, &["de-CH", "fr", "en"]).language(), Some("fr"));
    assert_eq!(
        only(SAMPLE, &["ja", "en"]).translate("Kesseltemperatur", "en"),
        "Boiler temperature"
    );
    // German is the language of the data itself
    let german = only(SAMPLE, &["de", "en"]);
    assert_eq!(german.language(), Some("de"));
    assert!(!german.loaded("en"));
    assert_eq!(only(SAMPLE, &["ja"]).language(), Some("de"));
    assert_eq!(only(SAMPLE, &[]).language(), Some("de"));
}

#[test]
fn loads_the_same_data_with_one_language_as_with_all() {
    let all = Catalog::from_json(SAMPLE).unwrap();
    assert_eq!(all.language(), None);
    assert!(all.loaded("en") && all.loaded("fr"));
    let one = only(SAMPLE, &["en"]);
    assert_eq!(one.source(), all.source());
    assert_eq!(one.devices(), all.devices());
    assert_eq!(one.parameter(180001), all.parameter(180001));
    assert_eq!(one.converters(), all.converters());
    assert_eq!(one.views_for(180000).count(), 1);
    assert!(one.condition("C_1").is_some());
    assert_eq!(one.faults_for(180000, 1), all.faults_for(180000, 1));
    let reader = Catalog::from_reader(SAMPLE.as_bytes(), Languages::All).unwrap();
    assert_eq!(reader.languages(), all.languages());
    assert_eq!(
        reader.translate("Kesseltemperatur", "fr"),
        "Température chaudière"
    );
}

#[test]
fn loading_with_one_language_checks_the_data_as_well() {
    let unknown_format = SAMPLE.replace("\"format\": 1", "\"format\": 99");
    assert!(matches!(
        Catalog::from_reader(unknown_format.as_bytes(), Languages::Preferred(&["en"])),
        Err(CatalogError::Format(99))
    ));
    let without_devices = SAMPLE.replace("\"devices\"", "\"other\"");
    assert!(matches!(
        Catalog::from_reader(without_devices.as_bytes(), Languages::Preferred(&["en"])),
        Err(CatalogError::Json(_))
    ));
    let truncated = &SAMPLE[..SAMPLE.len() / 2];
    assert!(matches!(
        Catalog::from_reader(truncated.as_bytes(), Languages::Preferred(&["en"])),
        Err(CatalogError::Json(_))
    ));
    // optional parts may be missing, unknown ones are ignored
    let minimal = r#"{"format":1,"source":"test","devices":[],"views":[],"conditions":{},
        "parameters":[],"converters":[],"fault_messages":[]}"#;
    assert_eq!(only(minimal, &["en"]).languages(), ["de"]);
}
