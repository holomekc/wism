//! A scripted ISM7 / WOLF Link gateway for tests (feature `testing`).
//!
//! It speaks the wire protocol on in-memory streams ([`FakeGateway::connect`]), so the whole
//! stack (session, logon, detection, serving, supervision) runs against it without a heating
//! system. The Python bindings expose it as `wism.testing.FakeGateway`.
//!
//! What it models: logon (password, refusals), the system configuration (bus devices),
//! telegram values per bus address and info number, push subscriptions (a changed value is
//! pushed to every connection that subscribed to it), writes (acknowledged or rejected),
//! dropped connections and a gateway that stops answering for a while. Telegrams without a
//! value are answered `OK` without data, as a device without that value. Service numbers are echoed, not interpreted.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use futures::{SinkExt, StreamExt};
use quick_xml::escape::escape;
use quick_xml::events::{BytesStart, Event as Xml};
use tokio::io::DuplexStream;
use tokio::sync::{broadcast, watch};
use tokio_util::codec::Framed;
use wism_gateway::codec::{Frame, FrameCodec};
use wism_model::detect::metadata;
use wism_proto::hex;
use wism_proto::logon::LogonState;
use wism_proto::message_type::MessageType;
use wism_proto::system_config::BusDevice;

/// Buffer of one in-memory connection, in each direction.
const BUFFER: usize = 256 * 1024;

/// A fake gateway; clones share it.
#[derive(Clone)]
pub struct FakeGateway {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for FakeGateway {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeGateway").finish_non_exhaustive()
    }
}

struct Inner {
    state: Mutex<State>,
    /// Telegrams whose value changed: (bus address, info number).
    changed: broadcast::Sender<(u8, u16)>,
    paused: watch::Sender<bool>,
    /// Push subscription requests wait unanswered while set.
    held: watch::Sender<bool>,
    /// Bumped to drop every open connection.
    kick: watch::Sender<u64>,
}

/// What the gateway reports about itself at logon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// `<type>`, e.g. `ISM7` or `Link`.
    pub gateway_type: String,
    pub serial_number: Option<String>,
    /// `mac-address-lan` of the ISM configuration.
    pub mac_address: Option<String>,
    pub software_version: String,
    pub hardware_version: String,
    pub installation_name: String,
}

impl Default for Identity {
    fn default() -> Self {
        Self {
            gateway_type: "ISM7".into(),
            serial_number: Some("FAKE00000001".into()),
            mac_address: Some("02:00:00:00:00:01".into()),
            software_version: "4.50".into(),
            hardware_version: "fake-1".into(),
            installation_name: "Fake installation".into(),
        }
    }
}

/// A write the gateway received.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    pub bus_address: u8,
    pub infonumber: u16,
    pub value: u16,
    pub service: Option<u16>,
}

/// Counters for assertions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stats {
    /// Connections opened so far.
    pub connections: usize,
    /// Connections open now.
    pub open: usize,
    /// Most connections open at the same time.
    pub max_open: usize,
    /// Logon requests (accepted or not).
    pub logons: usize,
    /// Push subscriptions active now.
    pub subscriptions: usize,
    /// Connections the client closed after removing its subscriptions.
    pub clean_closes: usize,
}

struct State {
    password: String,
    identity: Identity,
    refusal: Option<LogonState>,
    unreachable: bool,
    devices: Vec<BusDevice>,
    /// Write address → read address of a device whose addresses differ.
    aliases: HashMap<u8, u8>,
    values: HashMap<(u8, u16), u16>,
    reject_writes: bool,
    writes: Vec<Written>,
    stats: Stats,
    /// Subscribed telegrams (bus address, info number, sampling interval) per open
    /// connection.
    subscribed: HashMap<usize, Vec<(u8, u16, Option<u16>)>>,
}

