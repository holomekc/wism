//! ISM7 frame codec: `[u32 BE payload length][u16 BE message type][payload]`.

use bytes::{Buf, BufMut, BytesMut};

/// Header size: 4 bytes length + 2 bytes message type.
pub const HEADER_LEN: usize = 6;

/// Upper bound for a single payload. Real ISM7 payloads are XML documents of a few hundred
/// kilobytes at most; anything beyond this means we lost frame sync.
pub const MAX_PAYLOAD_LEN: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub msg_type: u16,
    pub payload: Vec<u8>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum FrameError {
    #[error("frame payload of {0} bytes exceeds the limit")]
    TooLarge(usize),
}

pub fn encode(frame: &Frame, out: &mut BytesMut) -> Result<(), FrameError> {
    let len = frame.payload.len();
    if len > MAX_PAYLOAD_LEN {
        return Err(FrameError::TooLarge(len));
    }
    let len32 = u32::try_from(len).map_err(|_| FrameError::TooLarge(len))?;
    out.reserve(HEADER_LEN + len);
    out.put_u32(len32);
    out.put_u16(frame.msg_type);
    out.put_slice(&frame.payload);
    Ok(())
}

/// Takes one complete frame off the front of `buf`; returns `Ok(None)` while incomplete.
///
/// An error means the stream is out of sync and cannot be recovered: the caller must drop
/// the connection (the official client does the same).
pub fn decode(buf: &mut BytesMut) -> Result<Option<Frame>, FrameError> {
    if buf.len() < HEADER_LEN {
        return Ok(None);
    }
    let len = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
    if len > MAX_PAYLOAD_LEN {
        return Err(FrameError::TooLarge(len));
    }
    if buf.len() < HEADER_LEN + len {
        return Ok(None);
    }
    buf.advance(4);
    let msg_type = buf.get_u16();
    let payload = buf.split_to(len).to_vec();
    Ok(Some(Frame { msg_type, payload }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::BytesMut;

    #[test]
    fn encodes_length_type_and_payload() {
        let mut out = BytesMut::new();
        encode(
            &Frame {
                msg_type: 0x0001,
                payload: b"<a/>".to_vec(),
            },
            &mut out,
        )
        .unwrap();
        assert_eq!(&out[..], &[0, 0, 0, 4, 0, 1, b'<', b'a', b'/', b'>']);
    }

    #[test]
    fn decodes_nothing_until_frame_is_complete() {
        let mut buf = BytesMut::from(&[0u8, 0, 0, 4, 0, 1, b'<', b'a'][..]);
        assert_eq!(decode(&mut buf).unwrap(), None);
        assert_eq!(buf.len(), 8, "partial input must stay buffered");
    }

    #[test]
    fn decodes_header_split_across_reads() {
        let mut buf = BytesMut::from(&[0u8, 0][..]);
        assert_eq!(decode(&mut buf).unwrap(), None);
        buf.extend_from_slice(&[0, 0, 0, 7]);
        assert_eq!(
            decode(&mut buf).unwrap(),
            Some(Frame {
                msg_type: 7,
                payload: vec![]
            })
        );
        assert!(buf.is_empty());
    }

    #[test]
    fn decodes_two_frames_from_one_read() {
        let mut buf = BytesMut::new();
        encode(
            &Frame {
                msg_type: 2,
                payload: b"x".to_vec(),
            },
            &mut buf,
        )
        .unwrap();
        encode(
            &Frame {
                msg_type: 3,
                payload: b"yz".to_vec(),
            },
            &mut buf,
        )
        .unwrap();
        assert_eq!(
            decode(&mut buf).unwrap(),
            Some(Frame {
                msg_type: 2,
                payload: b"x".to_vec()
            })
        );
        assert_eq!(
            decode(&mut buf).unwrap(),
            Some(Frame {
                msg_type: 3,
                payload: b"yz".to_vec()
            })
        );
        assert_eq!(decode(&mut buf).unwrap(), None);
    }

    #[test]
    fn rejects_absurd_length_instead_of_buffering_forever() {
        let mut buf = BytesMut::from(&[0xFFu8, 0xFF, 0xFF, 0xFF, 0, 1][..]);
        assert!(matches!(decode(&mut buf), Err(FrameError::TooLarge(_))));
    }

    #[test]
    fn refuses_to_encode_oversized_payloads() {
        let mut out = BytesMut::new();
        let frame = Frame {
            msg_type: 4,
            payload: vec![0; MAX_PAYLOAD_LEN + 1],
        };
        assert!(matches!(
            encode(&frame, &mut out),
            Err(FrameError::TooLarge(_))
        ));
        assert!(out.is_empty());
    }
}
