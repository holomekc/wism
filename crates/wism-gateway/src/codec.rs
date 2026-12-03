//! `tokio_util` codec over the ISM7 frame format.

use bytes::BytesMut;
use tokio_util::codec::{Decoder, Encoder};
pub use wism_proto::frame::Frame;
use wism_proto::frame::{self, FrameError};

#[derive(Debug, Default, Clone, Copy)]
pub struct FrameCodec;

#[derive(Debug, thiserror::Error)]
pub enum CodecError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Frame(#[from] FrameError),
}

impl Decoder for FrameCodec {
    type Item = Frame;
    type Error = CodecError;

    fn decode(&mut self, src: &mut BytesMut) -> Result<Option<Frame>, CodecError> {
        Ok(frame::decode(src)?)
    }
}

impl Encoder<Frame> for FrameCodec {
    type Error = CodecError;

    fn encode(&mut self, item: Frame, dst: &mut BytesMut) -> Result<(), CodecError> {
        Ok(frame::encode(&item, dst)?)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use futures::{SinkExt, StreamExt};
    use tokio_util::codec::Framed;

    #[tokio::test]
    async fn frames_round_trip_over_a_stream() {
        let (a, b) = tokio::io::duplex(64);
        let mut left = Framed::new(a, FrameCodec);
        let mut right = Framed::new(b, FrameCodec);
        left.send(Frame {
            msg_type: 8,
            payload: b"<x/>".to_vec(),
        })
        .await
        .unwrap();
        assert_eq!(
            right.next().await.unwrap().unwrap(),
            Frame {
                msg_type: 8,
                payload: b"<x/>".to_vec()
            }
        );
    }
}