/// The reference installation of the research notes: CGB-2, BM-2 and a mixer module, with the
/// values detection reads first.
const REFERENCE_DEVICES: [(u8, u8, u8, u8, u16); 3] = [
    (0x08, 0x21, 0x70, 0x01, 0x405A),
    (0x35, 0x20, 0x02, 0x04, 0xC000),
    (0x51, 0x14, 0x02, 0x08, 0x10),
];
const REFERENCE_VALUES: [(u8, u16, u16); 13] = [
    (0x08, 10033, 1),
    (0x08, 10075, 3),
    (0x08, 2751, 0),
    (0x08, 10804, 0),
    (0x08, 10805, 0),
    (0x51, 2593, 8),
    (0x35, 10185, 330),
    (0x35, 10165, 0),
    (0x35, 10163, 258),
    (0x35, 10162, 0),
    (0x35, 10920, 0),
    (0x35, 10812, 0),
    (0x35, 10130, 1),
];

impl FakeGateway {
    /// A gateway without bus devices that accepts `password`.
    pub fn new(password: &str) -> Self {
        Self {
            inner: Arc::new(Inner {
                state: Mutex::new(State {
                    password: password.to_owned(),
                    identity: Identity::default(),
                    refusal: None,
                    unreachable: false,
                    devices: vec![],
                    aliases: HashMap::new(),
                    values: HashMap::new(),
                    reject_writes: false,
                    writes: vec![],
                    stats: Stats::default(),
                    subscribed: HashMap::new(),
                }),
                changed: broadcast::channel(1024).0,
                paused: watch::Sender::new(false),
                held: watch::Sender::new(false),
                kick: watch::Sender::new(0),
            }),
        }
    }

    /// CGB-2, BM-2 and MM as in `docs/research`: with the built-in catalog, detection finds
    /// a heat generator, a control module, a mixer module, the gateway, a mixer circuit and
    /// hot water.
    pub fn reference(password: &str) -> Self {
        let fake = Self::new(password);
        for (bus_address, device_id, software_version, software_revision, config) in
            REFERENCE_DEVICES
        {
            fake.add_bus_device(BusDevice {
                bus_address,
                device_id,
                software_version,
                software_revision,
                config,
            });
        }
        for (bus_address, infonumber, value) in REFERENCE_VALUES {
            fake.set_value(bus_address, infonumber, Some(value));
        }
        fake
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.inner.state()
    }

