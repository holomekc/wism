//! Translation keys for Home Assistant.
//!
//! The Home Assistant integration names entities, their states and devices through its
//! translation files, by key, so Home Assistant shows them in its language. A key is derived
//! once from the English text of a German catalog text ([`derive()`]) and kept in a registry
//! (`data/translation-keys.json`, built in with `wism-data`): it does not change when WOLF
//! changes the English text, and it is never given to another text. Texts whose English key
//! is taken get the next free number (`operating_mode_2`), in the order they are first
//! assigned. `tools/wism-translations` extends the registry and writes the translation files.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use wism_model::catalog::{Catalog, ListOption, ParameterDescriptor};

use crate::entities::{Entity, EntityKind};

/// Version of the registry file.
pub const FORMAT: u32 = 1;
/// Placeholder of an installer parameter's service code (`MI03`).
pub const CODE: &str = "code";
/// Placeholder of the index of devices that share a name.
pub const INDEX: &str = "index";
/// Key of texts without letters or digits.
const FALLBACK: &str = "text";

/// Text placeholders, e.g. `[("code", "MI03")]`.
pub type Placeholders = Vec<(&'static str, String)>;

#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    #[error("invalid registry: {0}")]
    Json(#[from] serde_json::Error),
    #[error("registry format {0}, expected {FORMAT}")]
    Format(u32),
    #[error("{section}: key {key:?} of {text:?} is not a valid translation key")]
    Invalid {
        section: &'static str,
        text: String,
        key: String,
    },
    #[error("{section}: key {key:?} is used for more than one text")]
    Repeated { section: &'static str, key: String },
}

/// The namespaces of keys: Home Assistant looks them up in different parts of its
/// translation files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    /// `device.<key>.name`.
    Devices,
    /// `entity.<platform>.<key>.name`.
    Names,
    /// `entity.<platform>.<entity key>.state.<key>`.
    States,
}

impl Section {
    fn as_str(self) -> &'static str {
        match self {
            Self::Devices => "devices",
            Self::Names => "names",
            Self::States => "states",
        }
    }
}

/// German text (with placeholders, see [`name_source`] and [`device_source`]) → key, per
/// section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registry {
    pub format: u32,
    pub devices: BTreeMap<String, String>,
    pub names: BTreeMap<String, String>,
    pub states: BTreeMap<String, String>,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            format: FORMAT,
            devices: BTreeMap::new(),
            names: BTreeMap::new(),
            states: BTreeMap::new(),
        }
    }
}

/// How Home Assistant names an entity or device.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Translation {
    /// `None` if the registry does not know the text (a catalog other than the built-in
    /// one): use the name from the catalog instead.
    pub key: Option<String>,
    pub placeholders: Placeholders,
}

/// The state key of one option of a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateKey {
    pub value: i64,
    pub key: String,
    /// The list has the option's text more than once: its text is shown with the value,
    /// `On (10)`.
    pub repeated: bool,
}

impl Registry {
    pub fn from_json(json: &str) -> Result<Self, RegistryError> {
        let registry: Self = serde_json::from_str(json)?;
        if registry.format != FORMAT {
            return Err(RegistryError::Format(registry.format));
        }
        for section in [Section::Devices, Section::Names, Section::States] {
            let mut seen = HashSet::new();
            for (text, key) in registry.section(section) {
                if !is_valid(key) {
                    return Err(RegistryError::Invalid {
                        section: section.as_str(),
                        text: text.clone(),
                        key: key.clone(),
                    });
                }
                if !seen.insert(key) {
                    return Err(RegistryError::Repeated {
                        section: section.as_str(),
                        key: key.clone(),
                    });
                }
            }
        }
        Ok(registry)
    }

    /// Pretty-printed with sorted keys and a final newline, so it diffs well.
    pub fn to_json(&self) -> String {
        // A map of strings always serializes.
        let mut json = serde_json::to_string_pretty(self).unwrap_or_default();
        json.push('\n');
        json
    }

    pub fn key(&self, section: Section, text: &str) -> Option<&str> {
        self.section(section).get(text).map(String::as_str)
    }

    /// The key of `text`: the registered one, else a new one from `english` (from the German
    /// text if that has no letters or digits), numbered if another text has it.
    pub fn assign(&mut self, section: Section, text: &str, english: &str) -> String {
        if let Some(key) = self.key(section, text) {
            return key.to_owned();
        }
        let base = [derive(english), derive(text)]
            .into_iter()
            .find(|k| !k.is_empty())
            .unwrap_or_else(|| FALLBACK.to_owned());
        let taken: HashSet<&str> = self.section(section).values().map(String::as_str).collect();
        let mut key = base.clone();
        let mut n = 1;
        while taken.contains(key.as_str()) {
            n += 1;
            key = format!("{base}_{n}");
        }
        self.section_mut(section)
            .insert(text.to_owned(), key.clone());
        key
    }

