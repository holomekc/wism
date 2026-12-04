//! The translation files of the Home Assistant integration (`custom_components/wism/
//! translations/<language>.json`), generated from the catalog.
//!
//! The generator owns the `entity` and `device` sections: the names of every entity the
//! integration can create (on every platform it can be on, see [`describe`]), the states of
//! option lists and the device names. State keys are unique per entity translation: the
//! states of all parameters that share it. The other sections are written by hand: English in
//! `strings.json`, other languages in their translation file, where they are kept. Keys come
//! from the registry (`wism_bridge::translation`), which is extended with new texts.
//! Languages other than English leave out texts that read as in English: Home Assistant
//! falls back to English for them.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value};
use wism_bridge::detection::device_names;
use wism_bridge::entities::{Access, EntityKind, describe};
use wism_bridge::translation::{CODE, INDEX, Registry, Section, device_source, name_source};
use wism_model::catalog::{Catalog, CatalogData, ListOption, ParameterDescriptor};

/// The sections the generator writes.
const GENERATED: [&str; 2] = ["entity", "device"];
const ENGLISH: &str = "en";

#[derive(Debug)]
pub struct Input {
    /// The catalog with every language.
    pub catalog: CatalogData,
    pub registry: Registry,
    /// The hand-written English texts (`strings.json`).
    pub strings: Value,
    /// The current translation files by Home Assistant language.
    pub existing: BTreeMap<String, Value>,
}

#[derive(Debug)]
pub struct Output {
    /// The registry with the keys of new texts added.
    pub registry: Registry,
    /// Home Assistant language → file content.
    pub files: BTreeMap<String, String>,
}

/// The Home Assistant language of a catalog language: Chinese is simplified Chinese.
pub fn ha_language(language: &str) -> &str {
    match language {
        "zh" => "zh-Hans",
        other => other,
    }
}

/// Regional Home Assistant languages and the language they get a copy of: Home Assistant
/// falls back from them to English, not to their language. (English needs no copy.)
const REGIONAL: [(&str, &str); 3] = [("es-419", "es"), ("pt-BR", "pt"), ("zh-Hant", "zh-Hans")];

/// A text in every language: the translated German text and a suffix that is the same in
/// all languages (a placeholder or an option value).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Text {
    german: String,
    suffix: String,
}

impl Text {
    fn new(german: &str, suffix: String) -> Self {
        Self {
            german: german.to_owned(),
            suffix,
        }
    }

    fn source(&self) -> String {
        format!("{}{}", self.german, self.suffix)
    }

    fn in_language(&self, catalog: &Catalog, language: &str) -> String {
        format!(
            "{}{}",
            catalog.translate(&self.german, language),
            self.suffix
        )
    }
}

#[derive(Debug, Default)]
struct EntityTexts {
    name: Option<Text>,
    /// State key → text.
    states: BTreeMap<String, Text>,
}