    /// Whether `other` is this gateway (a clone of it), not just one set up the same way.
    pub fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }

    pub fn identity(&self) -> Identity {
        self.state().identity.clone()
    }

    pub fn set_identity(&self, identity: Identity) {
        self.state().identity = identity;
    }

    pub fn set_password(&self, password: &str) {
        password.clone_into(&mut self.state().password);
    }

    /// Adds a device to the system configuration. Writes to its write address change the
    /// values read at its bus address.
    pub fn add_bus_device(&self, device: BusDevice) {
        let mut state = self.state();
        if let Ok(info) = metadata::device_info(
            device.bus_address,
            device.device_id,
            device.software_version,
            device.software_revision,
            device.config,
        ) && info.write_bus_address != device.bus_address
        {
            state
                .aliases
                .insert(info.write_bus_address, device.bus_address);
        }
        state.devices.push(device);
    }

    /// Removes a device from the system configuration, e.g. a module that stopped answering;
    /// the next detection does not find it. Its values stay.
    pub fn remove_bus_device(&self, bus_address: u8) {
        let mut state = self.state();
        state.devices.retain(|d| d.bus_address != bus_address);
        state.aliases.retain(|_, read| *read != bus_address);
    }

    /// Sets (or with `None` removes) the raw word of a telegram; subscribers get a push when
    /// it changed.
    pub fn set_value(&self, bus_address: u8, infonumber: u16, value: Option<u16>) {
        let key = (bus_address, infonumber);
        let changed = {
            let mut state = self.state();
            match value {
                Some(v) => state.values.insert(key, v) != Some(v),
                None => state.values.remove(&key).is_some(),
            }
        };
        if changed {
            // No receiver: nobody subscribed.
            let _ = self.inner.changed.send(key);
        }
    }

    pub fn value(&self, bus_address: u8, infonumber: u16) -> Option<u16> {
        self.state().values.get(&(bus_address, infonumber)).copied()
    }

    /// Logons are refused with `state` (e.g. busy) until called with `None`.
    pub fn refuse_logon(&self, state: Option<LogonState>) {
        self.state().refusal = state;
    }

    /// New connections fail as if the gateway were not reachable.
    pub fn set_unreachable(&self, unreachable: bool) {
        self.state().unreachable = unreachable;
    }

    /// Writes are answered with an error and not applied.
    pub fn reject_writes(&self, reject: bool) {
        self.state().reject_writes = reject;
    }

    /// Writes received so far.
    pub fn writes(&self) -> Vec<Written> {
        self.state().writes.clone()
    }

    /// Telegrams (bus address, info number) that open connections subscribed to, sorted.
    pub fn subscribed(&self) -> Vec<(u8, u16)> {
        let mut all: Vec<_> = self
            .state()
            .subscribed
            .values()
            .flatten()
            .map(|&(bus_address, infonumber, _)| (bus_address, infonumber))
            .collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// The sampling interval (seconds) of each subscribed telegram (bus address, info
    /// number); the shortest if several connections subscribed to it.
    pub fn sampling(&self) -> HashMap<(u8, u16), u16> {
        let mut out: HashMap<(u8, u16), u16> = HashMap::new();
        for &(bus_address, infonumber, secs) in self.state().subscribed.values().flatten() {
            if let Some(secs) = secs {
                out.entry((bus_address, infonumber))
                    .and_modify(|s| *s = (*s).min(secs))
                    .or_insert(secs);
            }
        }
        out
    }

    pub fn stats(&self) -> Stats {
        self.state().stats.clone()
    }

    /// While paused, requests are received but not answered.
    pub fn pause(&self, paused: bool) {
        self.inner.paused.send_replace(paused);
    }

    /// While held, push subscription requests are received but not answered; other requests
    /// are. Shows a session that is still reading its first values.
    pub fn hold_subscriptions(&self, held: bool) {
        self.inner.held.send_replace(held);
    }

    /// Drops every open connection, as if the network failed.
    pub fn disconnect(&self) {
        self.inner.kick.send_modify(|n| *n += 1);
    }

    /// Opens a connection; the gateway side runs on the current tokio runtime.
    pub fn connect(&self) -> std::io::Result<DuplexStream> {
        let id = {
            let mut state = self.state();
            if state.unreachable {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::ConnectionRefused,
                    "fake gateway unreachable",
                ));
            }
            let counts = &mut state.stats;
            counts.connections += 1;
            let id = counts.connections;
            counts.open += 1;
            counts.max_open = counts.max_open.max(counts.open);
            id
        };
        let (client, server) = tokio::io::duplex(BUFFER);
        tokio::spawn(Connection::new(self.inner.clone(), id).run(server));
        Ok(client)
    }
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// How a connection ended.
enum End {
    ClosedByClient,
    Dropped,
}

/// A read entry of a push subscription.
#[derive(Debug, Clone)]
struct Read {
    seq: String,
    bus_address: u8,
    infonumbers: Vec<u16>,
    sampling_secs: Option<u16>,
    service: Option<u16>,
}

#[derive(Debug)]
enum Entry {
    Read(Read),
    Write(String, Written),
}

struct Connection {
    inner: Arc<Inner>,
    id: usize,
    /// Push subscriptions by bundle id.
    subscriptions: HashMap<u32, Vec<Read>>,
}

impl Connection {
    fn new(inner: Arc<Inner>, id: usize) -> Self {
        Self {
            inner,
            id,
            subscriptions: HashMap::new(),
        }
    }

