//! Home Assistant device-based MQTT discovery messages.

use serde_json::{Map, Value, json};
use wism_bridge::entities::{Category, Device, Entity, EntityKind, Options};

use crate::topics::Topics;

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
        set("value_template", json!(value_template("value")));
        let command = json!(self.command(device, &e.key));
        match &e.kind {
            EntityKind::Sensor {
                unit,
                device_class,
                state_class,
                decimals,
            } => {
                optional(&mut set, "unit_of_measurement", unit.as_deref());
                optional(&mut set, "device_class", device_class.as_deref());
                optional(&mut set, "state_class", state_class.as_deref());
                if let Some(d) = decimals {
                    set("suggested_display_precision", json!(d));
                }
            }
            // No device class: Home Assistant would convert values to the user's unit system
            // and write back values off the step, which wism refuses. MQTT numbers have no
            // display precision option; Home Assistant derives it from the step.
            EntityKind::Number {
                unit,
                device_class: _,
                min,
                max,
                step,
                decimals: _,
            } => {
                set("command_topic", command);
                optional(&mut set, "unit_of_measurement", unit.as_deref());
                set("min", json!(min));
                set("max", json!(max));
                set("step", json!(step));
                set("mode", json!("box"));
            }
            EntityKind::Enum { options } => {
                set("device_class", json!("enum"));
                set("options", json!(texts(options)));
                set(
                    "value_template",
                    json!(value_template(&key_to_text(options))),
                );
            }
            EntityKind::Select { options } => {
                set("command_topic", command);
                set("options", json!(texts(options)));
                set(
                    "value_template",
                    json!(value_template(&key_to_text(options))),
                );
                set("command_template", json!(text_to_key_template(options)));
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

fn optional(set: &mut impl FnMut(&str, Value), key: &str, value: Option<&str>) {
    if let Some(v) = value {
        set(key, json!(v));
    }
}

fn texts(options: &Options) -> Vec<&str> {
    options.0.iter().map(|(_, t)| t.as_str()).collect()
}

/// The state template: `expression` of the payload `value`. A cleared topic (no value known)
/// arrives as an empty payload, which Home Assistant ignores or shows as empty text; `None`
/// makes the state unknown on every platform.
fn value_template(expression: &str) -> String {
    format!("{{{{ 'None' if value == '' else {expression} }}}}")
}

/// Jinja expression mapping the option key in the payload to its text.
fn key_to_text(options: &Options) -> String {
    let pairs: Vec<String> = options
        .0
        .iter()
        .map(|(k, t)| format!("{}: {}", quote(&k.to_string()), quote(t)))
        .collect();
    format!("{{{}}}.get(value, value)", pairs.join(", "))
}

/// Jinja expression mapping the selected text to the option key to write.
fn text_to_key_template(options: &Options) -> String {
    let pairs: Vec<String> = options
        .0
        .iter()
        .map(|(k, t)| format!("{}: {}", quote(t), quote(&k.to_string())))
        .collect();
    format!("{{{{ {{{}}}.get(value, value) }}}}", pairs.join(", "))
}

/// A Jinja/JSON string literal.
fn quote(s: &str) -> String {
    Value::String(s.to_owned()).to_string()
}