    /// The name of a parameter's entity; installer parameters show their service code.
    pub fn entity_name(&self, parameter: &ParameterDescriptor, expert: bool) -> Translation {
        let (text, placeholders) = name_source(parameter, expert);
        self.translation(Section::Names, &text, placeholders)
    }

    /// The name of a device; `index` if several devices share the name.
    pub fn device_name(&self, name: &str, index: Option<u8>) -> Translation {
        let (text, placeholders) = device_source(name, index);
        self.translation(Section::Devices, &text, placeholders)
    }

    /// The state keys of an option list, in its order. Texts the registry does not know get
    /// a key from the German text. A text that the list has more than once gets the value
    /// appended (`on_10`), never the key of another option of the list.
    pub fn states(&self, options: &[ListOption]) -> Vec<StateKey> {
        let bases: Vec<String> = options
            .iter()
            .map(|o| {
                self.key(Section::States, &o.text).map_or_else(
                    || {
                        Some(derive(&o.text))
                            .filter(|k| !k.is_empty())
                            .unwrap_or_else(|| FALLBACK.to_owned())
                    },
                    str::to_owned,
                )
            })
            .collect();
        let mut count: HashMap<&str, usize> = HashMap::new();
        for base in &bases {
            *count.entry(base).or_default() += 1;
        }
        // Keys of options whose text is not repeated are theirs; repeated ones avoid them.
        let mut used: HashSet<String> = bases
            .iter()
            .filter(|b| count[b.as_str()] == 1)
            .cloned()
            .collect();
        options
            .iter()
            .zip(&bases)
            .map(|(option, base)| {
                let repeated = count[base.as_str()] > 1;
                let mut key = base.clone();
                if repeated {
                    let suffix = value_suffix(option.value);
                    key = format!("{base}_{suffix}");
                    while used.contains(&key) {
                        key = format!("{key}_{suffix}");
                    }
                    used.insert(key.clone());
                }
                StateKey {
                    value: option.value,
                    key,
                    repeated,
                }
            })
            .collect()
    }

    fn translation(&self, section: Section, text: &str, placeholders: Placeholders) -> Translation {
        match self.key(section, text) {
            Some(key) => Translation {
                key: Some(key.to_owned()),
                placeholders,
            },
            None => Translation::default(),
        }
    }

    fn section(&self, section: Section) -> &BTreeMap<String, String> {
        match section {
            Section::Devices => &self.devices,
            Section::Names => &self.names,
            Section::States => &self.states,
        }
    }

    fn section_mut(&mut self, section: Section) -> &mut BTreeMap<String, String> {
        match section {
            Section::Devices => &mut self.devices,
            Section::Names => &mut self.names,
            Section::States => &mut self.states,
        }
    }
}

/// The name of an entity the planner served, and the state keys if it is an option list.
/// Installer parameters are the entities with a category.
pub fn entity(
    registry: &Registry,
    catalog: &Catalog,
    entity: &Entity,
) -> (Translation, Option<Vec<StateKey>>) {
    let Some(parameter) = entity
        .key
        .parse()
        .ok()
        .and_then(|ptid| catalog.parameter(ptid))
    else {
        return (Translation::default(), None);
    };
    let name = registry.entity_name(parameter, entity.category.is_some());
    let states = matches!(
        entity.kind,
        EntityKind::Enum { .. } | EntityKind::Select { .. }
    )
    .then(|| registry.states(&parameter.options));
    (name, states)
}

/// The text an entity name is registered and translated by: the parameter name, with
/// ` ({code})` for installer parameters that have a service code.
pub fn name_source(parameter: &ParameterDescriptor, expert: bool) -> (String, Placeholders) {
    match &parameter.service_code {
        Some(code) if expert => (
            format!("{} ({{{CODE}}})", parameter.name),
            vec![(CODE, code.clone())],
        ),
        _ => (parameter.name.clone(), vec![]),
    }
}

/// The text a device name is registered and translated by: the name, with ` {index}` when
/// several devices share it.
pub fn device_source(name: &str, index: Option<u8>) -> (String, Placeholders) {
    match index {
        Some(index) => (
            format!("{name} {{{INDEX}}}"),
            vec![(INDEX, index.to_string())],
        ),
        None => (name.to_owned(), vec![]),
    }
}

