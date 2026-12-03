//! Keep-alive (message type 15): a 2-byte big-endian counter, no XML.

use crate::{frame::Frame, message_type::MessageType};

pub fn frame(counter: u16) -> Frame {
    Frame {
        msg_type: MessageType::KeepAlive.into(),
        payload: counter.to_be_bytes().to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_counter_big_endian() {
        let f = frame(0x0102);
        assert_eq!(f.msg_type, 15);
        assert_eq!(f.payload, vec![0x01, 0x02]);
    }
}
