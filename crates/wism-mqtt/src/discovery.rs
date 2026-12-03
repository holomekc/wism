//! Home Assistant device-based MQTT discovery messages.

use serde_json::{Map, Value, json};

use crate::topics::Topics;

/// A WOLF device as shown in Home Assistant.
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    /// Stable topic segment, e.g. `cgb_2_1`.
    pub slug: String,
    /// Translated name, e.g. "Heat generator 1".
    pub name: String,
    /// Device template, e.g. `CGB-2`.
    pub model: String,
    pub sw_version: Option<String>,
    /// Slug of the device this one is hosted by; `None`: the bridge.
    pub via: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entity {
    /// Topic segment below the device, e.g. the parameter id.
    pub key: String,
    pub unique_id: String,
    /// Translated name.
    pub name: String,
    pub kind: EntityKind,
    pub category: Option<Category>,
    pub enabled_by_default: bool,
}

/// Option key → translated text.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Options(pub Vec<(i64, String)>);

#[derive(Debug, Clone, PartialEq)]
pub enum EntityKind {
    Sensor {
        unit: Option<String>,
        device_class: Option<String>,
        state_class: Option<String>,
    },
    Number {
        unit: Option<String>,
        min: f64,
        max: f64,
        step: f64,
    },
    /// Read-only option list.
    Enum { options: Options },
    /// Writable option list.
    Select { options: Options },
    /// `1` / `0`.
    BinarySensor,
    /// Writable `1` / `0`.
    Switch,
}

impl EntityKind {
    pub fn platform(&self) -> &'static str {
        match self {
            Self::Sensor { .. } | Self::Enum { .. } => "sensor",
            Self::Number { .. } => "number",
            Self::Select { .. } => "select",
            Self::BinarySensor => "binary_sensor",
            Self::Switch => "switch",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Config,
    Diagnostic,
}

impl Topics {
    /// Discovery message for one device with all its entities.
    pub fn device_discovery(&self, device: &Device, entities: &[Entity], version: &str) -> Value {
        let mut dev = Map::new();
        dev.insert(
            "identifiers".into(),
            json!([self.device_id(Some(&device.slug))]),
        );
        dev.insert("name".into(), json!(device.name));
        dev.insert("manufacturer".into(), json!("WOLF"));
        dev.insert("model".into(), json!(device.model));
        if let Some(sw) = &device.sw_version {
            dev.insert("sw_version".into(), json!(sw));
        }
        dev.insert(
            "via_device".into(),
            json!(self.device_id(device.via.as_deref())),
        );

        let components: Map<String, Value> = entities
            .iter()
            .map(|e| (e.key.clone(), self.component(&device.slug, e)))
            .collect();
        json!({
            "device": dev,
            "origin": {
                "name": "wism",
                "sw_version": version,
                "support_url": "https://github.com/holomekc/wism"
            },
            "availability_topic": self.bridge_state(),
            "components": components,
        })
    }

    fn component(&self, device: &str, e: &Entity) -> Value {
        let mut c = Map::new();
        let mut set = |k: &str, v: Value| {
            c.insert(k.to_owned(), v);
        };
        set("platform", json!(e.kind.platform()));
        set("unique_id", json!(e.unique_id));
        set("name", json!(e.name));
        set("state_topic", json!(self.state(device, &e.key)));
        let command = json!(self.command(device, &e.key));
        match &e.kind {
            EntityKind::Sensor {
                unit,
                device_class,
                state_class,
            } => {
                optional(&mut set, "unit_of_measurement", unit);
                optional(&mut set, "device_class", device_class);
                optional(&mut set, "state_class", state_class);
            }
            EntityKind::Number {
                unit,
                min,
                max,
                step,
            } => {
                set("command_topic", command);
                optional(&mut set, "unit_of_measurement", unit);
                set("min", json!(min));
                set("max", json!(max));
                set("step", json!(step));
                set("mode", json!("box"));
            }
            EntityKind::Enum { options } => {
                set("device_class", json!("enum"));
                set("options", json!(options.texts()));
                set("value_template", json!(options.key_to_text_template()));
            }
            EntityKind::Select { options } => {
                set("command_topic", command);
                set("options", json!(options.texts()));
                set("value_template", json!(options.key_to_text_template()));
                set("command_template", json!(options.text_to_key_template()));
            }
            EntityKind::BinarySensor => {
                set("payload_on", json!("1"));
                set("payload_off", json!("0"));
            }
            EntityKind::Switch => {
                set("command_topic", command);
                set("payload_on", json!("1"));
                set("payload_off", json!("0"));
                set("state_on", json!("1"));
                set("state_off", json!("0"));
            }
        }
        match e.category {
            Some(Category::Config) => set("entity_category", json!("config")),
            Some(Category::Diagnostic) => set("entity_category", json!("diagnostic")),
            None => {}
        }
        if !e.enabled_by_default {
            set("enabled_by_default", json!(false));
        }
        Value::Object(c)
    }
}

/// Replaces the given components by their platform only, which makes Home Assistant remove
/// the entities.
pub fn mark_removed(message: &mut Value, removed: &[(String, &str)]) {
    if let Some(components) = message.get_mut("components").and_then(Value::as_object_mut) {
        for (key, platform) in removed {
            components.insert(key.clone(), json!({ "platform": platform }));
        }
    }
}

fn optional(set: &mut impl FnMut(&str, Value), key: &str, value: &Option<String>) {
    if let Some(v) = value {
        set(key, json!(v));
    }
}

impl Options {
    fn texts(&self) -> Vec<&str> {
        self.0.iter().map(|(_, t)| t.as_str()).collect()
    }

    /// Jinja expression mapping the option key in the payload to its text.
    fn key_to_text_template(&self) -> String {
        let pairs: Vec<String> = self
            .0
            .iter()
            .map(|(k, t)| format!("{}: {}", quote(&k.to_string()), quote(t)))
            .collect();
        format!("{{{{ {{{}}}.get(value, value) }}}}", pairs.join(", "))
    }

    /// Jinja expression mapping the selected text to the option key to write.
    fn text_to_key_template(&self) -> String {
        let pairs: Vec<String> = self
            .0
            .iter()
            .map(|(k, t)| format!("{}: {}", quote(t), quote(&k.to_string())))
            .collect();
        format!("{{{{ {{{}}}.get(value, value) }}}}", pairs.join(", "))
    }
}

/// A Jinja/JSON string literal.
fn quote(s: &str) -> String {
    Value::String(s.to_owned()).to_string()
}