    async fn run(mut self, stream: DuplexStream) {
        let mut framed = Framed::new(stream, FrameCodec);
        let mut changed = self.inner.changed.subscribe();
        let mut kick = self.inner.kick.subscribe();
        let mut paused = self.inner.paused.subscribe();
        let mut held = self.inner.held.subscribe();
        let end = loop {
            tokio::select! {
                _ = kick.changed() => break End::Dropped,
                frame = framed.next() => {
                    let Some(Ok(frame)) = frame else { break End::ClosedByClient };
                    if *paused.borrow_and_update() {
                        tokio::select! {
                            _ = paused.wait_for(|p| !*p) => {}
                            _ = kick.changed() => break End::Dropped,
                        }
                    }
                    if *held.borrow_and_update() && is_subscription(&frame) {
                        tokio::select! {
                            _ = held.wait_for(|h| !*h) => {}
                            _ = kick.changed() => break End::Dropped,
                        }
                    }
                    if let Some(reply) = self.answer(&frame)
                        && framed.send(reply).await.is_err()
                    {
                        break End::Dropped;
                    }
                }
                key = changed.recv() => {
                    let key = match key {
                        Ok(key) => key,
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => break End::Dropped,
                    };
                    for push in self.pushes(key) {
                        if framed.send(push).await.is_err() {
                            break;
                        }
                    }
                }
            }
        };
        let mut state = self.inner.state();
        state.subscribed.remove(&self.id);
        let counts = &mut state.stats;
        counts.open = counts.open.saturating_sub(1);
        counts.subscriptions = counts
            .subscriptions
            .saturating_sub(self.subscriptions.len());
        if matches!(end, End::ClosedByClient) && self.subscriptions.is_empty() {
            counts.clean_closes += 1;
        }
    }

    fn answer(&mut self, frame: &Frame) -> Option<Frame> {
        let text = String::from_utf8_lossy(&frame.payload);
        let text = text.trim_start_matches('\u{feff}');
        let (ty, xml) = match MessageType::try_from(frame.msg_type).ok()? {
            MessageType::LogonRequest => (MessageType::LogonResponse, self.logon(text)),
            MessageType::SystemConfigRequest => {
                (MessageType::SystemConfigResponse, self.system_config())
            }
            MessageType::IsmConfigRequest => (MessageType::IsmConfigResponse, self.ism_config()),
            MessageType::BundleRequest => (MessageType::BundleResponse, self.bundle(text)?),
            _ => return None,
        };
        Some(Frame {
            msg_type: ty.into(),
            payload: xml.into_bytes(),
        })
    }

