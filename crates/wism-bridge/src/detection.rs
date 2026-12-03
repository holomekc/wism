//! Runs the device detection of `wism_model::detect` over a gateway and hands its result to
//! the planner.

use std::collections::{BTreeSet, HashMap};

use tracing::{debug, warn};
use wism_gateway::plan::{ReadItem, read_entries};
use wism_model::catalog::Catalog;
use wism_model::detect::{
    self, Installation, PreflightValues, PreloadValues, Refresh, build_topology, decode_preflight,
    decode_preload, finish, identify,
};
use wism_proto::bundle::{EntryState, ResponseEntry};
use wism_proto::system_config as proto;

use crate::entities::Access;
use crate::plan::{DetectedDevice, DetectedParameter};
use crate::serve::{DetectionGap, Gateway, GatewayError, ReadAddress};

/// Group shared by several devices in the user menu; it does not name a device.
const SHARED_GROUP: &str = "Gemeinsame Einstellungen";

/// The detection input from the gateway's system configuration. The firmware comes from the
/// system configuration (`450`), else from the logon answer (`4.50`).
pub fn system_config(
    config: &proto::SystemConfig,
    logon_software: Option<&str>,
) -> detect::SystemConfig {
    let parse = |v: &str| v.replace('.', "").trim().parse::<u32>().ok();
    let firmware = config
        .gateway
        .as_ref()
        .and_then(|g| g.software_version.as_deref())
        .and_then(parse)
        .or_else(|| logon_software.and_then(parse));
    if firmware.is_none() {
        warn!("gateway firmware unknown; parameters that need a newer gateway stay hidden");
    }
    detect::SystemConfig {
        gateway_firmware: firmware.unwrap_or(0),
        bus_devices: config
            .bus_devices
            .iter()
            .map(|d| detect::BusDevice {
                bus_address: d.bus_address,
                device_id: d.device_id,
                software_version: d.software_version,
                software_revision: d.software_revision,
                config: d.config,
            })
            .collect(),
        modbus_devices: config
            .modbus_devices
            .iter()
            .map(|d| detect::ModbusDevice {
                bus_address: d.bus_address,
                device_type: d.device_type,
            })
            .collect(),
    }
}

/// The detected installation, and the reads that came back without data.
#[derive(Debug, Clone)]
pub struct Detected {
    pub installation: Installation,
    /// Reads without data (timeout, busy, an unknown state, OK without a value, or left out
    /// of the answer): what they decide (a device, a parameter) may be missing.
    pub unanswered_reads: usize,
    /// Reads answered `ER`, see [`crate::serve::Served::refused_reads`].
    pub refused_reads: BTreeSet<ReadAddress>,
}

/// Why a detection is incomplete; empty when it is complete. Catalog issues
/// ([`Installation::issues`]) are left out: they are the same at every detection. Refused
/// reads are not a gap on their own; consumers compare them between detections.
pub fn gaps(installation: &Installation, unanswered_reads: usize) -> Vec<DetectionGap> {
    let mut gaps = Vec::new();
    if installation.gateway_firmware == 0 {
        gaps.push(DetectionGap::UnknownFirmware);
    }
    if !installation.skipped.is_empty() {
        gaps.push(DetectionGap::SkippedDevices(installation.skipped.len()));
    }
    if unanswered_reads > 0 {
        gaps.push(DetectionGap::UnansweredReads(unanswered_reads));
    }
    gaps
}

/// Reads what detection needs (two rounds) and selects the parameters of every device.
pub async fn detect<G: Gateway>(
    gateway: &mut G,
    config: &detect::SystemConfig,
    catalog: &Catalog,
) -> Result<Detected, GatewayError> {
    let mut gaps = Answered::default();
    let step1 = identify(config);
    for s in &step1.skipped {
        warn!(source = ?s.source, reason = ?s.reason, "device not recognised, skipped");
    }
    let items: Vec<ReadItem> = step1
        .preflight
        .iter()
        .map(|r| ReadItem {
            bus_address: r.read_bus_address,
            telegrams: vec![r.infonumber],
            service: None,
        })
        .collect();
    let words = read(gateway, &items).await?.into_words(&mut gaps);
    let mut preflight = PreflightValues::new();
    for r in &step1.preflight {
        let Some(raw) = bytes(&words, r.read_bus_address, None, &[r.infonumber]) else {
            continue;
        };
        match decode_preflight(catalog, r, &raw) {
            Ok(Some(value)) => {
                preflight.insert((r.read_bus_address, r.infonumber), value);
            }
            Ok(None) => {}
            Err(e) => debug!(read = ?r, error = %e, "preflight value not decodable"),
        }
    }

    let step2 = build_topology(&step1, &preflight, catalog);
    let service = |ptid: u32| catalog.converter(ptid).and_then(|c| c.service_read);
    let items: Vec<ReadItem> = step2
        .preload
        .iter()
        .filter(|r| !r.telegrams.is_empty())
        .map(|r| ReadItem {
            bus_address: r.read_bus_address,
            telegrams: r.telegrams.clone(),
            service: service(r.ptid),
        })
        .collect();
    let words = read(gateway, &items).await?.into_words(&mut gaps);
    let mut preload = PreloadValues::new();
    for r in &step2.preload {
        let Some(raw) = bytes(&words, r.read_bus_address, service(r.ptid), &r.telegrams) else {
            continue;
        };
        match decode_preload(catalog, r, &raw) {
            Ok(Some(value)) => {
                preload.insert((r.device, r.ptid), value);
            }
            Ok(None) => {}
            Err(e) => debug!(read = ?r, error = %e, "preload value not decodable"),
        }
    }

    let installation = finish(step2, &preload, catalog);
    for issue in &installation.issues {
        debug!(?issue, "detection issue");
    }
    if gaps.unanswered > 0 {
        warn!(
            reads = gaps.unanswered,
            "the gateway did not answer every detection read; devices or values may be missing"
        );
    }
    Ok(Detected {
        installation,
        unanswered_reads: gaps.unanswered,
        refused_reads: gaps.refused,
    })
}

