use bytes::{Buf, BufMut, Bytes, BytesMut};

use crate::error::{Error, Result};
use crate::frame::{Frame, FRAME_HEADER_LEN};

const GRPC_MESSAGE_HEADER_LEN: usize = 5;

/// Leave room for both headers in four default 16 KiB HTTP/2 DATA frames.
/// Shaping and throttling retain their original scheduling granularity.
pub fn tcp_read_size(max_frame_size: usize, paced: bool) -> usize {
    let limit = if paced {
        16 * 1024
    } else {
        64 * 1024 - FRAME_HEADER_LEN - GRPC_MESSAGE_HEADER_LEN
    };
    max_frame_size.min(limit)
}

// Include the nine-byte HTTP/2 header in a 16 KiB TLS record. Otherwise
// each full DATA frame at the default peer limit can spill a few bytes
// into a second record. Preserve one target read for four frames.
pub const H2_RESPONSE_PART: usize = 16 * 1024 - 9;
pub const H2_RESPONSE_READ: usize =
    4 * H2_RESPONSE_PART - FRAME_HEADER_LEN - GRPC_MESSAGE_HEADER_LEN;

pub fn encode_grpc_message(message: Bytes) -> Bytes {
    let mut out = BytesMut::with_capacity(GRPC_MESSAGE_HEADER_LEN + message.len());
    out.put_u8(0);
    out.put_u32(message.len() as u32);
    out.extend_from_slice(&message);
    out.freeze()
}

pub fn encode_grpc_frame(frame: Frame, max_frame_size: usize) -> Result<Bytes> {
    let len = frame.encoded_len(max_frame_size)?;
    let mut out = BytesMut::with_capacity(GRPC_MESSAGE_HEADER_LEN + len);
    out.put_u8(0);
    out.put_u32(len as u32);
    frame.encode_into(&mut out);
    Ok(out.freeze())
}

/// Reserve both headers, then read directly into the final HTTP/2 payload.
/// The caller retains the scratch buffer if a competing select! branch wins.
/// The returned count excludes headers and is zero only for a TCP FIN.
#[cfg(feature = "h2-io")]
pub async fn read_tcp_message<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut R,
    scratch: &mut BytesMut,
    flow_id: u64,
    limit: usize,
) -> Result<(Bytes, usize)> {
    use crate::frame::FrameType;
    use tokio::io::AsyncReadExt;
    const PREFIX: usize = GRPC_MESSAGE_HEADER_LEN + FRAME_HEADER_LEN;
    if limit == 0 || limit > 64 * 1024 {
        return Err(Error::MalformedFrame("invalid TCP read limit"));
    }
    scratch.clear();
    scratch.reserve(PREFIX + limit);
    scratch.resize(PREFIX, 0);
    let n = reader.read_buf(&mut (&mut *scratch).limit(limit)).await?;
    let kind = if n == 0 {
        FrameType::TcpFin
    } else {
        FrameType::TcpData
    };
    let mut header = &mut scratch[..PREFIX];
    header.put_u8(0);
    header.put_u32((FRAME_HEADER_LEN + n) as u32);
    Frame::put_header(&mut header, kind, 0, flow_id, n);
    Ok((std::mem::take(scratch).freeze(), n))
}

