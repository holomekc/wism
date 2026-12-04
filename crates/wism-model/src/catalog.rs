//! The WOLF data set in compact form.
//!
//! `wism-datagen` produces it from the data files of the official client. Everything wism knows
//! about devices, parameters, value conversion, visibility and texts comes from here, so
//! supporting a new WOLF release means regenerating the catalog, not changing code.

use std::collections::{BTreeMap, HashMap};

use rust_decimal::Decimal;
use serde::de::DeserializeSeed;
use serde::{Deserialize, Serialize};

use crate::condition::{Condition, ConditionError};
use crate::convert::{BinaryWidth, Converter, DateTimeKind, Numeric16Kind};

/// Version of the serialized form; bumped on incompatible changes.
pub const FORMAT: u32 = 1;

/// Serialized form of the catalog.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CatalogData {
    pub format: u32,
    /// Where the data comes from, e.g. `WOLF Smartset 4.0.7`.
    pub source: String,
    pub devices: Vec<DeviceTemplate>,
    pub parameters: Vec<ParameterDescriptor>,
    pub converters: Vec<ConverterTemplate>,
    pub views: Vec<ViewTemplate>,
    /// Condition id → C# expression.
    pub conditions: BTreeMap<String, String>,
    #[serde(default)]
    pub faults: Vec<FaultMessage>,
    /// German text → language (ISO 639-1) → translation.
    #[serde(default)]
    pub texts: BTreeMap<String, BTreeMap<String, String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceTemplate {
    pub dtid: u32,
    pub name: String,
    /// Device accepts read/write bundles of five info numbers per telegram.
    #[serde(default, skip_serializing_if = "is_false")]
    pub five_infonumbers: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub own_fault_history: bool,
    pub parameters: Vec<ParameterRef>,
}

