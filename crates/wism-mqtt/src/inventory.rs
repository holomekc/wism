//! What wism announced to Home Assistant, kept on the broker so that entities that are no
//! longer served can be removed safely.
//!
//! Home Assistant keeps a component that is left out of a device discovery message; only a
//! component with nothing but its `platform` removes it. The inventory remembers the platform
//! of every announced entity and counts the complete detections in a row that did not serve
//! it. Once the count reaches the threshold the entity is announced with its platform only
//! (a "tombstone") until the next complete detection, then forgotten.
//!
//! A device that is not served at all keeps its entities: a bus device that did not answer
//! at startup must not wipe the entities and their customisations in Home Assistant.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use wism_bridge::serve::ServedDevice;

/// Version of the stored format.
const FORMAT: u32 = 1;

/// The announced entities by device slug and entity key.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inventory {
    devices: BTreeMap<String, BTreeMap<String, Announced>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Announced {
    /// The Home Assistant platform it was announced on, needed to remove it.
    platform: String,
    /// Complete detections in a row that did not serve it.
    #[serde(default, skip_serializing_if = "is_zero")]
    misses: u32,
    /// Announced with its platform only until the next complete detection.
    #[serde(default, skip_serializing_if = "is_false")]
    removed: bool,
}

/// The stored form, with its format version.
#[derive(Serialize, Deserialize)]
struct Stored {
    format: u32,
    devices: BTreeMap<String, BTreeMap<String, Announced>>,
}

/// The inventory after a detection, and what to do about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reconciled {
    pub inventory: Inventory,
    /// `(device, key)` of the entities removed by this detection; their state topics are
    /// cleared.
    pub removed: Vec<(String, String)>,
    /// Devices of the inventory that this detection did not serve; they are kept as they are.
    pub missing_devices: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum InventoryError {
    #[error("not an inventory: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unknown inventory format {0}")]
    Format(u32),
}

impl Inventory {
    pub fn parse(payload: &str) -> Result<Self, InventoryError> {
        let stored: Stored = serde_json::from_str(payload)?;
        if stored.format != FORMAT {
            return Err(InventoryError::Format(stored.format));
        }
        Ok(Self {
            devices: stored.devices,
        })
    }

    pub fn to_json(&self) -> String {
        let stored = Stored {
            format: FORMAT,
            devices: self.devices.clone(),
        };
        // A map of strings and numbers always serialises.
        serde_json::to_string(&stored).unwrap_or_default()
    }

    /// Records a detection. Only a `complete` one counts misses; entities missing from an
    /// incomplete one keep their count. An entity is removed once it was missed `misses`
    /// times in a row.
    pub fn reconcile(&self, served: &[ServedDevice], complete: bool, misses: u32) -> Reconciled {
        let mut devices = BTreeMap::new();
        let mut removed = Vec::new();
        for d in served {
            let slug = &d.device.slug;
            let mut entities: BTreeMap<String, Announced> = d
                .entities
                .iter()
                .map(|e| {
                    let announced = Announced {
                        platform: e.kind.platform().to_owned(),
                        misses: 0,
                        removed: false,
                    };
                    (e.key.clone(), announced)
                })
                .collect();
            for (key, before) in self.devices.get(slug).into_iter().flatten() {
                if entities.contains_key(key) {
                    continue;
                }
                let mut after = before.clone();
                if complete {
                    if before.removed {
                        // Removed at the previous complete detection: done.
                        continue;
                    }
                    after.misses = before.misses.saturating_add(1);
                    if after.misses >= misses {
                        after.removed = true;
                        removed.push((slug.clone(), key.clone()));
                    }
                }
                entities.insert(key.clone(), after);
            }
            devices.insert(slug.clone(), entities);
        }
        let mut missing_devices = Vec::new();
        for (slug, entities) in &self.devices {
            if !devices.contains_key(slug) {
                missing_devices.push(slug.clone());
                devices.insert(slug.clone(), entities.clone());
            }
        }
        Reconciled {
            inventory: Self { devices },
            removed,
            missing_devices,
        }
    }

    /// `(key, platform)` of the removed entities of a device, to be announced with their
    /// platform only.
    pub fn tombstones(&self, device: &str) -> Vec<(String, &str)> {
        self.devices
            .get(device)
            .into_iter()
            .flatten()
            .filter(|(_, a)| a.removed)
            .map(|(key, a)| (key.clone(), a.platform.as_str()))
            .collect()
    }

    /// The platform an entity was announced on.
    pub fn platform(&self, device: &str, key: &str) -> Option<&str> {
        Some(self.devices.get(device)?.get(key)?.platform.as_str())
    }

    /// Complete detections in a row that did not serve an entity.
    pub fn misses(&self, device: &str, key: &str) -> Option<u32> {
        Some(self.devices.get(device)?.get(key)?.misses)
    }
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn is_false(b: &bool) -> bool {
    !*b
}
