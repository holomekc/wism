//! What wism announced to Home Assistant, kept on the broker so that entities that are no
//! longer served can be removed safely.
//!
//! Home Assistant keeps a component that is left out of a device discovery message; only a
//! component with nothing but its `platform` removes it. The inventory remembers the platform
//! of every announced entity and counts the detections that did not serve it. Once it was
//! missed often enough and long enough, the entity is announced with its platform only (a
//! "tombstone") until the next counted detection, then forgotten.
//!
//! A detection counts only when it is complete and the gateway refused the same reads as at
//! the detection before: a refusal that comes and goes changes what is selected. The first
//! detection of a new inventory counts: it has nothing to compare with, and nothing that could
//! count as gone. A device
//! that is not served at all keeps its entities: a bus device that did not answer at startup
//! must not wipe the entities and their customisations in Home Assistant.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use wism_bridge::serve::{ReadAddress, Served};

/// Version of the stored format.
const FORMAT: u32 = 1;

/// Earlier times come from a clock that is not set yet (no real-time clock, no NTP answer):
/// 2020-09-13.
const PLAUSIBLE_TIME: u64 = 1_600_000_000;

/// When an entity that is not served any more is removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rules {
    /// Counted detections in a row without the entity (at least 1).
    pub misses: u32,
    /// Seconds since the first of these misses.
    pub min_age_secs: u64,
}

/// The announced entities by device slug and entity key.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Inventory {
    devices: BTreeMap<String, BTreeMap<String, Announced>>,
    /// The reads refused at the last detection that was otherwise complete; unknown before.
    refused_reads: Option<BTreeSet<ReadAddress>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Announced {
    /// The Home Assistant platform it was announced on, needed to remove it.
    platform: String,
    /// Counted detections in a row that did not serve it.
    #[serde(default, skip_serializing_if = "is_zero")]
    misses: u32,
    /// Unix time (seconds) of the first of these misses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    missing_since: Option<u64>,
    /// Announced with its platform only until the next counted detection.
    #[serde(default, skip_serializing_if = "is_false")]
    removed: bool,
    /// The platform it had before; that component is removed until the next counted
    /// detection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    replaced: Option<String>,
}

/// A refused read as stored: `[bus address, service, info number]`.
type StoredRead = (u8, Option<u16>, u16);

/// The stored form, with its format version.
#[derive(Serialize, Deserialize)]
struct Stored {
    format: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refused_reads: Option<Vec<StoredRead>>,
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
    /// `(device, key, old platform)` of the entities that changed their platform.
    pub replaced: Vec<(String, String, String)>,
    /// Why the detection did not count; `None` when it did.
    pub not_counted: Option<NotCounted>,
}

/// Why a detection counts no misses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotCounted {
    /// The detection had gaps ([`Served::gaps`]).
    Incomplete,
    /// The gateway refused other reads than at the detection before.
    RefusedReadsChanged,
    /// The inventory has entities, but no complete detection recorded what the gateway
    /// refused (e.g. stored by an older version).
    RefusedReadsUnknown,
    /// The system clock is not set, so the age of a miss is unknown.
    ClockNotSet,
}

