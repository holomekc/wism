//! Runs the device detection of `wism_model::detect` over a gateway and hands its result to
//! the planner.

use std::collections::HashMap;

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
use crate::serve::{DetectionGap, Gateway, GatewayError};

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

/// The detected installation, and how many of its reads the gateway left unanswered.
#[derive(Debug, Clone)]
pub struct Detected {
    pub installation: Installation,
    /// Reads answered with timeout or busy: what they decide (a device, a parameter) may be
    /// missing. A value the device does not have is an answer.
    pub unanswered_reads: usize,
}

/// Why a detection is incomplete; empty when it is complete. Catalog issues
/// ([`Installation::issues`]) are left out: they are the same at every detection.
pub fn gaps(installation: &Installation, unanswered_reads: usize) -> Vec<DetectionGap> {
    let mut gaps = Vec::new();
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
    let mut unanswered_reads = 0;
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
    let words = read(gateway, &items, &mut unanswered_reads).await?;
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
    let words = read(gateway, &items, &mut unanswered_reads).await?;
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
    if unanswered_reads > 0 {
        warn!(
            reads = unanswered_reads,
            "the gateway did not answer every detection read; devices or values may be missing"
        );
    }
    Ok(Detected {
        installation,
        unanswered_reads,
    })
}

type Words = HashMap<(u8, Option<u16>, u16), u16>;

/// Reads the items; counts the answers that came back with timeout or busy in `unanswered`.
async fn read<G: Gateway>(
    gateway: &mut G,
    items: &[ReadItem],
    unanswered: &mut usize,
) -> Result<Words, GatewayError> {
    if items.is_empty() {
        return Ok(Words::new());
    }
    let answers: Vec<ResponseEntry> = gateway.pull(read_entries(items, None)).await?;
    *unanswered += answers
        .iter()
        .filter(|e| matches!(e.state, EntryState::Timeout | EntryState::Busy))
        .count();
    Ok(answers
        .into_iter()
        .filter(|e| e.state == EntryState::Ok)
        .filter_map(|e| Some(((e.bus_address, e.service, e.infonumber), e.value?)))
        .collect())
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
