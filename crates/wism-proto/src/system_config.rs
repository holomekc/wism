//! System configuration: the devices the gateway sees on the bus (message types 2 and 3).

use serde::Deserialize;

use crate::{ProtoError, hex};

pub fn request_xml(session_id: u32) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?><read-systemconfig-request sid="{session_id}"/>"#
    )
}

/// An eBus device as reported by the gateway.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BusDevice {
    pub bus_address: u8,
    pub software_version: u8,
    pub software_revision: u8,
    pub config: u16,
    /// WRS device id (`did`).
    pub device_id: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModbusDevice {
    pub bus_address: u8,
    pub software_version: u8,
    pub device_type: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatewayInfo {
    pub gateway_type: Option<String>,
    pub software_version: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemConfig {
    pub gateway: Option<GatewayInfo>,
    pub bus_type: Option<String>,
    pub bus_devices: Vec<BusDevice>,
    pub modbus_devices: Vec<ModbusDevice>,
}

#[derive(Deserialize)]
struct Wire {
    gateway: Option<WireGateway>,
    busconfig: Option<WireBusConfig>,
    modbusconfig: Option<WireModbusConfig>,
}

#[derive(Deserialize)]
struct WireGateway {
    #[serde(rename = "@type")]
    gateway_type: Option<String>,
    #[serde(rename = "@softwareVersion")]
    software_version: Option<u32>,
}

#[derive(Deserialize)]
struct WireBusConfig {
    #[serde(rename = "@type")]
    bus_type: Option<String>,
    #[serde(rename = "busDevices", default)]
    devices: WireBusDevices,
}

#[derive(Deserialize, Default)]
struct WireBusDevices {
    #[serde(rename = "busDevice", default)]
    items: Vec<WireBusDevice>,
}

#[derive(Deserialize)]
struct WireBusDevice {
    #[serde(rename = "@ba")]
    ba: String,
    #[serde(rename = "@sv")]
    sv: String,
    #[serde(rename = "@sr")]
    sr: String,
    #[serde(rename = "@cfg")]
    cfg: String,
    #[serde(rename = "@did")]
    did: String,
}

#[derive(Deserialize)]
struct WireModbusConfig {
    #[serde(rename = "busDevices", default)]
    devices: WireModbusDevices,
}

/// Element name of modbus entries follows the official serializer defaults (not yet seen live).
#[derive(Deserialize, Default)]
struct WireModbusDevices {
    #[serde(rename = "modBusDevice", default)]
    items: Vec<WireModbusDevice>,
}

#[derive(Deserialize)]
struct WireModbusDevice {
    #[serde(rename = "@ba")]
    ba: String,
    #[serde(rename = "@sv")]
    sv: String,
    #[serde(rename = "@ty")]
    ty: String,
}

pub fn parse_response(xml: &str) -> Result<SystemConfig, ProtoError> {
    let w: Wire = quick_xml::de::from_str(xml)?;
    let (bus_type, bus_items) = match w.busconfig {
        Some(b) => (b.bus_type, b.devices.items),
        None => (None, Vec::new()),
    };
    let bus_devices = bus_items
        .iter()
        .map(|d| {
            Ok(BusDevice {
                bus_address: hex::parse_u8(&d.ba)?,
                software_version: hex::parse_u8(&d.sv)?,
                software_revision: hex::parse_u8(&d.sr)?,
                config: hex::parse_u16(&d.cfg)?,
                device_id: hex::parse_u8(&d.did)?,
            })
        })
        .collect::<Result<_, ProtoError>>()?;
    let modbus_devices = w
        .modbusconfig
        .map(|m| m.devices.items)
        .unwrap_or_default()
        .iter()
        .map(|d| {
            Ok(ModbusDevice {
                bus_address: hex::parse_u8(&d.ba)?,
                software_version: hex::parse_u8(&d.sv)?,
                device_type: hex::parse_u8(&d.ty)?,
            })
        })
        .collect::<Result<_, ProtoError>>()?;
    Ok(SystemConfig {
        gateway: w.gateway.map(|g| GatewayInfo {
            gateway_type: g.gateway_type,
            software_version: g.software_version,
        }),
        bus_type,
        bus_devices,
        modbus_devices,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_request() {
        assert_eq!(
            request_xml(1),
            r#"<?xml version="1.0" encoding="utf-8"?><read-systemconfig-request sid="1"/>"#
        );
    }

    #[test]
    fn parses_bus_devices_and_gateway() {
        let c =
            parse_response(include_str!("../tests/fixtures/systemconfig-response.xml")).unwrap();
        assert_eq!(c.bus_type.as_deref(), Some("ebus"));
        assert_eq!(
            c.bus_devices,
            vec![
                BusDevice {
                    bus_address: 0x08,
                    software_version: 0x70,
                    software_revision: 0x01,
                    config: 0x405A,
                    device_id: 0x21
                },
                BusDevice {
                    bus_address: 0x35,
                    software_version: 0x02,
                    software_revision: 0x04,
                    config: 0xC000,
                    device_id: 0x20
                },
                BusDevice {
                    bus_address: 0x51,
                    software_version: 0x02,
                    software_revision: 0x08,
                    config: 0x0010,
                    device_id: 0x14
                },
            ]
        );
        assert!(c.modbus_devices.is_empty());
        let gw = c.gateway.unwrap();
        assert_eq!(gw.gateway_type.as_deref(), Some("Link"));
        assert_eq!(gw.software_version, Some(450));
    }

    #[test]
    fn parses_modbus_devices() {
        let c = parse_response(
            r#"<read-systemconfig-response sid="1"><busconfig type="ebus"><busDevices/></busconfig>
               <modbusconfig><busDevices><modBusDevice ba="0x1" sv="0x3" ty="0x7"/></busDevices></modbusconfig>
               </read-systemconfig-response>"#,
        )
        .unwrap();
        assert_eq!(
            c.modbus_devices,
            vec![ModbusDevice {
                bus_address: 1,
                software_version: 3,
                device_type: 7
            }]
        );
    }
}
