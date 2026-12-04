//! Driving the detection over a gateway, and what it yields for the planner.

#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

use wism_bridge::detection::{detect, detected_devices, device_names, gaps, system_config};
use wism_bridge::entities::Access;
use wism_bridge::serve::{DetectionGap, Gateway, GatewayError, ReadAddress};
use wism_gateway::session::Event;
use wism_model::catalog::Catalog;
use wism_model::detect::metadata::Unrecognized;
use wism_model::detect::{
    BusDevice, Device, DeviceKey, DeviceType, Installation, Origin, Refresh, SelectedParameter,
    Skipped, Source, ViewPlacement,
};
use wism_proto::bundle::{EntryKind, EntryState, RequestEntry, ResponseEntry};
use wism_proto::system_config as proto;

#[test]
fn maps_the_gateway_system_configuration() {
    let gateway = proto::SystemConfig {
        gateway: Some(proto::GatewayInfo {
            gateway_type: Some("Link".into()),
            software_version: Some("450".into()),
        }),
        bus_type: Some("ebus".into()),
        bus_devices: vec![proto::BusDevice {
            bus_address: 0x08,
            software_version: 0x70,
            software_revision: 0x01,
            config: 0x405A,
            device_id: 0x21,
        }],
        modbus_devices: vec![proto::ModbusDevice {
            bus_address: 0x0A,
            software_version: 1,
            device_type: 3,
        }],
        error_message: None,
        invalid_devices: vec![],
    };
    let config = system_config(&gateway, None);
    assert_eq!(config.gateway_firmware, 450);
    assert_eq!(config.bus_devices.len(), 1);
    assert_eq!(config.bus_devices[0].device_id, 0x21);
    assert_eq!(config.bus_devices[0].config, 0x405A);
    assert_eq!(config.modbus_devices[0].device_type, 3);

    // without it in the system configuration, the logon's "4.50" counts
    let without = proto::SystemConfig {
        gateway: None,
        ..gateway
    };
    assert_eq!(system_config(&without, Some("4.50")).gateway_firmware, 450);
    assert_eq!(system_config(&without, None).gateway_firmware, 0);
    // an unreadable value in the system configuration falls back as well
    let unreadable = proto::SystemConfig {
        gateway: Some(proto::GatewayInfo {
            gateway_type: None,
            software_version: Some(String::new()),
        }),
        ..without
    };
    assert_eq!(
        system_config(&unreadable, Some("4.50")).gateway_firmware,
        450
    );
}

fn device(template: &str, device_type: DeviceType, dtid: u32, index: u8) -> Device {
    Device {
        key: DeviceKey { dtid, index },
        template: template.into(),
        device_type,
        read_bus_address: 0x51,
        write_bus_address: 0x41,
        error_state_bus_address: None,
        host: None,
        source: None,
        installation_config_index: 0,
        firmware: Some(208),
        firmware_computed: None,
        serial_number: None,
        production_year: None,
        production_week: None,
    }
}

#[expect(clippy::unnecessary_wraps, reason = "an optional placement")]
fn view(menu: &str, sub_menu: Option<&str>, group: &str) -> Option<ViewPlacement> {
    Some(ViewPlacement {
        view_id: "v".into(),
        menu: menu.into(),
        sub_menu: sub_menu.map(str::to_owned),
        tab: "Heizung".into(),
        group: group.into(),
        sort: 0,
        expert_view: menu == "Fachmann",
    })
}

fn parameter(
    device: DeviceKey,
    ptid: u32,
    refresh: Refresh,
    view: Option<ViewPlacement>,
) -> SelectedParameter {
    SelectedParameter {
        device,
        ptid,
        instance_id: 0,
        read_bus_address: 0x51,
        write_bus_address: 0x41,
        telegrams: vec![1],
        writable: ptid.is_multiple_of(2),
        expert_only: refresh == Refresh::Poll,
        refresh,
        view,
        sort: None,
        origin: Origin::View,
    }
}