pub fn generate(input: Input) -> Result<Output> {
    let Input {
        catalog,
        mut registry,
        strings,
        existing,
    } = input;
    let texts: BTreeSet<String> = catalog.texts.keys().cloned().collect();
    let catalog = Catalog::new(catalog).context("loading the catalog")?;

    let shown = shown(&catalog);
    // New texts get keys in sorted order, so the numbering of equal keys is deterministic.
    let mut names = BTreeSet::new();
    let mut options = BTreeSet::new();
    for (ptid, expert, has_options) in &shown {
        let Some(p) = catalog.parameter(*ptid) else {
            continue;
        };
        names.insert(name_text(p, *expert));
        if *has_options {
            options.extend(p.options.iter().map(|o| Text::new(&o.text, String::new())));
        }
    }
    let mut devices = BTreeSet::new();
    for name in device_names(&catalog, &texts) {
        for index in [None, Some(0)] {
            let (source, _) = device_source(name, index);
            let suffix = source[name.len()..].to_owned();
            devices.insert(Text::new(name, suffix));
        }
    }
    let english = |t: &Text| t.in_language(&catalog, ENGLISH);
    for (section, set) in [
        (Section::Names, &names),
        (Section::States, &options),
        (Section::Devices, &devices),
    ] {
        let mut sorted: Vec<&Text> = set.iter().collect();
        sorted.sort_by_key(|t| t.source());
        for text in sorted {
            registry.assign(section, &text.source(), &english(text));
        }
    }
    // The states of the parameters that share an entity translation get keys unique there.
    let mut scopes: BTreeMap<String, Vec<&[ListOption]>> = BTreeMap::new();
    for (ptid, expert, has_options) in &shown {
        let Some(p) = catalog.parameter(*ptid).filter(|_| *has_options) else {
            continue;
        };
        let key = registry
            .key(Section::Names, &name_text(p, *expert).source())
            .context("a name without key")?;
        scopes.entry(key.to_owned()).or_default().push(&p.options);
    }
    for (scope, lists) in &scopes {
        registry.assign_scope(scope, lists);
    }

    // (platform, key) → texts.
    let mut entities: BTreeMap<(&'static str, String), EntityTexts> = BTreeMap::new();
    for (ptid, expert, _) in &shown {
        let Some(p) = catalog.parameter(*ptid) else {
            continue;
        };
        let name = name_text(p, *expert);
        let key = registry
            .key(Section::Names, &name.source())
            .context("a name without key")?
            .to_owned();
        for platform in platforms(&catalog, *ptid, *expert) {
            let entry = entities.entry((platform.name, key.clone())).or_default();
            entry.name = Some(name.clone());
            if !platform.options {
                continue;
            }
            for (state, option) in registry
                .states(Some(&key), &p.options)
                .into_iter()
                .zip(&p.options)
            {
                let suffix = if state.repeated {
                    format!(" ({})", state.value)
                } else {
                    String::new()
                };
                let text = Text::new(&option.text, suffix);
                match entry.states.get(&state.key) {
                    Some(known) if *known != text => bail!(
                        "{platform}.{key}: state {state} is {a:?} and {b:?}; map one of the texts \
                         to another key in the registry",
                        platform = platform.name,
                        state = state.key,
                        a = known.source(),
                        b = text.source(),
                    ),
                    _ => {
                        entry.states.insert(state.key, text);
                    }
                }
            }
        }
    }
    let device_keys: BTreeMap<String, Text> = devices
        .into_iter()
        .map(|t| {
            let key = registry
                .key(Section::Devices, &t.source())
                .unwrap_or_default();
            (key.to_owned(), t)
        })
        .collect();

    let mut files = BTreeMap::new();
    let english_sections = sections(&catalog, &entities, &device_keys, ENGLISH, None)?;
    for language in catalog.languages() {
        let code = ha_language(language);
        let mut file = if language == ENGLISH {
            object(&strings).context("strings.json is not an object")?
        } else {
            let mut kept = existing.get(code).and_then(object).unwrap_or_default();
            kept.retain(|k, _| !GENERATED.contains(&k.as_str()));
            kept
        };
        let generated = if language == ENGLISH {
            english_sections.clone()
        } else {
            sections(
                &catalog,
                &entities,
                &device_keys,
                language,
                Some(&english_sections),
            )?
        };
        file.extend(generated);
        let mut json = serde_json::to_string_pretty(&Value::Object(file))?;
        json.push('\n');
        files.insert(code.to_owned(), json);
    }
    for (regional, language) in REGIONAL {
        if let Some(file) = files.get(language).cloned() {
            files.insert(regional.to_owned(), file);
        }
    }
    Ok(Output { registry, files })
}

/// `(ptid, installer parameter, shown as option list on some platform)` of every parameter
/// a device can show: in the views of its template or listed by it, as detection selects
/// them.
fn shown(catalog: &Catalog) -> BTreeSet<(u32, bool, bool)> {
    let mut shown = BTreeSet::new();
    for template in catalog.devices() {
        let refs = catalog
            .views_for(template.dtid)
            .flat_map(|v| &v.refs)
            .filter(|r| r.dtid == template.dtid)
            .map(|r| r.ptid);
        let listed = template.parameters.iter().map(|p| p.ptid);
        for ptid in refs.chain(listed) {
            let expert = template.expert_only(ptid);
            let on = platforms(catalog, ptid, expert);
            if !on.is_empty() {
                shown.insert((ptid, expert, on.iter().any(|p| p.options)));
            }
        }
    }
    shown
}

#[derive(Debug, Clone, Copy)]
struct Platform {
    name: &'static str,
    options: bool,
}

/// The platforms a parameter can be on: writable, and read-only (the installation does not
/// allow writing it, or the integration is in read-only mode).
fn platforms(catalog: &Catalog, ptid: u32, expert: bool) -> Vec<Platform> {
    [false, true]
        .into_iter()
        .filter_map(|writable| describe(catalog, ptid, Access { writable, expert }, "de"))
        .map(|d| Platform {
            name: d.kind.platform(),
            options: matches!(d.kind, EntityKind::Enum { .. } | EntityKind::Select { .. }),
        })
        .collect()
}

fn name_text(p: &ParameterDescriptor, expert: bool) -> Text {
    let (source, _) = name_source(p, expert);
    let suffix = source[p.name.len()..].to_owned();
    Text::new(&p.name, suffix)
}

/// The `entity` and `device` sections in `language`; without texts that read as in
/// `english`.
fn sections(
    catalog: &Catalog,
    entities: &BTreeMap<(&'static str, String), EntityTexts>,
    devices: &BTreeMap<String, Text>,
    language: &str,
    english: Option<&Map<String, Value>>,
) -> Result<Map<String, Value>> {
    let text = |t: &Text, path: &[&str], placeholders: bool| -> Result<Option<Value>> {
        let translated = t.in_language(catalog, language);
        check(&translated, placeholders)
            .with_context(|| format!("{language}: {:?} ({})", t.source(), path.join(".")))?;
        let same = english.is_some_and(|en| lookup(en, path) == Some(translated.as_str()));
        Ok((!same).then_some(Value::String(translated)))
    };
    let mut entity = Map::new();
    for ((platform, key), texts) in entities {
        let mut entry = Map::new();
        if let Some(name) = &texts.name
            && let Some(value) = text(name, &["entity", platform, key, "name"], true)?
        {
            entry.insert("name".to_owned(), value);
        }
        let mut states = Map::new();
        for (state, t) in &texts.states {
            if let Some(value) = text(t, &["entity", platform, key, "state", state], false)? {
                states.insert(state.clone(), value);
            }
        }
        if !states.is_empty() {
            entry.insert("state".to_owned(), Value::Object(states));
        }
        if !entry.is_empty() {
            insert(&mut entity, &[platform, key], Value::Object(entry));
        }
    }
    let mut device = Map::new();
    for (key, t) in devices {
        if let Some(value) = text(t, &["device", key, "name"], true)? {
            insert(&mut device, &[key], serde_json::json!({ "name": value }));
        }
    }
    let mut sections = Map::new();
    for (name, section) in [("entity", entity), ("device", device)] {
        if !section.is_empty() {
            sections.insert(name.to_owned(), Value::Object(section));
        }
    }
    Ok(sections)
}

/// What Home Assistant accepts in a translation (hassfest): no HTML, no leading or trailing
/// spaces, and braces only around wism's placeholders, in names.
fn check(text: &str, placeholders: bool) -> Result<()> {
    if text.trim() != text || text.is_empty() {
        bail!("empty or with leading or trailing spaces");
    }
    let tag = |(start, _): (usize, &str)| {
        text[start + 1..].starts_with(|c: char| c.is_ascii_alphabetic())
            && text[start..].contains('>')
    };
    if text.match_indices('<').any(tag) {
        bail!("looks like HTML");
    }
    let mut rest = text.to_owned();
    if placeholders {
        for placeholder in [CODE, INDEX] {
            rest = rest.replace(&format!("{{{placeholder}}}"), "");
        }
    }
    if rest.contains(['{', '}']) {
        bail!("braces are placeholders in Home Assistant");
    }
    Ok(())
}

fn object(value: &Value) -> Option<Map<String, Value>> {
    value.as_object().cloned()
}

fn lookup<'a>(map: &'a Map<String, Value>, path: &[&str]) -> Option<&'a str> {
    let (last, parents) = path.split_last()?;
    let mut map = map;
    for key in parents {
        map = map.get(*key)?.as_object()?;
    }
    map.get(*last)?.as_str()
}

fn insert(map: &mut Map<String, Value>, path: &[&str], value: Value) {
    let Some((last, parents)) = path.split_last() else {
        return;
    };
    let mut map = map;
    for key in parents {
        let entry = map
            .entry((*key).to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
        if !entry.is_object() {
            *entry = Value::Object(Map::new());
        }
        let Value::Object(inner) = entry else {
            return;
        };
        map = inner;
    }
    map.insert((*last).to_owned(), value);
}