impl std::fmt::Display for NotCounted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Incomplete => "the detection is incomplete",
            Self::RefusedReadsChanged => "the gateway refused other reads than before",
            Self::RefusedReadsUnknown => "the reads the gateway refused before are not known",
            Self::ClockNotSet => "the system clock is not set",
        })
    }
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
            refused_reads: stored.refused_reads.map(|reads| {
                reads
                    .into_iter()
                    .map(|(bus_address, service, infonumber)| ReadAddress {
                        bus_address,
                        service,
                        infonumber,
                    })
                    .collect()
            }),
        })
    }

    pub fn to_json(&self) -> String {
        let stored = Stored {
            format: FORMAT,
            refused_reads: self.refused_reads.as_ref().map(|reads| {
                reads
                    .iter()
                    .map(|r| (r.bus_address, r.service, r.infonumber))
                    .collect()
            }),
            devices: self.devices.clone(),
        };
        // Maps of strings and numbers always serialise; an empty string would only make the
        // next start begin a new inventory.
        serde_json::to_string(&stored).unwrap_or_default()
    }

    /// Records a detection at `now` (Unix time in seconds). Only a counted one (see
    /// [`NotCounted`]) counts misses; entities missing from another one keep their count.
    pub fn reconcile(&self, served: &Served, now: u64, rules: Rules) -> Reconciled {
        let otherwise_complete = served.gaps.is_empty();
        let not_counted = if !otherwise_complete {
            Some(NotCounted::Incomplete)
        } else if let Some(reason) = self.refusals_differ(served) {
            Some(reason)
        } else if now < PLAUSIBLE_TIME {
            Some(NotCounted::ClockNotSet)
        } else {
            None
        };
        let counted = not_counted.is_none();

        let mut devices = BTreeMap::new();
        let mut removed = Vec::new();
        let mut replaced = Vec::new();
        for d in &served.devices {
            let slug = &d.device.slug;
            let before = self.devices.get(slug);
            let mut entities = BTreeMap::new();
            for e in &d.entities {
                let platform = e.kind.platform();
                let previous = before.and_then(|b| b.get(&e.key));
                let replaced_platform = match previous {
                    // Removed from Home Assistant already.
                    Some(p) if p.removed => None,
                    Some(p) if p.platform != platform => {
                        replaced.push((slug.clone(), e.key.clone(), p.platform.clone()));
                        Some(p.platform.clone())
                    }
                    Some(p) if !counted => p.replaced.clone(),
                    _ => None,
                };
                let announced = Announced {
                    platform: platform.to_owned(),
                    misses: 0,
                    missing_since: None,
                    removed: false,
                    replaced: replaced_platform,
                };
                entities.insert(e.key.clone(), announced);
            }
            for (key, before) in before.into_iter().flatten() {
                if entities.contains_key(key) {
                    continue;
                }
                let mut after = before.clone();
                if counted {
                    if before.removed {
                        // Removed at the counted detection before: done.
                        continue;
                    }
                    after.replaced = None;
                    after.misses = before.misses.saturating_add(1);
                    let since = *after.missing_since.get_or_insert(now);
                    if after.misses >= rules.misses.max(1)
                        && now.saturating_sub(since) >= rules.min_age_secs
                    {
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
        let refused_reads = if otherwise_complete {
            Some(served.refused_reads.clone())
        } else {
            self.refused_reads.clone()
        };
        Reconciled {
            inventory: Self {
                devices,
                refused_reads,
            },
            removed,
            missing_devices,
            replaced,
            not_counted,
        }
    }

    /// Whether the refused reads keep the detection from counting.
    fn refusals_differ(&self, served: &Served) -> Option<NotCounted> {
        match &self.refused_reads {
            Some(before) if *before == served.refused_reads => None,
            Some(_) => Some(NotCounted::RefusedReadsChanged),
            // A new inventory: no entity of it can count as gone.
            None if self.devices.is_empty() => None,
            None => Some(NotCounted::RefusedReadsUnknown),
        }
    }

    /// `(key, platform)` of the removed entities of a device, to be announced with their
    /// platform only.
    pub fn tombstones(&self, device: &str) -> Vec<(String, &str)> {
        self.entities(device)
            .filter(|(_, a)| a.removed)
            .map(|(key, a)| (key.clone(), a.platform.as_str()))
            .collect()
    }

    /// `(key, old platform)` of the entities of a device that changed their platform, to be
    /// announced with the old platform only before the device is announced.
    pub fn replaced(&self, device: &str) -> Vec<(String, &str)> {
        self.entities(device)
            .filter_map(|(key, a)| Some((key.clone(), a.replaced.as_deref()?)))
            .collect()
    }

    /// The platform an entity was announced on.
    pub fn platform(&self, device: &str, key: &str) -> Option<&str> {
        Some(self.devices.get(device)?.get(key)?.platform.as_str())
    }

    /// Counted detections in a row that did not serve an entity.
    pub fn misses(&self, device: &str, key: &str) -> Option<u32> {
        Some(self.devices.get(device)?.get(key)?.misses)
    }

    fn entities(&self, device: &str) -> impl Iterator<Item = (&String, &Announced)> {
        self.devices.get(device).into_iter().flatten()
    }
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde `skip_serializing_if`"
)]
fn is_zero(n: &u32) -> bool {
    *n == 0
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde `skip_serializing_if`"
)]
fn is_false(b: &bool) -> bool {
    !*b
}