#[test]
fn devices_carry_their_parameters_and_the_names_of_the_official_client() {
    let mut module = device("MM", DeviceType::Mm, 10000, 1);
    module.source = Some(Source::Bus(BusDevice {
        bus_address: 0x51,
        device_id: 0x14,
        software_version: 2,
        software_revision: 8,
        config: 0x10,
    }));
    let circuit = device("MK_BM-2", DeviceType::Mk, 20000, 1);
    let hot_water = device("WWSystem_BM-2", DeviceType::WwSystem, 30000, 0);
    let bare = device("SM1", DeviceType::Sm1, 40000, 0);
    let installation = Installation {
        gateway_firmware: 450,
        devices: vec![
            module.clone(),
            circuit.clone(),
            hot_water.clone(),
            bare.clone(),
        ],
        parameters: vec![
            parameter(
                module.key,
                10001,
                Refresh::Push,
                view("Benutzer", None, "Mischerkreis 1"),
            ),
            parameter(
                module.key,
                10002,
                Refresh::Poll,
                view("Fachmann", Some("Mischermodul MM1"), "Anzeigewerte"),
            ),
            parameter(module.key, 10003, Refresh::None, None),
            parameter(
                circuit.key,
                20001,
                Refresh::Push,
                view("Benutzer", None, "Gemeinsame Einstellungen"),
            ),
            parameter(
                circuit.key,
                20002,
                Refresh::Push,
                view("Benutzer", None, "Mischerkreis 1"),
            ),
            // a virtual device appears in the installer menu under its host
            parameter(
                circuit.key,
                20004,
                Refresh::Poll,
                view("Fachmann", Some("Mischermodul MM1"), "Mischerkreis"),
            ),
            parameter(
                hot_water.key,
                30001,
                Refresh::Push,
                view("Benutzer", None, "Warmwasser"),
            ),
            parameter(bare.key, 40001, Refresh::Poll, None),
        ],
        bm0_master: false,
        dfb0: None,
        skipped: vec![],
        issues: vec![],
    };

    let devices = detected_devices(&installation);
    let names: Vec<_> = devices
        .iter()
        .map(|d| (d.template.as_str(), d.index, d.name.as_str()))
        .collect();
    assert_eq!(
        names,
        [
            // the installer menu names the device
            ("MM", 1, "Mischermodul MM1"),
            // virtual devices: their own group, not the shared one
            ("MK_BM-2", 1, "Mischerkreis 1"),
            ("WWSystem_BM-2", 0, "Warmwasser"),
            // nothing better known
            ("SM1", 0, "SM1"),
        ]
    );

    let m = &devices[0];
    assert_eq!((m.read_address, m.write_address), (0x51, 0x41));
    assert_eq!(m.sw_version.as_deref(), Some("208"));
    // parameters that are not read on their own are left out
    let params: Vec<_> = m.parameters.iter().map(|p| (p.ptid, p.access)).collect();
    assert_eq!(
        params,
        [
            (
                10001,
                Access {
                    writable: false,
                    expert: false
                }
            ),
            (
                10002,
                Access {
                    writable: true,
                    expert: true
                }
            ),
        ]
    );
}

/// Answers reads from a table of words; everything else with the state `missing` and no data
/// (`Error`: the device refuses the value), or not at all (`None`).
struct FakeGateway {
    words: HashMap<(u8, u16), u16>,
    missing: Option<EntryState>,
    pulls: usize,
    /// Telegrams asked for.
    requested: usize,
}

impl FakeGateway {
    fn new(words: HashMap<(u8, u16), u16>, missing: EntryState) -> Self {
        Self::answering(words, Some(missing))
    }

    fn answering(words: HashMap<(u8, u16), u16>, missing: Option<EntryState>) -> Self {
        Self {
            words,
            missing,
            pulls: 0,
            requested: 0,
        }
    }
}

impl Gateway for FakeGateway {
    async fn pull(
        &mut self,
        entries: Vec<RequestEntry>,
    ) -> Result<Vec<ResponseEntry>, GatewayError> {
        self.pulls += 1;
        let (words, missing) = (&self.words, &self.missing);
        let answers: Vec<ResponseEntry> = entries
            .iter()
            .flat_map(|e| match e {
                RequestEntry::Read {
                    bus_address,
                    infonumbers,
                    service,
                    ..
                } => infonumbers
                    .iter()
                    .filter_map(|&n| {
                        let value = words.get(&(*bus_address, n)).copied();
                        let state = match (value, missing) {
                            (Some(_), _) => EntryState::Ok,
                            (None, Some(state)) => state.clone(),
                            (None, None) => return None,
                        };
                        Some(ResponseEntry {
                            kind: EntryKind::Read,
                            seq: "A;0".into(),
                            bus_address: *bus_address,
                            infonumber: n,
                            value,
                            state,
                            service: *service,
                        })
                    })
                    .collect::<Vec<_>>(),
                RequestEntry::Write { .. } => vec![],
            })
            .collect();
        self.requested += entries
            .iter()
            .map(|e| match e {
                RequestEntry::Read { infonumbers, .. } => infonumbers.len(),
                RequestEntry::Write { .. } => 0,
            })
            .sum::<usize>();
        Ok(answers)
    }
    async fn subscribe(
        &mut self,
        _: Vec<RequestEntry>,
    ) -> Result<Vec<ResponseEntry>, GatewayError> {
        unreachable!("detection only reads")
    }
    async fn write(&mut self, _: Vec<RequestEntry>) -> Result<Vec<ResponseEntry>, GatewayError> {
        unreachable!("detection only reads")
    }
    async fn next_event(&mut self) -> Option<Event> {
        None
    }
    async fn close(self) {}
}

