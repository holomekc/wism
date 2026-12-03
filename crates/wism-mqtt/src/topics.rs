//! Topic schema.
//!
//! - `<prefix>/bridge/state`: `online` while connected to the gateway, else `offline` (also
//!   the last will).
//! - `<prefix>/bridge/<bridge>/inventory`: what was announced to Home Assistant (retained).
//! - `<prefix>/<device>/<key>`: current value, retained, language neutral.
//! - `<prefix>/<device>/<key>/set`: write a value.
//! - `<discovery prefix>/device/wism_<bridge>_<device>/config`: Home Assistant discovery.

#[derive(Debug, Clone)]
pub struct Topics {
    prefix: String,
    discovery_prefix: String,
    bridge_id: String,
}

impl Topics {
    /// `bridge_id` distinguishes several wism instances (one per gateway) in Home Assistant.
    pub fn new(prefix: &str, discovery_prefix: &str, bridge_id: &str) -> Self {
        Self {
            prefix: prefix.trim_end_matches('/').to_owned(),
            discovery_prefix: discovery_prefix.trim_end_matches('/').to_owned(),
            bridge_id: bridge_id.to_owned(),
        }
    }

    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    pub fn bridge_id(&self) -> &str {
        &self.bridge_id
    }

    pub fn bridge_state(&self) -> String {
        format!("{}/bridge/state", self.prefix)
    }

    pub fn bridge_info(&self) -> String {
        format!("{}/bridge/info", self.prefix)
    }

    /// What this bridge announced to Home Assistant (retained JSON), see
    /// [`crate::inventory`]. Per bridge, so bridges sharing a prefix do not count each
    /// other's entities.
    pub fn bridge_inventory(&self) -> String {
        format!("{}/bridge/{}/inventory", self.prefix, self.bridge_id)
    }

    /// Writes that were refused or failed (not retained).
    pub fn bridge_error(&self) -> String {
        format!("{}/bridge/error", self.prefix)
    }

    pub fn state(&self, device: &str, key: &str) -> String {
        format!("{}/{device}/{key}", self.prefix)
    }

    pub fn command(&self, device: &str, key: &str) -> String {
        format!("{}/{device}/{key}/set", self.prefix)
    }

    pub fn command_subscription(&self) -> String {
        format!("{}/+/+/set", self.prefix)
    }

    /// `(device, key)` of a command topic.
    pub fn parse_command<'a>(&self, topic: &'a str) -> Option<(&'a str, &'a str)> {
        let rest = topic.strip_prefix(&self.prefix)?.strip_prefix('/')?;
        let rest = rest.strip_suffix("/set")?;
        let (device, key) = rest.split_once('/')?;
        (!device.is_empty() && !key.is_empty() && !key.contains('/')).then_some((device, key))
    }

    /// Home Assistant identifier of a device of this bridge (or of the bridge itself).
    pub fn device_id(&self, device: Option<&str>) -> String {
        match device {
            Some(d) => format!("wism_{}_{d}", self.bridge_id),
            None => format!("wism_{}", self.bridge_id),
        }
    }

    pub fn discovery(&self, device: &str) -> String {
        format!(
            "{}/device/{}/config",
            self.discovery_prefix,
            self.device_id(Some(device))
        )
    }
}