impl DeviceTemplate {
    /// Whether a parameter is for installers only (`ExpertOnly`); true for parameters the
    /// template does not list, as in the official client.
    pub fn expert_only(&self, ptid: u32) -> bool {
        self.parameters
            .iter()
            .find(|p| p.ptid == ptid)
            .is_none_or(|p| p.expert_only)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent flags of the WOLF data"
)]
pub struct ParameterRef {
    pub ptid: u32,
    /// Only for experts; expert parameters are polled instead of pushed.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub expert_only: bool,
    /// Read during device detection, before parameters are selected.
    #[serde(default, skip_serializing_if = "is_false")]
    pub preload: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub dependent: bool,
    /// Shown in the plant schematic of the official client (a sensor or an actuator of the
    /// device, in any of its configurations).
    #[serde(default, skip_serializing_if = "is_false")]
    pub schematic: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DescriptorKind {
    Numeric,
    List,
    Text,
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParameterDescriptor {
    pub ptid: u32,
    pub kind: DescriptorKind,
    /// German name; also the key into [`CatalogData::texts`].
    pub name: String,
    /// Service code shown on the device, e.g. `HG01` or `MI03`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// Unit steps for automatic scaling, e.g. `Wh;kWh;MWh`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub internal_unit: Option<String>,
    /// UI control of the official client (`NumericInput`, `ComboBoxText`, `NO_DISPLAY`, ...).
    pub control: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub app: bool,
    pub remove_condition: String,
    pub read_only_condition: String,
    pub inactive_condition: String,
    /// Client-side availability rule on live values (JavaScript-like, not evaluated yet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_choose_condition: Option<String>,
    /// A number, or a reference to another parameter such as `PTID[660538]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<String>,
    #[serde(
        default,
        with = "rust_decimal::serde::str_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub step: Option<Decimal>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<ListOption>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub no_data_point: bool,
    /// Shown in the protocol (history) of the official client.
    #[serde(default, skip_serializing_if = "is_false")]
    pub protocol: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub depends_on: Vec<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dependent_definition: Option<String>,
    /// Display order of the official client.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListOption {
    pub value: i64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConverterTemplate {
    pub ctid: u32,
    #[serde(flatten)]
    pub spec: ConverterSpec,
    /// Feeds detection (`Firmware`, `Serial`, `ProductionYear`, `ProductionWeek`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub processing: Option<String>,
    /// Service number sent as `snr` on reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_read: Option<u16>,
    /// Service number sent as `snr` on writes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_write: Option<u16>,
}

/// How a value is laid out in telegrams.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConverterSpec {
    Numeric16 {
        telegram: u16,
        format: String,
    },
    Numeric32 {
        low: u16,
        high: u16,
    },
    /// A bit (or, without `bit`, the whole value) compared with `on_value`.
    Bit {
        telegram: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bit: Option<u8>,
        on_value: u16,
        /// `UC` for a single byte, otherwise a word.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        format: String,
    },
    Mixer {
        open: u16,
        close: u16,
    },
    Date {
        telegrams: Vec<u16>,
    },
    Time {
        telegrams: Vec<u16>,
    },
    Bm2Date {
        telegram: u16,
    },
    Bm2Time {
        telegram: u16,
    },
    SolarStatistic {
        telegrams: Vec<u16>,
    },
    Timespan {
        telegrams: Vec<u16>,
    },
    Timeprog {
        telegrams: Vec<u16>,
    },
    UnicodeText {
        telegrams: Vec<u16>,
    },
    /// Value of the gateway itself (from its configuration, not the bus).
    Gateway {
        field: String,
        format: String,
    },
    /// A converter wism cannot handle yet (Modbus, 03F1 time programs, ...).
    Unsupported {
        template: String,
    },
}

impl ConverterSpec {
    /// Info numbers to read, in the order the converter expects the bytes.
    pub fn telegrams(&self) -> Vec<u16> {
        match self {
            Self::Numeric16 { telegram, .. }
            | Self::Bit { telegram, .. }
            | Self::Bm2Date { telegram }
            | Self::Bm2Time { telegram } => vec![*telegram],
            Self::Numeric32 { low, high } => vec![*high, *low],
            Self::Mixer { open, close } => vec![*open, *close],
            Self::Date { telegrams }
            | Self::Time { telegrams }
            | Self::SolarStatistic { telegrams }
            | Self::Timespan { telegrams }
            | Self::Timeprog { telegrams }
            | Self::UnicodeText { telegrams } => telegrams.clone(),
            Self::Gateway { .. } | Self::Unsupported { .. } => Vec::new(),
        }
    }

    /// The converter for bus values; `None` for values that do not come from the bus or are not
    /// supported.
    pub fn converter(&self) -> Option<Converter> {
        Some(match self {
            Self::Numeric16 { format, .. } => match format.as_str() {
                "READONLY_Bit0to3" => Converter::LowNibble,
                "READONLY_Bit4to7" => Converter::HighNibble,
                other => Converter::Numeric16(Numeric16Kind::from_type(other)?),
            },
            Self::Numeric32 { .. } => Converter::Numeric32,
            Self::Bit {
                bit,
                on_value,
                format,
                ..
            } => Converter::BinaryReadOnly {
                width: if format == "UC" {
                    BinaryWidth::Byte
                } else {
                    BinaryWidth::Word
                },
                bit: *bit,
                on_value: *on_value,
            },
            Self::Mixer { .. } => Converter::MixerState,
            Self::Date { .. } => Converter::DateTime(DateTimeKind::Date),
            Self::Time { .. } => Converter::DateTime(DateTimeKind::Time),
            Self::Bm2Date { .. } => Converter::Bm2Date,
            Self::Bm2Time { .. } => Converter::Bm2Time,
            Self::SolarStatistic { telegrams } => Converter::SolarStatistic {
                with_megawatt: telegrams.len() == 3,
            },
            Self::Timespan { .. } => Converter::Timespan,
            Self::Timeprog { .. } => Converter::Timeprog,
            Self::UnicodeText { telegrams } => Converter::UnicodeText {
                telegrams: telegrams.len(),
            },
            Self::Gateway { .. } | Self::Unsupported { .. } => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewTemplate {
    pub id: String,
    /// Tab name; `#…X…#` stands for the device index.
    pub tab: String,
    pub group: String,
    /// `Benutzer` (user) or `Fachmann` (installer).
    pub menu: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_menu: Option<String>,
    pub sort: i32,
    #[serde(default, skip_serializing_if = "is_false")]
    pub expert: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_editable: Option<String>,
    pub refs: Vec<ViewRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewRef {
    pub ptid: u32,
    pub dtid: u32,
    pub choose: String,
    pub read_only: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaultMessage {
    pub id: u32,
    pub code: u32,
    pub dtids: Vec<u32>,
    /// German text; also the key into [`CatalogData::texts`].
    pub text: String,
}

#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    #[error("invalid catalog: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported catalog format {0} (expected {FORMAT})")]
    Format(u32),
    #[error("condition {id}: {source}")]
    Condition {
        id: String,
        #[source]
        source: ConditionError,
    },
    #[error("{owner} refers to unknown condition {id}")]
    UnknownCondition { owner: String, id: String },
    #[error("duplicate {kind} id {id}")]
    Duplicate { kind: &'static str, id: u32 },
}

/// Which translations a catalog keeps. All of them take about 10 MB; one language less
/// than half a megabyte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Languages<'a> {
    /// Every language (tools, tests).
    All,
    /// The first of these languages (ISO 639-1) that the catalog has; German, the language of
    /// the data itself, if it has none of them.
    Preferred(&'a [&'a str]),
}

impl Languages<'_> {
    fn wants(self, language: &str) -> bool {
        match self {
            Self::All => true,
            Self::Preferred(preferred) => preferred.contains(&language),
        }
    }
}

/// The catalog, indexed for lookups, with compiled conditions.
#[derive(Debug)]
pub struct Catalog {
    /// Without [`CatalogData::texts`], see `texts`.
    data: CatalogData,
    texts: Texts,
    devices: HashMap<u32, usize>,
    parameters: HashMap<u32, usize>,
    converters: HashMap<u32, usize>,
    views_by_device: HashMap<u32, Vec<usize>>,
    conditions: HashMap<String, Condition>,
}

impl Catalog {
    /// Loads a catalog with every language.
    pub fn from_json(json: &str) -> Result<Self, CatalogError> {
        Self::from_json_with(json, Languages::All)
    }

    /// Loads a catalog with the given translations.
    pub fn from_json_with(json: &str, languages: Languages<'_>) -> Result<Self, CatalogError> {
        Self::load(&mut serde_json::Deserializer::from_str(json), languages)
    }

    /// Loads a catalog while reading it, without holding the whole JSON in memory, and keeps
    /// only the given translations. Pass a buffered reader.
    pub fn from_reader(
        reader: impl std::io::Read,
        languages: Languages<'_>,
    ) -> Result<Self, CatalogError> {
        Self::load(
            &mut serde_json::Deserializer::from_reader(reader),
            languages,
        )
    }

    fn load<'de, R: serde_json::de::Read<'de>>(
        de: &mut serde_json::Deserializer<R>,
        languages: Languages<'_>,
    ) -> Result<Self, CatalogError> {
        let (data, texts) = load::DataSeed(languages).deserialize(&mut *de)?;
        de.end()?;
        Self::build(data, texts)
    }

    /// A catalog with every language.
    pub fn new(mut data: CatalogData) -> Result<Self, CatalogError> {
        let mut texts = Texts::default();
        for (german, translations) in std::mem::take(&mut data.texts) {
            for (language, text) in translations {
                texts.insert(language, german.clone(), text);
            }
        }
        Self::build(data, texts.select(Languages::All))
    }

    fn build(data: CatalogData, texts: Texts) -> Result<Self, CatalogError> {
        if data.format != FORMAT {
            return Err(CatalogError::Format(data.format));
        }
        let mut conditions = HashMap::from([
            ("True".to_owned(), parse_condition("True", "True")?),
            ("False".to_owned(), parse_condition("False", "False")?),
        ]);
        for (id, src) in &data.conditions {
            conditions.insert(id.clone(), parse_condition(id, src)?);
        }
        let known = |owner: String, id: &str| {
            if conditions.contains_key(id) {
                Ok(())
            } else {
                Err(CatalogError::UnknownCondition {
                    owner,
                    id: id.to_owned(),
                })
            }
        };
        for p in &data.parameters {
            for id in [
                &p.remove_condition,
                &p.read_only_condition,
                &p.inactive_condition,
            ] {
                known(format!("parameter {}", p.ptid), id)?;
            }
        }
        for v in &data.views {
            for r in &v.refs {
                known(format!("view {}", v.id), &r.choose)?;
                known(format!("view {}", v.id), &r.read_only)?;
            }
        }

        let devices = unique_index("device", data.devices.iter().map(|d| d.dtid))?;
        let parameters = unique_index("parameter", data.parameters.iter().map(|p| p.ptid))?;
        let converters = unique_index("converter", data.converters.iter().map(|c| c.ctid))?;
        let mut views_by_device: HashMap<u32, Vec<usize>> = HashMap::new();
        for (i, v) in data.views.iter().enumerate() {
            let mut dtids: Vec<u32> = v.refs.iter().map(|r| r.dtid).collect();
            dtids.sort_unstable();
            dtids.dedup();
            for dtid in dtids {
                views_by_device.entry(dtid).or_default().push(i);
            }
        }
        Ok(Self {
            data,
            texts,
            devices,
            parameters,
            converters,
            views_by_device,
            conditions,
        })
    }

    pub fn source(&self) -> &str {
        &self.data.source
    }

    pub fn devices(&self) -> &[DeviceTemplate] {
        &self.data.devices
    }

    pub fn device(&self, dtid: u32) -> Option<&DeviceTemplate> {
        self.devices.get(&dtid).map(|&i| &self.data.devices[i])
    }

    pub fn device_by_name(&self, name: &str) -> Option<&DeviceTemplate> {
        self.data.devices.iter().find(|d| d.name == name)
    }

    pub fn parameter(&self, ptid: u32) -> Option<&ParameterDescriptor> {
        self.parameters
            .get(&ptid)
            .map(|&i| &self.data.parameters[i])
    }

    /// All converters, in data order.
    pub fn converters(&self) -> &[ConverterTemplate] {
        &self.data.converters
    }

    /// Converter of a parameter (converter ids equal parameter ids).
    pub fn converter(&self, ctid: u32) -> Option<&ConverterTemplate> {
        self.converters
            .get(&ctid)
            .map(|&i| &self.data.converters[i])
    }

    /// View templates that reference the device template, in data order.
    pub fn views_for(&self, dtid: u32) -> impl Iterator<Item = &ViewTemplate> {
        self.views_by_device
            .get(&dtid)
            .into_iter()
            .flatten()
            .map(|&i| &self.data.views[i])
    }

    pub fn condition(&self, id: &str) -> Option<&Condition> {
        self.conditions.get(id)
    }

    pub fn faults_for(&self, dtid: u32, code: u32) -> Option<&FaultMessage> {
        self.data
            .faults
            .iter()
            .find(|f| f.code == code && f.dtids.contains(&dtid))
    }

    /// Translation of a German text; falls back to German, also for languages that are not
    /// loaded (see [`Catalog::loaded`]).
    pub fn translate<'a>(&'a self, german: &'a str, language: &str) -> &'a str {
        self.texts
            .by_language
            .get(language)
            .and_then(|t| t.get(german))
            .map_or(german, String::as_str)
    }

    /// Languages with at least one translation, plus German; also those that are not loaded.
    pub fn languages(&self) -> Vec<&str> {
        self.texts.languages.iter().map(String::as_str).collect()
    }

    /// The language kept by [`Languages::Preferred`]; `None` if all are loaded.
    pub fn language(&self) -> Option<&str> {
        self.texts.language.as_deref()
    }

    /// Whether the translations of `language` are loaded; always true for German.
    pub fn loaded(&self, language: &str) -> bool {
        language == "de" || self.texts.by_language.contains_key(language)
    }
}

/// The translations of the catalog.
#[derive(Debug, Default)]
struct Texts {
    /// Language → German text → translation.
    by_language: HashMap<String, HashMap<String, String>>,
    /// Every language of the data, plus German; sorted.
    languages: Vec<String>,
    /// The language kept by [`Languages::Preferred`].
    language: Option<String>,
}

impl Texts {
    /// Notes a language of the data.
    fn saw(&mut self, language: &str) {
        if !self.languages.iter().any(|l| l == language) {
            self.languages.push(language.to_owned());
        }
    }

    fn insert(&mut self, language: String, german: String, text: String) {
        self.saw(&language);
        if let Some(texts) = self.by_language.get_mut(&language) {
            texts.insert(german, text);
        } else {
            self.by_language
                .insert(language, HashMap::from([(german, text)]));
        }
    }

    /// Keeps the selected language once every text is read.
    fn select(mut self, languages: Languages<'_>) -> Self {
        self.saw("de");
        self.languages.sort_unstable();
        if let Languages::Preferred(preferred) = languages {
            let kept = preferred
                .iter()
                .find(|l| self.languages.iter().any(|known| known == *l))
                .map_or("de", |l| *l);
            self.by_language.retain(|language, _| language == kept);
            self.language = Some(kept.to_owned());
        }
        for texts in self.by_language.values_mut() {
            texts.shrink_to_fit();
        }
        self
    }
}

/// Deserialization that keeps only the selected translations, so the others are never
/// allocated.
mod load {
    use std::fmt;

    use serde::de::{self, DeserializeSeed, IgnoredAny, MapAccess, Visitor};
    use serde::{Deserialize, Deserializer};

    use super::{CatalogData, Languages, Texts};

    pub(super) struct DataSeed<'a>(pub(super) Languages<'a>);

    impl<'de> DeserializeSeed<'de> for DataSeed<'_> {
        type Value = (CatalogData, Texts);

        fn deserialize<D: Deserializer<'de>>(self, de: D) -> Result<Self::Value, D::Error> {
            de.deserialize_map(self)
        }
    }

    #[derive(Deserialize)]
    #[serde(field_identifier, rename_all = "snake_case")]
    enum Field {
        Format,
        Source,
        Devices,
        Parameters,
        Converters,
        Views,
        Conditions,
        Faults,
        Texts,
        #[serde(other)]
        Other,
    }

    impl<'de> Visitor<'de> for DataSeed<'_> {
        type Value = (CatalogData, Texts);

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a catalog")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut format = None;
            let mut source = None;
            let mut devices = None;
            let mut parameters = None;
            let mut converters = None;
            let mut views = None;
            let mut conditions = None;
            let mut faults = Vec::new();
            let mut texts = Texts::default();
            while let Some(field) = map.next_key()? {
                match field {
                    Field::Format => format = Some(map.next_value()?),
                    Field::Source => source = Some(map.next_value()?),
                    Field::Devices => devices = Some(map.next_value()?),
                    Field::Parameters => parameters = Some(map.next_value()?),
                    Field::Converters => converters = Some(map.next_value()?),
                    Field::Views => views = Some(map.next_value()?),
                    Field::Conditions => conditions = Some(map.next_value()?),
                    Field::Faults => faults = map.next_value()?,
                    Field::Texts => map.next_value_seed(TextsSeed {
                        languages: self.0,
                        texts: &mut texts,
                    })?,
                    Field::Other => {
                        map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            let data = CatalogData {
                format: format.ok_or_else(|| de::Error::missing_field("format"))?,
                source: source.ok_or_else(|| de::Error::missing_field("source"))?,
                devices: devices.ok_or_else(|| de::Error::missing_field("devices"))?,
                parameters: parameters.ok_or_else(|| de::Error::missing_field("parameters"))?,
                converters: converters.ok_or_else(|| de::Error::missing_field("converters"))?,
                views: views.ok_or_else(|| de::Error::missing_field("views"))?,
                conditions: conditions.ok_or_else(|| de::Error::missing_field("conditions"))?,
                faults,
                texts: std::collections::BTreeMap::new(),
            };
            Ok((data, texts.select(self.0)))
        }
    }

    /// `texts`: German text → language → translation.
    struct TextsSeed<'a, 'b> {
        languages: Languages<'a>,
        texts: &'b mut Texts,
    }

    impl<'de> DeserializeSeed<'de> for TextsSeed<'_, '_> {
        type Value = ();

        fn deserialize<D: Deserializer<'de>>(self, de: D) -> Result<(), D::Error> {
            de.deserialize_map(self)
        }
    }

    impl<'de> Visitor<'de> for TextsSeed<'_, '_> {
        type Value = ();

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("texts by German text")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
            while let Some(german) = map.next_key::<String>()? {
                let mut kept = map.next_value_seed(TranslationsSeed {
                    languages: self.languages,
                    texts: &mut *self.texts,
                })?;
                if let Some((language, text)) = kept.pop() {
                    for (language, text) in kept {
                        self.texts.insert(language, german.clone(), text);
                    }
                    self.texts.insert(language, german, text);
                }
            }
            Ok(())
        }
    }

    /// The translations of one text: language → translation. Yields the selected ones and
    /// notes every language.
    struct TranslationsSeed<'a, 'b> {
        languages: Languages<'a>,
        texts: &'b mut Texts,
    }

    impl<'de> DeserializeSeed<'de> for TranslationsSeed<'_, '_> {
        type Value = Vec<(String, String)>;

        fn deserialize<D: Deserializer<'de>>(self, de: D) -> Result<Self::Value, D::Error> {
            de.deserialize_map(self)
        }
    }