fn real_catalog() -> Option<Catalog> {
    let path = std::env::var_os("WISM_CATALOG").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/catalog.json"),
        PathBuf::from,
    );
    let Ok(json) = std::fs::read_to_string(&path) else {
        eprintln!("note: no catalog at {}, skipping", path.display());
        return None;
    };
    Some(Catalog::from_json(&json).expect("catalog"))
}

/// The reference installation of the research notes, see `wism-model/tests/detect.rs`.
#[tokio::test]
async fn detects_the_reference_installation_over_a_gateway() {
    let Some(catalog) = real_catalog() else {
        return;
    };
    let words = HashMap::from([
        ((0x08, 10033), 1),
        ((0x08, 10075), 3),
        ((0x08, 2751), 0),
        ((0x08, 10804), 0),
        ((0x08, 10805), 0),
        ((0x51, 2593), 8),
        ((0x35, 10185), 330),
        ((0x35, 10165), 0),
        ((0x35, 10163), 258),
        ((0x35, 10162), 0),
        ((0x35, 10920), 0),
        ((0x35, 10812), 0),
        ((0x35, 10130), 1),
    ]);
    let mut gateway = FakeGateway::new(words, EntryState::Error);
    let detected = detect(&mut gateway, &reference_config(), &catalog)
        .await
        .unwrap();
    // values the devices do not have are answers
    assert_eq!(detected.unanswered_reads, 0);
    let installation = detected.installation;
    let templates: Vec<_> = installation
        .devices
        .iter()
        .map(|d| d.template.as_str())
        .collect();
    assert_eq!(
        templates,
        ["CGB-2", "BM-2", "MM", "ISM", "MK_BM-2", "WWSystem_BM-2"]
    );
    // preflight and preload: two rounds of reads
    assert_eq!(gateway.pulls, 2);
    let devices = detected_devices(&installation);
    assert_eq!(devices.len(), 6);
    let read: Vec<_> = devices
        .iter()
        .map(|d| (d.name.as_str(), d.parameters.len()))
        .collect();
    eprintln!("{read:?}");
    // the gateway's own values do not come from the bus
    assert!(
        devices
            .iter()
            .all(|d| (d.template == "ISM") == d.parameters.is_empty()),
        "{read:?}"
    );
}

const EMPTY_CATALOG: &str = r#"{
  "format": 1, "source": "test", "devices": [], "views": [], "conditions": {},
  "parameters": [], "converters": [], "texts": {}
}"#;

/// What a read without data decides (a device, a parameter) may be missing from the detection:
/// timeout, busy, unknown states, OK without data, and entries missing from the answer.
#[tokio::test]
async fn reads_without_data_are_counted() {
    let catalog = Catalog::from_json(EMPTY_CATALOG).unwrap();
    for missing in [
        Some(EntryState::Timeout),
        Some(EntryState::Busy),
        Some(EntryState::Other("XX".into())),
        Some(EntryState::Ok),
        None,
    ] {
        let mut gateway = FakeGateway::answering(HashMap::new(), missing.clone());
        let detected = detect(&mut gateway, &reference_config(), &catalog)
            .await
            .unwrap();
        assert!(gateway.requested > 0);
        assert_eq!(detected.unanswered_reads, gateway.requested, "{missing:?}");
        assert!(detected.refused_reads.is_empty(), "{missing:?}");
    }
}