    fn logon(&self, xml: &str) -> String {
        let password = password(xml).unwrap_or_default();
        let mut state = self.inner.state();
        state.stats.logons += 1;
        let refusal = match &state.refusal {
            Some(state) => Some(state.clone()),
            None if password != state.password => Some(LogonState::InvalidCredentials),
            None => None,
        };
        if let Some(refusal) = refusal {
            return format!(
                r#"<direct-logon-response state="{}"/>"#,
                logon_state(&refusal)
            );
        }
        let id = &state.identity;
        let mut xml = String::from(r#"<direct-logon-response state="ok">"#);
        let _ = write!(
            xml,
            "<installationname>{}</installationname>",
            escape(&id.installation_name)
        );
        if let Some(serial) = &id.serial_number {
            let _ = write!(xml, "<serialnumber>{}</serialnumber>", escape(serial));
        }
        let _ = write!(
            xml,
            "<ism-softwareversion>{}</ism-softwareversion><ism-hardwareversion>{}</ism-hardwareversion><type>{}</type></direct-logon-response>",
            escape(&id.software_version),
            escape(&id.hardware_version),
            escape(&id.gateway_type)
        );
        xml
    }

    fn ism_config(&self) -> String {
        let state = self.inner.state();
        let mut xml = String::from(r#"<ism-config-response sid="1">"#);
        if let Some(mac) = &state.identity.mac_address {
            let _ = write!(xml, "<mac-address-lan>{}</mac-address-lan>", escape(mac));
        }
        xml.push_str("</ism-config-response>");
        xml
    }

    fn system_config(&self) -> String {
        let state = self.inner.state();
        let mut xml = format!(
            r#"<read-systemconfig-response sid="1"><gateway type="{}" softwareNumber="0" softwareVersion="{}"/><busconfig type="ebus"><busDevices>"#,
            escape(&state.identity.gateway_type),
            escape(state.identity.software_version.replace('.', ""))
        );
        for d in &state.devices {
            let _ = write!(
                xml,
                r#"<busDevice ba="{}" sv="{}" sr="{}" cfg="0x{:04X}" did="{}"/>"#,
                hex::format_u8(d.bus_address),
                hex::format_u8(d.software_version),
                hex::format_u8(d.software_revision),
                d.config,
                hex::format_u8(d.device_id)
            );
        }
        xml.push_str("</busDevices></busconfig></read-systemconfig-response>");
        xml
    }

    fn bundle(&mut self, xml: &str) -> Option<String> {
        let (id, kind, entries) = parse_bundle(xml)?;
        let mut out = String::new();
        match kind.as_str() {
            "pull" | "push" => {
                let reads: Vec<Read> = entries
                    .into_iter()
                    .filter_map(|e| match e {
                        Entry::Read(r) => Some(r),
                        Entry::Write(..) => None,
                    })
                    .collect();
                let state = self.inner.state();
                for read in &reads {
                    read_entries(&mut out, read, &state.values);
                }
                drop(state);
                if kind == "push" && self.subscriptions.insert(id, reads).is_none() {
                    self.inner.state().stats.subscriptions += 1;
                }
                self.publish();
            }
            "write" => {
                let mut changed = vec![];
                {
                    let mut state = self.inner.state();
                    for entry in entries {
                        let Entry::Write(seq, w) = entry else {
                            continue;
                        };
                        let st = if state.reject_writes { "ER" } else { "OK" };
                        let _ = write!(
                            out,
                            r#"<iac se="{}" ba="{}" in="{}" st="{st}"{}/>"#,
                            escape(&seq),
                            hex::format_u8(w.bus_address),
                            w.infonumber,
                            service(w.service)
                        );
                        if !state.reject_writes {
                            let read = state.aliases.get(&w.bus_address).copied();
                            let key = (read.unwrap_or(w.bus_address), w.infonumber);
                            if state.values.insert(key, w.value) != Some(w.value) {
                                changed.push(key);
                            }
                            state.writes.push(w);
                        }
                    }
                }
                for key in changed {
                    let _ = self.inner.changed.send(key);
                }
            }
            "remove" => {
                if self.subscriptions.remove(&id).is_some() {
                    let stats = &mut self.inner.state().stats;
                    stats.subscriptions = stats.subscriptions.saturating_sub(1);
                }
                self.publish();
            }
            "clear" => {
                let n = self.subscriptions.len();
                self.subscriptions.clear();
                let stats = &mut self.inner.state().stats;
                stats.subscriptions = stats.subscriptions.saturating_sub(n);
                self.publish();
            }
            _ => return None,
        }
        Some(format!(
            r#"<tbres bn="{id}" gw="1" st="OK" ts="" emsg="">{out}</tbres>"#
        ))
    }

    /// Shows this connection's subscribed telegrams in [`FakeGateway::subscribed`].
    fn publish(&self) {
        let telegrams = self
            .subscriptions
            .values()
            .flatten()
            .flat_map(|r| {
                r.infonumbers
                    .iter()
                    .map(|n| (r.bus_address, *n, r.sampling_secs))
            })
            .collect();
        self.inner.state().subscribed.insert(self.id, telegrams);
    }

    /// Push bundles for a changed telegram, one per subscription that reads it.
    fn pushes(&self, key: (u8, u16)) -> Vec<Frame> {
        let state = self.inner.state();
        self.subscriptions
            .iter()
            .filter_map(|(id, reads)| {
                let mut out = String::new();
                for read in reads
                    .iter()
                    .filter(|r| r.bus_address == key.0 && r.infonumbers.contains(&key.1))
                {
                    read_entries(&mut out, read, &state.values);
                }
                (!out.is_empty()).then(|| Frame {
                    msg_type: MessageType::BundleResponse.into(),
                    payload: format!(
                        r#"<tbres bn="{id}" gw="1" st="OK" ts="" emsg="">{out}</tbres>"#
                    )
                    .into_bytes(),
                })
            })
            .collect()
    }
}

fn read_entries(out: &mut String, read: &Read, values: &HashMap<(u8, u16), u16>) {
    for n in &read.infonumbers {
        let _ = write!(
            out,
            r#"<irs se="{}" ba="{}" in="{n}""#,
            escape(&read.seq),
            hex::format_u8(read.bus_address)
        );
        match values.get(&(read.bus_address, *n)) {
            Some(v) => {
                let [high, low] = v.to_be_bytes();
                let _ = write!(
                    out,
                    r#" dl="{}" dh="{}" st="OK""#,
                    hex::format_u8(low),
                    hex::format_u8(high)
                );
            }
            // The device has no value for it.
            None => out.push_str(r#" st="OK""#),
        }
        out.push_str(&service(read.service));
        out.push_str("/>");
    }
}

fn service(service: Option<u16>) -> String {
    service
        .map(|s| format!(r#" snr="{s}""#))
        .unwrap_or_default()
}

fn logon_state(state: &LogonState) -> &str {
    match state {
        LogonState::Ok => "ok",
        LogonState::Pending => "pending",
        LogonState::Busy => "busy",
        LogonState::InvalidCredentials => "invalidCredentials",
        LogonState::Error => "error",
        LogonState::Other(s) => s,
    }
}

/// The password of a logon request.
fn password(xml: &str) -> Option<String> {
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut inside = false;
    loop {
        match reader.read_event().ok()? {
            Xml::Start(e) if e.name().as_ref() == "password" => inside = true,
            Xml::Text(t) if inside => return Some(t.xml10_content().into_owned()),
            Xml::End(e) if e.name().as_ref() == "password" => return Some(String::new()),
            Xml::Eof => return None,
            _ => {}
        }
    }
}

/// Bundle id, kind and entries of a `tbreq`.
/// A request that subscribes to pushes.
fn is_subscription(frame: &Frame) -> bool {
    frame.msg_type == u16::from(MessageType::BundleRequest)
        && parse_bundle(String::from_utf8_lossy(&frame.payload).trim_start_matches('\u{feff}'))
            .is_some_and(|(_, kind, _)| kind == "push")
}

fn parse_bundle(xml: &str) -> Option<(u32, String, Vec<Entry>)> {
    let mut reader = quick_xml::Reader::from_str(xml);
    let mut head = None;
    let mut entries = vec![];
    loop {
        let element = match reader.read_event().ok()? {
            Xml::Start(e) | Xml::Empty(e) => e,
            Xml::Eof => break,
            _ => continue,
        };
        let a = attributes(&element)?;
        let get = |key: &str| a.get(key).map(String::as_str);
        match element.name().as_ref() {
            "tbreq" => head = Some((get("bn")?.parse().ok()?, get("ty")?.to_owned())),
            "ird" => entries.push(Entry::Read(Read {
                seq: get("se")?.to_owned(),
                bus_address: hex::parse_u8(get("ba")?).ok()?,
                infonumbers: get("in")?
                    .split_whitespace()
                    .map(str::parse)
                    .collect::<Result<_, _>>()
                    .ok()?,
                sampling_secs: get("is").map(str::parse).transpose().ok()?,
                service: get("snr").map(str::parse).transpose().ok()?,
            })),
            "iwr" => {
                let low = hex::parse_u8(get("dl")?).ok()?;
                let high = hex::parse_u8(get("dh")?).ok()?;
                entries.push(Entry::Write(
                    get("se")?.to_owned(),
                    Written {
                        bus_address: hex::parse_u8(get("ba")?).ok()?,
                        infonumber: get("in")?.parse().ok()?,
                        value: u16::from_be_bytes([high, low]),
                        service: get("snr").map(str::parse).transpose().ok()?,
                    },
                ));
            }
            _ => {}
        }
    }
    let (id, kind) = head?;
    Some((id, kind, entries))
}

fn attributes(e: &BytesStart) -> Option<HashMap<String, String>> {
    e.attributes()
        .map(|attr| {
            let attr = attr.ok()?;
            Some((
                attr.key.as_ref().to_owned(),
                attr.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                    .ok()?
                    .into_owned(),
            ))
        })
        .collect()
}
