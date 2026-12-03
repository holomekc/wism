//! Message type carried in the frame header.

/// Message types of the ISM7 interface. Only the ones a LAN client uses are named;
/// the numbering follows the official client (`EnXmlInterfaceType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MessageType {
    SystemConfigRequest,
    SystemConfigResponse,
    BundleRequest,
    BundleResponse,
    IsmConfigRequest,
    IsmConfigResponse,
    LogonRequest,
    LogonResponse,
    KeepAlive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("unknown message type {0}")]
pub struct UnknownMessageType(pub u16);

impl TryFrom<u16> for MessageType {
    type Error = UnknownMessageType;

    fn try_from(code: u16) -> Result<Self, Self::Error> {
        Ok(match code {
            2 => Self::SystemConfigRequest,
            3 => Self::SystemConfigResponse,
            4 => Self::BundleRequest,
            5 => Self::BundleResponse,
            6 => Self::IsmConfigRequest,
            7 => Self::IsmConfigResponse,
            8 => Self::LogonRequest,
            9 => Self::LogonResponse,
            15 => Self::KeepAlive,
            other => return Err(UnknownMessageType(other)),
        })
    }
}

impl From<MessageType> for u16 {
    fn from(ty: MessageType) -> Self {
        match ty {
            MessageType::SystemConfigRequest => 2,
            MessageType::SystemConfigResponse => 3,
            MessageType::BundleRequest => 4,
            MessageType::BundleResponse => 5,
            MessageType::IsmConfigRequest => 6,
            MessageType::IsmConfigResponse => 7,
            MessageType::LogonRequest => 8,
            MessageType::LogonResponse => 9,
            MessageType::KeepAlive => 15,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_known_codes_both_ways() {
        for (code, ty) in [
            (2, MessageType::SystemConfigRequest),
            (3, MessageType::SystemConfigResponse),
            (4, MessageType::BundleRequest),
            (5, MessageType::BundleResponse),
            (6, MessageType::IsmConfigRequest),
            (7, MessageType::IsmConfigResponse),
            (8, MessageType::LogonRequest),
            (9, MessageType::LogonResponse),
            (15, MessageType::KeepAlive),
        ] {
            assert_eq!(MessageType::try_from(code), Ok(ty));
            assert_eq!(u16::from(ty), code);
        }
    }

    #[test]
    fn rejects_unknown_codes() {
        assert_eq!(MessageType::try_from(99), Err(UnknownMessageType(99)));
    }
}