type Words = HashMap<(u8, Option<u16>, u16), u16>;

/// What the gateway answered to a round of reads.
#[derive(Default)]
struct Answered {
    words: Words,
    /// Requested reads without data: timeout, busy, an unknown state, OK without a value, or
    /// left out of the answer.
    unanswered: usize,
    /// Requested reads answered `ER`.
    refused: BTreeSet<ReadAddress>,
}

impl Answered {
    /// The data; what had none is added to `gaps`.
    fn into_words(self, gaps: &mut Answered) -> Words {
        gaps.unanswered += self.unanswered;
        gaps.refused.extend(self.refused);
        self.words
    }
}

/// Reads the items and sorts every requested telegram into data, refused or unanswered.
async fn read<G: Gateway>(gateway: &mut G, items: &[ReadItem]) -> Result<Answered, GatewayError> {
    if items.is_empty() {
        return Ok(Answered::default());
    }
    let answers: Vec<ResponseEntry> = gateway.pull(read_entries(items, None)).await?;
    let mut by_address: HashMap<ReadAddress, &ResponseEntry> = HashMap::new();
    for e in &answers {
        by_address
            .entry(ReadAddress {
                bus_address: e.bus_address,
                service: e.service,
                infonumber: e.infonumber,
            })
            .or_insert(e);
    }
    let mut answered = Answered::default();
    let requested: BTreeSet<ReadAddress> = items
        .iter()
        .flat_map(|item| {
            item.telegrams.iter().map(|&infonumber| ReadAddress {
                bus_address: item.bus_address,
                service: item.service,
                infonumber,
            })
        })
        .collect();
    for address in requested {
        match by_address.get(&address) {
            Some(ResponseEntry {
                state: EntryState::Ok,
                value: Some(word),
                ..
            }) => {
                let key = (address.bus_address, address.service, address.infonumber);
                answered.words.insert(key, *word);
            }
            Some(ResponseEntry {
                state: EntryState::Error,
                ..
            }) => {
                answered.refused.insert(address);
            }
            _ => answered.unanswered += 1,
        }
    }
    Ok(answered)
}

/// Big-endian bytes of the telegrams, once all were answered.
fn bytes(
    words: &Words,
    bus_address: u8,
    service: Option<u16>,
    telegrams: &[u16],
) -> Option<Vec<u8>> {
    if telegrams.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(telegrams.len() * 2);
    for &t in telegrams {
        out.extend(words.get(&(bus_address, service, t))?.to_be_bytes());
    }
    Some(out)
}

/// The detected devices with the parameters that are read, named as in the official client.
pub fn detected_devices(installation: &Installation) -> Vec<DetectedDevice> {
    installation
        .devices
        .iter()
        .map(|d| {
            let selected: Vec<_> = installation
                .parameters
                .iter()
                .filter(|p| p.device == d.key)
                .collect();
            DetectedDevice {
                template: d.template.clone(),
                name: name(d, &selected),
                index: d.key.index,
                read_address: d.read_bus_address,
                write_address: d.write_bus_address,
                sw_version: d.firmware.map(|f| f.to_string()),
                host: d.host.and_then(|host| {
                    let device = installation.devices.iter().find(|h| h.key == host)?;
                    Some((device.template.clone(), device.key.index))
                }),
                parameters: selected
                    .iter()
                    .filter(|p| p.refresh != Refresh::None)
                    .map(|p| DetectedParameter {
                        ptid: p.ptid,
                        access: Access {
                            writable: p.writable,
                            expert: p.expert_only,
                        },
                        push: p.refresh == Refresh::Push,
                    })
                    .collect(),
            }
        })
        .collect()
}

/// Bus devices: their entry in the installer menu (`Heizgerät`, `Mischermodul MM1`). Virtual
/// devices (circuits, hot water) appear there under their host, so they take their own group
/// in the user menu (`Mischerkreis 1`). Else the template name.
fn name(device: &detect::Device, parameters: &[&detect::SelectedParameter]) -> String {
    let views = || parameters.iter().filter_map(|p| p.view.as_ref());
    let installer = || {
        views()
            .filter(|v| v.menu == "Fachmann")
            .find_map(|v| v.sub_menu.as_deref())
            .and_then(|s| s.split('/').next())
    };
    let user = || {
        views()
            .filter(|v| v.menu == "Benutzer" && v.group != SHARED_GROUP)
            .map(|v| v.group.as_str())
            .next()
    };
    let found = if device.source.is_some() {
        installer().or_else(user)
    } else {
        user().or_else(installer)
    };
    found.unwrap_or(&device.template).to_owned()
}