/// `ER` usually means the device does not have the value, but the official client treats it
/// like busy: the refused reads are reported, so a change between detections can be noticed.
#[tokio::test]
async fn refused_reads_are_reported() {
    let catalog = Catalog::from_json(EMPTY_CATALOG).unwrap();
    let mut gateway = FakeGateway::new(HashMap::new(), EntryState::Error);
    let detected = detect(&mut gateway, &reference_config(), &catalog)
        .await
        .unwrap();
    assert_eq!(detected.unanswered_reads, 0);
    assert_eq!(detected.refused_reads.len(), gateway.requested);
    assert!(detected.refused_reads.iter().any(|r| *r
        == ReadAddress {
            bus_address: 0x08,
            service: None,
            infonumber: 10033,
        }));
}

#[test]
fn a_detection_with_skipped_devices_or_unanswered_reads_has_gaps() {
    let mut installation = Installation {
        gateway_firmware: 450,
        devices: vec![],
        parameters: vec![],
        bm0_master: false,
        dfb0: None,
        skipped: vec![],
        issues: vec![],
    };
    assert_eq!(gaps(&installation, 0), []);
    assert_eq!(gaps(&installation, 3), [DetectionGap::UnansweredReads(3)]);
    installation.gateway_firmware = 0;
    assert_eq!(gaps(&installation, 0), [DetectionGap::UnknownFirmware]);
    installation.gateway_firmware = 450;
    let unknown = BusDevice {
        bus_address: 0x08,
        device_id: 0xEE,
        software_version: 1,
        software_revision: 0,
        config: 0,
    };
    installation.skipped.push(Skipped {
        source: Source::Bus(unknown),
        reason: Unrecognized::UnknownHeatGenerator {
            bus_address: 0x08,
            device_id: 0xEE,
        },
    });
    assert_eq!(
        gaps(&installation, 2),
        [
            DetectionGap::SkippedDevices(1),
            DetectionGap::UnansweredReads(2)
        ]
    );
}

/// The system configuration of the reference installation.
fn reference_config() -> wism_model::detect::SystemConfig {
    system_config(
        &proto::parse_response(include_str!(
            "../../wism-proto/tests/fixtures/systemconfig-response.xml"
        ))
        .unwrap(),
        Some("4.50"),
    )
}

/// The names devices can get, as texts the catalog translates: the sources of the device
/// names in Home Assistant's translation files.
#[test]
fn device_names_are_the_translated_texts_of_the_naming_views() {
    let catalog = Catalog::from_json(
        r#"{
      "format": 1, "source": "test", "conditions": {}, "parameters": [], "converters": [],
      "devices": [ { "dtid": 1, "name": "MM", "parameters": [] } ],
      "views": [
        { "id": "a", "tab": "t", "group": "Mischerkreis #X#", "menu": "Benutzer", "sort": 0,
          "refs": [ { "ptid": 1, "dtid": 1, "choose": "True", "read_only": "True" } ] },
        { "id": "b", "tab": "t", "group": "Gemeinsame Einstellungen", "menu": "Benutzer", "sort": 0,
          "refs": [ { "ptid": 2, "dtid": 1, "choose": "True", "read_only": "True" } ] },
        { "id": "c", "tab": "t", "group": "Anzeigewerte", "menu": "Fachmann",
          "sub_menu": "Mischermodul MM#X#/Anzeige", "sort": 0,
          "refs": [ { "ptid": 3, "dtid": 1, "choose": "True", "read_only": "True" } ] },
        { "id": "d", "tab": "t", "group": "Warmwasser", "menu": "Benutzer", "sort": 0,
          "refs": [ { "ptid": 4, "dtid": 1, "choose": "True", "read_only": "True" } ] },
        { "id": "e", "tab": "t", "group": "Solar", "menu": "Benutzer", "sort": 0,
          "refs": [ { "ptid": 5, "dtid": 2, "choose": "True", "read_only": "True" } ] }
      ]
    }"#,
    )
    .unwrap();
    let texts: BTreeSet<String> = [
        "Mischerkreis 1",
        "Mischerkreis 12",
        "Mischerkreis Status",
        "Mischerkreis",
        "Mischermodul MM2",
        "Gemeinsame Einstellungen",
        "Warmwasser",
        "Solar",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    let names: Vec<_> = device_names(&catalog, &texts).into_iter().collect();
    assert_eq!(
        names,
        [
            "Mischerkreis 1",
            "Mischerkreis 12",
            "Mischermodul MM2",
            "Warmwasser"
        ]
    );
}