/// A key from a text: lowercase ASCII words joined by `_`. Umlauts are spelled out (`ä` →
/// `ae`), accents dropped, `+`, `%`, `<`, `>`, `≤` and `≥` become words (`plus`, `percent`,
/// `lt`, `gt`, `le`, `ge`), anything else separates words. Empty
/// for texts without letters or digits.
pub fn derive(text: &str) -> String {
    let mut key = String::new();
    let mut gap = false;
    let mut push = |word: &str, gap: &mut bool| {
        if *gap && !key.is_empty() {
            key.push('_');
        }
        *gap = false;
        key.push_str(word);
    };
    for c in text.chars() {
        match fold(c) {
            Fold::Letters(s) => push(s, &mut gap),
            Fold::Word(word) => {
                gap = true;
                push(word, &mut gap);
                gap = true;
            }
            Fold::Gap => gap = true,
        }
    }
    key
}

enum Fold {
    Letters(&'static str),
    Word(&'static str),
    Gap,
}

fn fold(c: char) -> Fold {
    const ASCII: [&str; 36] = [
        "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "a", "b", "c", "d", "e", "f", "g", "h",
        "i", "j", "k", "l", "m", "n", "o", "p", "q", "r", "s", "t", "u", "v", "w", "x", "y", "z",
    ];
    if let Some(digit) = c.to_digit(36).filter(|_| c.is_ascii()) {
        return Fold::Letters(ASCII[digit as usize]);
    }
    Fold::Letters(match c {
        'ä' | 'Ä' => "ae",
        'ö' | 'Ö' => "oe",
        'ü' | 'Ü' => "ue",
        'ß' => "ss",
        'à' | 'á' | 'â' | 'ã' | 'å' | 'ā' | 'ą' | 'ă' | 'À' | 'Á' | 'Â' | 'Ã' | 'Å' | 'Ā' | 'Ą'
        | 'Ă' => "a",
        'ç' | 'ć' | 'č' | 'Ç' | 'Ć' | 'Č' => "c",
        'ď' | 'đ' | 'Ď' | 'Đ' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ę' | 'ě' | 'È' | 'É' | 'Ê' | 'Ë' | 'Ē' | 'Ę' | 'Ě' => {
            "e"
        }
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'Ì' | 'Í' | 'Î' | 'Ï' | 'Ī' => "i",
        'ł' | 'ľ' | 'ĺ' | 'Ł' | 'Ľ' | 'Ĺ' => "l",
        'ñ' | 'ń' | 'ň' | 'Ñ' | 'Ń' | 'Ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ø' | 'ō' | 'ő' | 'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ø' | 'Ō' | 'Ő' => {
            "o"
        }
        'ř' | 'ŕ' | 'Ř' | 'Ŕ' => "r",
        'ś' | 'š' | 'ș' | 'ş' | 'Ś' | 'Š' | 'Ș' | 'Ş' => "s",
        'ť' | 'ț' | 'ţ' | 'Ť' | 'Ț' | 'Ţ' => "t",
        'ù' | 'ú' | 'û' | 'ů' | 'ū' | 'ű' | 'Ù' | 'Ú' | 'Û' | 'Ů' | 'Ū' | 'Ű' => "u",
        'ý' | 'ÿ' | 'Ý' => "y",
        'ź' | 'ż' | 'ž' | 'Ź' | 'Ż' | 'Ž' => "z",
        '²' => "2",
        '³' => "3",
        '+' => return Fold::Word("plus"),
        '%' => return Fold::Word("percent"),
        // `ZWE < 10 L` and `ZWE > 10 L` are different options.
        '<' => return Fold::Word("lt"),
        '>' => return Fold::Word("gt"),
        '≤' => return Fold::Word("le"),
        '≥' => return Fold::Word("ge"),
        _ => return Fold::Gap,
    })
}

/// `10` → `10`, `-1` → `minus_1`.
fn value_suffix(value: i64) -> String {
    if value < 0 {
        format!("minus_{}", value.unsigned_abs())
    } else {
        value.to_string()
    }
}

/// What Home Assistant (hassfest) accepts as a key, restricted to what [`derive()`] makes:
/// `[a-z0-9_]`, no `_` at either end or twice in a row.
fn is_valid(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && !key.starts_with('_')
        && !key.ends_with('_')
        && !key.contains("__")
}
