//! Telegram bundles: `tbreq` (message type 4) and `tbres` (message type 5).

use std::fmt::Write as _;

use quick_xml::XmlVersion;
use quick_xml::escape::escape;
use quick_xml::events::{BytesStart, Event};

use crate::{ProtoError, hex};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BundleKind {
    Pull,
    Push,
    Write,
    Remove,
    Clear,
}

impl BundleKind {
    fn as_wire(self) -> &'static str {
        match self {
            Self::Pull => "pull",
            Self::Push => "push",
            Self::Write => "write",
            Self::Remove => "remove",
            Self::Clear => "clear",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestEntry {
    /// `ird`: read one or more info numbers of a bus device.
    Read {
        seq: String,
        bus_address: u8,
        infonumbers: Vec<u16>,
        sampling_secs: Option<u16>,
        /// Service number (`snr`) for values that are read through a special service.
        service: Option<u16>,
    },
    /// `iwr`: write a 16-bit value to one info number.
    Write {
        seq: String,
        bus_address: u8,
        infonumber: u16,
        value: u16,
        /// Service number (`snr`) for values that are written through a special service.
        service: Option<u16>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleRequest {
    /// Bundle id (`bn`); the response carries the same id.
    pub id: u32,
    pub gateway: String,
    pub abort_on_error: bool,
    pub kind: BundleKind,
    pub entries: Vec<RequestEntry>,
}

impl BundleRequest {
    /// Serializes the request. Fails for entries the gateway cannot answer (no info numbers).
    pub fn to_xml(&self) -> Result<String, ProtoError> {
        if let Some(RequestEntry::Read { seq, .. }) = self
            .entries
            .iter()
            .find(|e| matches!(e, RequestEntry::Read { infonumbers, .. } if infonumbers.is_empty()))
        {
            return Err(ProtoError::Malformed(format!(
                "read entry {seq} has no info numbers"
            )));
        }
        let mut xml = String::from(r#"<?xml version="1.0" encoding="utf-8"?>"#);
        let _ = write!(
            xml,
            r#"<tbreq bn="{}" gw="{}" ae="{}" ty="{}""#,
            self.id,
            escape(&self.gateway),
            self.abort_on_error,
            self.kind.as_wire()
        );
        if self.entries.is_empty() {
            xml.push_str("/>");
            return Ok(xml);
        }
        xml.push('>');
        for entry in &self.entries {
            write_entry(&mut xml, entry);
        }
        xml.push_str("</tbreq>");
        Ok(xml)
    }
}

fn write_entry(xml: &mut String, entry: &RequestEntry) {
    match entry {
        RequestEntry::Read {
            seq,
            bus_address,
            infonumbers,
            sampling_secs,
            service,
        } => {
            let numbers: Vec<String> = infonumbers.iter().map(u16::to_string).collect();
            let _ = write!(
                xml,
                r#"<ird se="{}" ba="{}" in="{}""#,
                escape(seq),
                hex::format_u8(*bus_address),
                numbers.join(" ")
            );
            if let Some(secs) = sampling_secs {
                let _ = write!(xml, r#" is="{secs}""#);
            }
            if let Some(snr) = service {
                let _ = write!(xml, r#" snr="{snr}""#);
            }
            xml.push_str("/>");
        }
        RequestEntry::Write {
            seq,
            bus_address,
            infonumber,
            value,
            service,
        } => {
            let [high, low] = value.to_be_bytes();
            let _ = write!(
                xml,
                r#"<iwr se="{}" ba="{}" in="{}" dl="{}" dh="{}""#,
                escape(seq),
                hex::format_u8(*bus_address),
                infonumber,
                hex::format_u8(low),
                hex::format_u8(high)
            );
            if let Some(snr) = service {
                let _ = write!(xml, r#" snr="{snr}""#);
            }
            xml.push_str("/>");
        }
    }
}

/// State of a bundle or of a single entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryState {
    Ok,
    /// The bus device did not answer in time.
    Timeout,
    Busy,
    Error,
    Other(String),
}

impl EntryState {
    fn from_wire(s: &str) -> Self {
        match s {
            "OK" => Self::Ok,
            "TO" => Self::Timeout,
            "BU" => Self::Busy,
            "ER" => Self::Error,
            other => Self::Other(other.to_owned()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// `irs`: value read.
    Read,
    /// `iac`: write acknowledged.
    WriteAck,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResponseEntry {
    pub kind: EntryKind,
    pub seq: String,
    pub bus_address: u8,
    pub infonumber: u16,
    /// Raw 16-bit value, `dh << 8 | dl`; `None` if the gateway sent no data.
    pub value: Option<u16>,
    pub state: EntryState,
    /// Service number (`snr`) echoed by the gateway.
    pub service: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleResponse {
    pub id: u32,
    pub gateway: String,
    pub state: EntryState,
    pub timestamp: Option<String>,
    pub error_message: Option<String>,
    pub entries: Vec<ResponseEntry>,
}

impl BundleResponse {
    pub fn parse(xml: &str) -> Result<Self, ProtoError> {
        let mut reader = quick_xml::Reader::from_str(xml);
        let mut response: Option<Self> = None;
        let mut open = false;
        loop {
            let (element, is_empty) = match reader.read_event().map_err(malformed)? {
                Event::Start(e) => (e, false),
                Event::Empty(e) => (e, true),
                Event::End(e) if e.name().as_ref() == "tbres" => {
                    open = false;
                    continue;
                }
                Event::Eof => break,
                _ => continue,
            };
            match element.name().as_ref() {
                "tbres" => {
                    if response.is_some() {
                        return Err(ProtoError::Malformed("more than one tbres".into()));
                    }
                    response = Some(Self::from_root(&element)?);
                    open = !is_empty;
                }
                name @ ("irs" | "iac") => {
                    let target = response
                        .as_mut()
                        .filter(|_| open)
                        .ok_or_else(|| ProtoError::Malformed("entry outside tbres".into()))?;
                    let kind = if name == "irs" {
                        EntryKind::Read
                    } else {
                        EntryKind::WriteAck
                    };
                    target.entries.push(parse_entry(kind, &element)?);
                }
                _ => {}
            }
        }
        response.ok_or_else(|| ProtoError::Malformed("no tbres element".into()))
    }

    fn from_root(e: &BytesStart) -> Result<Self, ProtoError> {
        let a = Attributes::read(e)?;
        Ok(Self {
            id: a.number("bn")?,
            gateway: a.required("gw")?.to_owned(),
            state: EntryState::from_wire(a.get("st").unwrap_or_default()),
            timestamp: a.get("ts").filter(|s| !s.is_empty()).map(str::to_owned),
            error_message: a.get("emsg").filter(|s| !s.is_empty()).map(str::to_owned),
            entries: Vec::new(),
        })
    }
}

fn parse_entry(kind: EntryKind, e: &BytesStart) -> Result<ResponseEntry, ProtoError> {
    let a = Attributes::read(e)?;
    let value = match (a.get("dl"), a.get("dh")) {
        (Some(low), Some(high)) => Some(u16::from_be_bytes([
            hex::parse_u8(high)?,
            hex::parse_u8(low)?,
        ])),
        _ => None,
    };
    Ok(ResponseEntry {
        kind,
        seq: a.required("se")?.to_owned(),
        bus_address: hex::parse_u8(a.required("ba")?)?,
        infonumber: a.number("in")?,
        value,
        state: EntryState::from_wire(a.get("st").unwrap_or_default()),
        service: match a.get("snr").filter(|s| !s.is_empty()) {
            Some(_) => Some(a.number("snr")?),
            None => None,
        },
    })
}

fn malformed(e: impl std::fmt::Display) -> ProtoError {
    ProtoError::Malformed(e.to_string())
}

/// Unescaped attributes of one element.
struct Attributes(Vec<(String, String)>);

impl Attributes {
    fn read(e: &BytesStart) -> Result<Self, ProtoError> {
        e.attributes()
            .map(|attr| {
                let attr = attr.map_err(malformed)?;
                let key = attr.key.as_ref().to_owned();
                let value = attr
                    .normalized_value(XmlVersion::Implicit1_0)
                    .map_err(malformed)?
                    .into_owned();
                Ok((key, value))
            })
            .collect::<Result<_, ProtoError>>()
            .map(Self)
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    fn required(&self, key: &str) -> Result<&str, ProtoError> {
        self.get(key)
            .ok_or_else(|| ProtoError::Malformed(format!("missing attribute {key}")))
    }

    fn number<T: std::str::FromStr>(&self, key: &str) -> Result<T, ProtoError> {
        let raw = self.required(key)?;
        raw.parse()
            .map_err(|_| ProtoError::Malformed(format!("attribute {key}={raw:?} is not a number")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_service_numbers() {
        let req = BundleRequest {
            id: 7,
            gateway: "1".into(),
            abort_on_error: false,
            kind: BundleKind::Pull,
            entries: vec![
                RequestEntry::Read {
                    seq: "A;1".into(),
                    bus_address: 0x08,
                    infonumbers: vec![5],
                    sampling_secs: Some(60),
                    service: Some(5023),
                },
                RequestEntry::Write {
                    seq: "A;2".into(),
                    bus_address: 0x03,
                    infonumber: 5,
                    value: 1,
                    service: Some(5024),
                },
            ],
        };
        let xml = req.to_xml().unwrap();
        assert!(
            xml.contains(r#"<ird se="A;1" ba="0x08" in="5" is="60" snr="5023"/>"#),
            "{xml}"
        );
        assert!(
            xml.contains(r#"<iwr se="A;2" ba="0x03" in="5" dl="0x01" dh="0x00" snr="5024"/>"#),
            "{xml}"
        );
    }

    #[test]
    fn parses_service_numbers() {
        let res = BundleResponse::parse(
            r#"<tbres bn="1" gw="1" st="OK"><iac se="A;2" ba="0x3" in="5" st="OK" snr="5024"/><irs se="A;1" ba="0x8" in="5" dl="0x1" dh="0x0" st="OK"/></tbres>"#,
        )
        .unwrap();
        assert_eq!(res.entries[0].service, Some(5024));
        assert_eq!(res.entries[1].service, None);
    }

    #[test]
    fn serializes_push_request_like_the_official_client() {
        let req = BundleRequest {
            id: 1000,
            gateway: "1".into(),
            abort_on_error: true,
            kind: BundleKind::Push,
            entries: vec![
                RequestEntry::Read {
                    seq: "A;17".into(),
                    bus_address: 0x08,
                    infonumbers: vec![3101],
                    sampling_secs: Some(60),
                    service: None,
                },
                RequestEntry::Read {
                    seq: "B;18;19".into(),
                    bus_address: 0x35,
                    infonumbers: vec![4001, 4002],
                    sampling_secs: None,
                    service: None,
                },
            ],
        };
        assert_eq!(
            req.to_xml().unwrap(),
            concat!(
                r#"<?xml version="1.0" encoding="utf-8"?>"#,
                r#"<tbreq bn="1000" gw="1" ae="true" ty="push">"#,
                r#"<ird se="A;17" ba="0x08" in="3101" is="60"/>"#,
                r#"<ird se="B;18;19" ba="0x35" in="4001 4002"/>"#,
                r#"</tbreq>"#
            )
        );
    }

    #[test]
    fn serializes_write_with_low_and_high_byte() {
        let req = BundleRequest {
            id: 100,
            gateway: "1".into(),
            abort_on_error: true,
            kind: BundleKind::Write,
            entries: vec![RequestEntry::Write {
                seq: "A;42".into(),
                bus_address: 0x0C,
                infonumber: 10101,
                value: 0x012C,
                service: None,
            }],
        };
        assert!(
            req.to_xml()
                .unwrap()
                .contains(r#"<iwr se="A;42" ba="0x0C" in="10101" dl="0x2C" dh="0x01"/>"#)
        );
    }

    #[test]
    fn serializes_remove_without_entries() {
        let req = BundleRequest {
            id: 1000,
            gateway: "1".into(),
            abort_on_error: false,
            kind: BundleKind::Remove,
            entries: vec![],
        };
        assert!(
            req.to_xml()
                .unwrap()
                .ends_with(r#"<tbreq bn="1000" gw="1" ae="false" ty="remove"/>"#)
        );
    }

    #[test]
    fn parses_pull_response_with_entry_states() {
        let res = BundleResponse::parse(include_str!("../tests/fixtures/tbres-pull.xml")).unwrap();
        assert_eq!(res.id, 17625);
        assert_eq!(res.gateway, "1");
        assert_eq!(res.state, EntryState::Ok);
        assert_eq!(res.entries.len(), 4);
        assert_eq!(
            res.entries[2],
            ResponseEntry {
                kind: EntryKind::Read,
                seq: "A;22045".into(),
                bus_address: 0x35,
                infonumber: 10185,
                value: Some(0x014A),
                state: EntryState::Ok,
                service: None,
            }
        );
        assert_eq!(res.entries[3].state, EntryState::Timeout);
    }

    #[test]
    fn parses_write_acknowledgements() {
        let res = BundleResponse::parse(
            r#"<tbres bn="100" gw="1" st="OK" ts="" emsg=""><iac se="A;42" ba="0xC" in="10101" dl="0x2C" dh="0x1" st="OK"/></tbres>"#,
        )
        .unwrap();
        assert_eq!(res.entries[0].kind, EntryKind::WriteAck);
        assert_eq!(res.entries[0].value, Some(0x012C));
    }

    #[test]
    fn ignores_entry_types_it_does_not_know_yet() {
        let res = BundleResponse::parse(
            r#"<tbres bn="3" gw="1" st="OK"><ers se="x" ba="0x8" index="0" code="4" start="" stop="" active="true"/></tbres>"#,
        )
        .unwrap();
        assert!(res.entries.is_empty());
    }

    #[test]
    fn entry_without_data_has_no_value_instead_of_zero() {
        let res = BundleResponse::parse(
            r#"<tbres bn="1" gw="1"><irs se="A;1" ba="0x8" in="3101"/></tbres>"#,
        )
        .unwrap();
        assert_eq!(res.entries[0].value, None);
        assert_ne!(res.entries[0].state, EntryState::Ok);
    }

    #[test]
    fn rejects_a_second_bundle_in_one_payload() {
        assert!(
            BundleResponse::parse(r#"<tbres bn="1" gw="1"></tbres><tbres bn="2" gw="1"/>"#)
                .is_err()
        );
    }

    #[test]
    fn rejects_entries_outside_the_bundle() {
        assert!(
            BundleResponse::parse(
                r#"<tbres bn="1" gw="1"/><irs se="A;1" ba="0x8" in="1" dl="0x1" dh="0x0" st="OK"/>"#
            )
            .is_err()
        );
    }

    #[test]
    fn refuses_read_entries_without_infonumbers() {
        let req = BundleRequest {
            id: 1,
            gateway: "1".into(),
            abort_on_error: true,
            kind: BundleKind::Pull,
            entries: vec![RequestEntry::Read {
                seq: "A;1".into(),
                bus_address: 8,
                infonumbers: vec![],
                sampling_secs: None,
                service: None,
            }],
        };
        assert!(req.to_xml().is_err());
    }
}
