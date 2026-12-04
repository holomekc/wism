//! What to serve for the detected devices: HA devices and entities, reads, writes.

use std::collections::{BTreeSet, HashMap, HashSet};

use wism_gateway::plan::ReadItem;
use wism_model::catalog::Catalog;

use crate::command::{Rule, Target};
use crate::entities::{Access, Described, Device, Entity, describe};
use crate::serve::{Served, ServedDevice};
use crate::values::Point;

/// A device found on the bus, with the parameters the official client would show for it.
#[derive(Debug, Clone)]
pub struct DetectedDevice {
    /// Device template, e.g. `CGB-2`.
    pub template: String,
    /// German display name; translated for Home Assistant.
    pub name: String,
    /// Instance among the devices of the same template, from 0.
    pub index: u8,
    pub read_address: u8,
    /// Differs from the read address for some modules.
    pub write_address: u8,
    pub sw_version: Option<String>,
    /// Template and index of the device this one belongs to (a mixer circuit to its mixer
    /// module); `None` for devices on their own.
    pub host: Option<(String, u8)>,
    pub parameters: Vec<DetectedParameter>,
}

#[derive(Debug, Clone, Copy)]
pub struct DetectedParameter {
    pub ptid: u32,
    pub access: Access,
}

/// Entity unique ids are `{unique_id_prefix}_{device slug}_{parameter id}`; the MQTT bridge
/// uses `wism_{bridge id}`.
pub fn plan(
    catalog: &Catalog,
    devices: &[DetectedDevice],
    unique_id_prefix: &str,
    language: &str,
    info: serde_json::Value,
) -> Served {
    let mut served = Served {
        devices: vec![],
        points: vec![],
        measured: vec![],
        settings: vec![],
        targets: HashMap::new(),
        info,
        gaps: vec![],
        refused_reads: BTreeSet::default(),
    };
    for detected in devices {
        // Devices of the same name (e.g. two heat generators) get their index.
        let shared = devices.iter().filter(|d| d.name == detected.name).count() > 1;
        let via = detected
            .host
            .as_ref()
            .map(|(template, index)| format!("{}_{index}", slug(template)));
        let slug = format!("{}_{}", slug(&detected.template), detected.index);
        // Some modules name themselves as host.
        let via = via.filter(|via| *via != slug);
        let mut name = catalog.translate(&detected.name, language).to_owned();
        if shared {
            name = format!("{name} {}", detected.index);
        }

        let mut entities = vec![];
        let mut seen = HashSet::new();
        for p in &detected.parameters {
            if !seen.insert(p.ptid) {
                continue;
            }
            let Some(described) = describe(catalog, p.ptid, p.access, language) else {
                continue;
            };
            let key = p.ptid.to_string();
            served.add(&slug, &key, detected, *p, &described);
            entities.push(Entity {
                unique_id: format!("{unique_id_prefix}_{slug}_{key}"),
                key,
                name: described.name,
                kind: described.kind,
                category: described.category,
                enabled_by_default: described.enabled_by_default,
            });
        }
        if entities.is_empty() {
            continue;
        }
        served.devices.push(ServedDevice {
            device: Device {
                slug,
                name,
                model: detected.template.clone(),
                sw_version: detected.sw_version.clone(),
                via,
            },
            entities,
        });
    }
    // A host without entities is not served.
    let slugs: HashSet<String> = served
        .devices
        .iter()
        .map(|d| d.device.slug.clone())
        .collect();
    for d in &mut served.devices {
        d.device.via = d.device.via.take().filter(|via| slugs.contains(via));
    }
    served
}

impl Served {
    fn add(
        &mut self,
        slug: &str,
        key: &str,
        device: &DetectedDevice,
        parameter: DetectedParameter,
        described: &Described,
    ) {
        self.points.push(Point {
            device: slug.to_owned(),
            key: key.to_owned(),
            source: (device.read_address, described.read_service),
            telegrams: described.telegrams.clone(),
            converter: described.converter.clone(),
            kind: described.kind.state_kind(),
        });
        let read = ReadItem {
            bus_address: device.read_address,
            telegrams: described.telegrams.clone(),
            service: described.read_service,
        };
        // Settings and counters change seldom; see `Sampling`.
        if parameter.access.writable || described.kind.is_counter() {
            self.settings.push(read);
        } else {
            self.measured.push(read);
        }
        if described.rule != Rule::ReadOnly {
            self.targets.insert(
                (slug.to_owned(), key.to_owned()),
                Target {
                    bus_address: device.write_address,
                    service: described.write_service,
                    telegrams: described.telegrams.clone(),
                    converter: described.converter.clone(),
                    rule: described.rule.clone(),
                },
            );
        }
    }
}

/// `CGB-2` → `cgb_2`.
fn slug(template: &str) -> String {
    let lower: String = template
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    lower
        .split('_')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("_")
}