    impl<'de> Visitor<'de> for TranslationsSeed<'_, '_> {
        type Value = Vec<(String, String)>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("translations by language")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut kept = Vec::new();
            while let Some(language) = map.next_key_seed(LanguageSeed {
                languages: self.languages,
                texts: &mut *self.texts,
            })? {
                match language {
                    Some(language) => kept.push((language, map.next_value()?)),
                    None => {
                        map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            Ok(kept)
        }
    }

    /// A language code: notes it and yields it if it is selected.
    struct LanguageSeed<'a, 'b> {
        languages: Languages<'a>,
        texts: &'b mut Texts,
    }

    impl<'de> DeserializeSeed<'de> for LanguageSeed<'_, '_> {
        type Value = Option<String>;

        fn deserialize<D: Deserializer<'de>>(self, de: D) -> Result<Self::Value, D::Error> {
            de.deserialize_str(self)
        }
    }

    impl Visitor<'_> for LanguageSeed<'_, '_> {
        type Value = Option<String>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a language code")
        }

        fn visit_str<E: de::Error>(self, language: &str) -> Result<Self::Value, E> {
            self.texts.saw(language);
            Ok(self.languages.wants(language).then(|| language.to_owned()))
        }
    }
}

/// Maps ids to their position, rejecting duplicates.
fn unique_index(
    kind: &'static str,
    ids: impl Iterator<Item = u32>,
) -> Result<HashMap<u32, usize>, CatalogError> {
    let mut out = HashMap::new();
    for (i, id) in ids.enumerate() {
        if out.insert(id, i).is_some() {
            return Err(CatalogError::Duplicate { kind, id });
        }
    }
    Ok(out)
}

fn parse_condition(id: &str, src: &str) -> Result<Condition, CatalogError> {
    Condition::parse(src).map_err(|source| CatalogError::Condition {
        id: id.to_owned(),
        source,
    })
}

fn yes() -> bool {
    true
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde `skip_serializing_if`"
)]
fn is_true(b: &bool) -> bool {
    *b
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde `skip_serializing_if`"
)]
fn is_false(b: &bool) -> bool {
    !*b
}