pub fn decode_grpc_frame_from(buf: &mut BytesMut, max_frame_size: usize) -> Result<Option<Frame>> {
    if buf.len() < GRPC_MESSAGE_HEADER_LEN {
        return Ok(None);
    }
    if buf[0] != 0 {
        return Err(Error::MalformedFrame(
            "compressed grpc messages are unsupported",
        ));
    }

    let message_len = u32::from_be_bytes([buf[1], buf[2], buf[3], buf[4]]) as usize;
    let max_message_len = FRAME_HEADER_LEN + max_frame_size;
    if message_len > max_message_len {
        return Err(Error::FrameTooLarge {
            length: message_len,
            max: max_message_len,
        });
    }
    if buf.len() < GRPC_MESSAGE_HEADER_LEN + message_len {
        return Ok(None);
    }

    buf.advance(GRPC_MESSAGE_HEADER_LEN);
    let mut message = buf.split_to(message_len);
    let frame = Frame::decode_from(&mut message, max_frame_size)?.ok_or(Error::MalformedFrame(
        "grpc message did not contain a complete frame",
    ))?;
    if !message.is_empty() {
        return Err(Error::MalformedFrame(
            "grpc message contained trailing bytes",
        ));
    }
    Ok(Some(frame))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::FrameType;

    #[test]
    fn response_read_fits_four_parts_including_both_headers() {
        let n = H2_RESPONSE_READ;
        let frame = Frame::new(FrameType::TcpData, 0, 1, vec![3; n]);
        let wire = encode_grpc_frame(frame, 65_536).unwrap();
        assert_eq!(wire.len(), 4 * H2_RESPONSE_PART);
        assert_eq!(H2_RESPONSE_PART + 9, 16 * 1024);
    }

    #[test]
    fn combined_encoding_preserves_wire_bytes_and_payload_limit() {
        let limit = tcp_read_size(65_536, false);
        assert_eq!(tcp_read_size(65_536, true), 16 * 1024);
        assert_eq!(tcp_read_size(4096, false), 4096);
        for n in [0, 1, 16 * 1024, limit] {
            let frame = Frame::new(FrameType::TcpData, 1, 0x1122_3344, vec![0x56; n]);
            let previous = encode_grpc_message(frame.encode(limit).unwrap());
            let encoded = encode_grpc_frame(frame, limit).unwrap();
            assert_eq!(encoded, previous);
            if n == limit {
                assert_eq!(encoded.len(), 64 * 1024);
            }
        }
        let large = Frame::new(FrameType::TcpData, 0, 2, vec![0; limit + 1]);
        assert!(matches!(
            encode_grpc_frame(large, limit),
            Err(Error::FrameTooLarge { .. })
        ));
    }

    #[cfg(feature = "h2-io")]
    #[tokio::test]
    async fn direct_tcp_reads_match_the_codec_and_obey_smaller_limits() {
        let mut buf = BytesMut::with_capacity(128 * 1024);
        for limit in [1, 100, 16 * 1024, tcp_read_size(65_536, false)] {
            let source = vec![17; limit + 1];
            let mut reader = &source[..];
            for expected in [limit, 1, 0] {
                let (encoded, n) = read_tcp_message(&mut reader, &mut buf, 93, limit)
                    .await
                    .unwrap();
                assert_eq!(n, expected);
                let kind = if n == 0 {
                    FrameType::TcpFin
                } else {
                    FrameType::TcpData
                };
                let frame = Frame::new(kind, 0, 93, vec![17; n]);
                assert_eq!(encoded, encode_grpc_frame(frame, limit).unwrap());
            }
        }
    }

    #[test]
    fn grpc_frame_roundtrip() {
        let original = Frame::new(FrameType::Ping, 0, 7, Bytes::from_static(b"hello"));
        let encoded = encode_grpc_frame(original.clone(), 65_536).unwrap();
        assert_eq!(encoded[0], 0);

        let mut buf = BytesMut::from(encoded.as_ref());
        let decoded = decode_grpc_frame_from(&mut buf, 65_536).unwrap().unwrap();
        assert_eq!(decoded, original);
        assert!(buf.is_empty());
    }

    #[test]
    fn grpc_frame_waits_for_complete_message() {
        let original = Frame::new(FrameType::Ping, 0, 7, Bytes::from_static(b"hello"));
        let encoded = encode_grpc_frame(original, 65_536).unwrap();
        let mut buf = BytesMut::from(&encoded[..encoded.len() - 1]);
        assert!(decode_grpc_frame_from(&mut buf, 65_536).unwrap().is_none());
    }

    #[test]
    fn grpc_frame_rejects_compressed_messages() {
        let original = Frame::new(FrameType::Ping, 0, 7, Bytes::from_static(b"hello"));
        let encoded = encode_grpc_frame(original, 65_536).unwrap();
        let mut encoded = BytesMut::from(encoded.as_ref());
        encoded[0] = 1;
        assert!(matches!(
            decode_grpc_frame_from(&mut encoded, 65_536),
            Err(Error::MalformedFrame(_))
        ));
    }
}
