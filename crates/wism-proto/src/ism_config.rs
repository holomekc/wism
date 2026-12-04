//! ISM configuration: the gateway's own network settings (message types 6 and 7).
//!
//! The official client reads it only on request; wism reads it when the logon answer has no
//! serial number, for the LAN MAC address that tells gateways apart.

use serde::Deserialize;

use crate::ProtoError;

pub fn request_xml(session_id: u32) -> String {
    format!(r#"<?xml version="1.0" encoding="utf-8"?><ism-config-request sid="{session_id}"/>"#)
}

/// The parts of `<ism-config-response>` wism uses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IsmConfig {
    /// `mac-address-lan`; empty is `None`.
    pub mac_address_lan: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Wire {
    mac_address_lan: Option<String>,
}

pub fn parse_response(xml: &str) -> Result<IsmConfig, ProtoError> {
    let w: Wire = quick_xml::de::from_str(xml)?;
    Ok(IsmConfig {
        mac_address_lan: w
            .mac_address_lan
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_request() {
        assert_eq!(
            request_xml(1),
            r#"<?xml version="1.0" encoding="utf-8"?><ism-config-request sid="1"/>"#
        );
    }

    #[test]
    fn reads_the_lan_mac_address() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<ism-config-response sid="1" seq="1">
  <installationname>Wolf Link</installationname>
  <dhcp-active>true</dhcp-active>
  <ip-address>192.0.2.10</ip-address>
  <ism-serialnumber>…</ism-serialnumber>
  <mac-address-lan>02:00:00:00:00:01</mac-address-lan>
  <mac-address-wlan>02:00:00:00:00:02</mac-address-wlan>
</ism-config-response>"#;
        let config = parse_response(xml).unwrap();
        assert_eq!(config.mac_address_lan.as_deref(), Some("02:00:00:00:00:01"));
    }

    #[test]
    fn a_missing_or_empty_mac_address_is_none() {
        for xml in [
            r#"<ism-config-response sid="1"/>"#,
            r#"<ism-config-response sid="1"><mac-address-lan> </mac-address-lan></ism-config-response>"#,
        ] {
            assert_eq!(parse_response(xml).unwrap().mac_address_lan, None);
        }
    }
}
