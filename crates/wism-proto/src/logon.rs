//! Direct logon (message types 8 and 9).

use quick_xml::escape::escape;
use serde::Deserialize;

use crate::ProtoError;

pub fn request_xml(password: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?><direct-logon-request><password>{}</password></direct-logon-request>"#,
        escape(password)
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogonState {
    Ok,
    /// Gateway is scanning the bus; try again in a few minutes.
    Pending,
    /// Gateway refuses, typically because another client is connected.
    Busy,
    InvalidCredentials,
    Error,
    Other(String),
}

impl LogonState {
    pub fn is_ok(&self) -> bool {
        *self == Self::Ok
    }

    fn from_wire(s: &str) -> Self {
        match s {
            "ok" => Self::Ok,
            "pending" => Self::Pending,
            "busy" => Self::Busy,
            "invalidCredentials" => Self::InvalidCredentials,
            "error" => Self::Error,
            other => Self::Other(other.to_owned()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogonResponse {
    pub state: LogonState,
    pub error_message: Option<String>,
    pub installation_name: Option<String>,
    pub serial_number: Option<String>,
    pub software_version: Option<String>,
    pub hardware_version: Option<String>,
    pub gateway_type: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Wire {
    #[serde(rename = "@state")]
    state: String,
    errormsg: Option<String>,
    installationname: Option<String>,
    serialnumber: Option<String>,
    ism_softwareversion: Option<String>,
    ism_hardwareversion: Option<String>,
    #[serde(rename = "type")]
    gateway_type: Option<String>,
}

pub fn parse_response(xml: &str) -> Result<LogonResponse, ProtoError> {
    let w: Wire = quick_xml::de::from_str(xml)?;
    Ok(LogonResponse {
        state: LogonState::from_wire(&w.state),
        error_message: w.errormsg.filter(|s| !s.is_empty()),
        installation_name: w.installationname,
        serial_number: w.serialnumber,
        software_version: w.ism_softwareversion,
        hardware_version: w.ism_hardwareversion,
        gateway_type: w.gateway_type,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_request_and_escapes_the_password() {
        assert_eq!(
            request_xml("a<b&c"),
            r#"<?xml version="1.0" encoding="utf-8"?><direct-logon-request><password>a&lt;b&amp;c</password></direct-logon-request>"#
        );
    }

    #[test]
    fn parses_successful_response() {
        let r = parse_response(include_str!("../tests/fixtures/logon-response-ok.xml")).unwrap();
        assert_eq!(r.state, LogonState::Ok);
        assert_eq!(r.installation_name.as_deref(), Some("Wolf Link"));
        assert_eq!(r.serial_number.as_deref(), Some("001122334455"));
        assert_eq!(r.software_version.as_deref(), Some("4.50"));
        assert_eq!(r.hardware_version.as_deref(), Some("linkr-0"));
        assert_eq!(r.gateway_type.as_deref(), Some("Link"));
    }

    #[test]
    fn parses_refusals_with_error_message() {
        let r = parse_response(
            r#"<direct-logon-response state="busy"><errormsg>in use</errormsg></direct-logon-response>"#,
        )
        .unwrap();
        assert_eq!(r.state, LogonState::Busy);
        assert_eq!(r.error_message.as_deref(), Some("in use"));
        assert!(!r.state.is_ok());
    }

    #[test]
    fn unknown_state_is_kept_not_rejected() {
        let r = parse_response(r#"<direct-logon-response state="weird"/>"#).unwrap();
        assert_eq!(r.state, LogonState::Other("weird".into()));
    }
}
