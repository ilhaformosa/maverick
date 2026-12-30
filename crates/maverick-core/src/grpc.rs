use bytes::{Buf, BufMut, Bytes, BytesMut};

use crate::error::{Error, Result};
use crate::frame::{Frame, FRAME_HEADER_LEN};

const GRPC_MESSAGE_HEADER_LEN: usize = 5;

#[cfg(feature = "h2-io")]
#[path = "read_probe.rs"]
mod read_probe;
#[cfg(feature = "h2-io")]
pub use read_probe::ReadProbe;

// This manual H2 study puts process-local monotonic durations on a common
// relative scale. The wall clock is sampled only at the two boundaries.
// Never emit an absolute time, an address, a credential or payload bytes.
#[derive(Clone, Copy)]
pub struct StudyClock {
    anchor: std::time::Instant,
    offset: u64,
    origin: u64,
    error: u64,
}

impl StudyClock {
    fn wall() -> Option<u64> {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_nanos()
            .try_into()
            .ok()
    }

    pub fn origin() -> Option<u64> {
        Self::wall()
    }

    pub fn from_env() -> Option<Self> {
        Self::at(std::env::var("MAVERICK_H2_CLOCK_NS").ok()?.parse().ok()?)
    }

    pub fn at(origin: u64) -> Option<Self> {
        let before = std::time::Instant::now();
        let offset = Self::wall()?.checked_sub(origin)?;
        let anchor = std::time::Instant::now();
        if offset > 60_000_000_000 {
            return None;
        }
        let error = anchor.duration_since(before).as_nanos().try_into().ok()?;
        Some(Self {
            anchor,
            offset,
            origin,
            error,
        })
    }

    pub fn now(&self) -> u64 {
        self.offset + self.anchor.elapsed().as_nanos() as u64
    }

    // Uncertainty includes both clock-read brackets. Retain wall-clock
    // disagreement apart from that estimate, without adjusting an event.
    pub fn finish(&self) -> [u64; 4] {
        let end = self.now();
        let wall = Self::wall().and_then(|stamp| stamp.checked_sub(self.origin));
        let bracket = self.now() - end;
        [
            self.offset,
            end,
            self.error + bracket,
            wall.map_or(u64::MAX, |stamp| stamp.abs_diff(end)),
        ]
    }
}

#[test]
fn h2_clock_retains_relative_times_and_rejects_an_invalid_origin() {
    assert!(StudyClock::at(u64::MAX).is_none());
    assert!(StudyClock::at(0).is_none());
    let origin = StudyClock::origin().unwrap();
    let clock = StudyClock::at(origin).unwrap();
    let sample = clock.now();
    let [start, end, _, _] = clock.finish();
    assert!(start <= sample && sample <= end);
}

/// The DATA payload must fit both the TCP read and its two wire headers.
/// This affects HTTP/2 receive framing only. Maverick payload limits remain
/// independently checked before encoding and after reassembly.
pub const H2_TCP_MESSAGE: usize = 64 * 1024 + FRAME_HEADER_LEN + GRPC_MESSAGE_HEADER_LEN;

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

// With the usual peer limits an upload fits in one DATA frame. A browser
// response needs four. Count each nine-byte header in the 64 KiB write.
pub const H2_REQUEST_MESSAGE: usize = 64 * 1024 - 9;
pub const H2_REQUEST_READ: usize = H2_REQUEST_MESSAGE - FRAME_HEADER_LEN - GRPC_MESSAGE_HEADER_LEN;
pub const H2_RESPONSE_PART: usize = 16 * 1024 - 9;
pub const H2_RESPONSE_MESSAGE: usize = 4 * H2_RESPONSE_PART;
pub const H2_RESPONSE_READ: usize =
    H2_RESPONSE_MESSAGE - FRAME_HEADER_LEN - GRPC_MESSAGE_HEADER_LEN;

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
    read_tcp_block(reader, scratch, flow_id, limit, limit).await
}

/// Prefer an aligned DATA message on a ready socket. After waiting, take
/// a whole application write when the previous block has been released.
#[cfg(feature = "h2-io")]
pub async fn read_tcp_block<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut R,
    scratch: &mut BytesMut,
    flow_id: u64,
    first: usize,
    limit: usize,
) -> Result<(Bytes, usize)> {
    use crate::frame::FrameType;
    use std::future::{poll_fn, Future};
    use std::pin::pin;
    use tokio::io::AsyncReadExt;
    const PREFIX: usize = GRPC_MESSAGE_HEADER_LEN + FRAME_HEADER_LEN;
    if first == 0 || first > limit || limit > 64 * 1024 {
        return Err(Error::MalformedFrame("invalid TCP read limit"));
    }
    // A small write after waiting for input is often followed by more
    // small writes. Keep the spare capacity for those reads. Leave the
    // immediate bulk path and fixed-size reads on their original limits.
    const SMALL: usize = 16 * 1024;
    let share = first < limit && first >= SMALL;
    scratch.clear();
    if !share || scratch.capacity() < PREFIX + SMALL {
        scratch.reserve(PREFIX + limit);
    }
    scratch.resize(PREFIX, 0);
    let mut waited = false;
    let n = poll_fn(|cx| {
        let mut cap = if waited { limit } else { first };
        // H2 can release the previous slice while we wait. Until then
        // only the unused tail is writable. The prefix is already present.
        if !scratch.try_reclaim(limit) {
            cap = cap.min(scratch.capacity() - PREFIX);
        }
        let mut dst = (&mut *scratch).limit(cap);
        let result = pin!(reader.read_buf(&mut dst)).poll(cx);
        waited |= result.is_pending();
        result
    })
    .await?;
    let kind = if n == 0 {
        FrameType::TcpFin
    } else {
        FrameType::TcpData
    };
    let mut header = &mut scratch[..PREFIX];
    header.put_u8(0);
    header.put_u32((FRAME_HEADER_LEN + n) as u32);
    Frame::put_header(&mut header, kind, 0, flow_id, n);
    // The tail of a 64 KiB write can be just a few bytes. Let it own
    // a small allocation and reuse the large read buffer on the next poll.
    let wire = if n < 1024 {
        Bytes::copy_from_slice(scratch)
    } else if n <= SMALL && share && waited {
        scratch.split().freeze()
    } else {
        std::mem::take(scratch).freeze()
    };
    Ok((wire, n))
}

fn message_size(buf: &[u8], max_frame_size: usize) -> Result<Option<usize>> {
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
    Ok(Some(GRPC_MESSAGE_HEADER_LEN + message_len))
}

fn decode_message(mut wire: Bytes, max_frame_size: usize) -> Result<Frame> {
    wire.advance(GRPC_MESSAGE_HEADER_LEN);
    let frame = Frame::decode_contiguous(&mut wire, max_frame_size)?.ok_or(
        Error::MalformedFrame("grpc message did not contain a complete frame"),
    )?;
    if !wire.is_empty() {
        return Err(Error::MalformedFrame(
            "grpc message contained trailing bytes",
        ));
    }
    Ok(frame)
}

pub fn decode_grpc_frame_from(buf: &mut BytesMut, max_frame_size: usize) -> Result<Option<Frame>> {
    let Some(n) = message_size(buf, max_frame_size)? else {
        return Ok(None);
    };
    if buf.len() < n {
        return Ok(None);
    }
    decode_message(buf.split_to(n).freeze(), max_frame_size).map(Some)
}

/// Accept one H2 DATA payload. Keep a complete message in its original storage.
/// Fragmented or coalesced messages use the regular incremental decoder.
pub fn receive_grpc_data(
    buf: &mut BytesMut,
    data: Bytes,
    max_frame_size: usize,
) -> Result<Option<Frame>> {
    if buf.is_empty() {
        if let Some(n) = message_size(&data, max_frame_size)? {
            if n == data.len() {
                return decode_message(data, max_frame_size).map(Some);
            }
            // A full ordinary response spans four DATA frames. Avoid
            // repeatedly growing the buffer on the second and third part.
            if data.len() >= H2_RESPONSE_PART && data.len() < n {
                buf.reserve(n.min(H2_TCP_MESSAGE));
            }
        }
    }
    buf.extend_from_slice(&data);
    decode_grpc_frame_from(buf, max_frame_size)
}

/// Combine at most four complete messages when the local socket supports
/// writev. Never wait for a future frame or write through a control message.
#[cfg(feature = "h2-io")]
pub struct TcpWriteBatch<const N: usize = 4> {
    parts: [Bytes; N],
    count: usize,
}

#[cfg(feature = "h2-io")]
impl TcpWriteBatch {
    pub fn single(payload: Bytes) -> Self {
        Self {
            parts: [payload, Bytes::new(), Bytes::new(), Bytes::new()],
            count: 1,
        }
    }

    pub fn collect<E>(
        first: Frame,
        combine: bool,
        mut ready: impl FnMut() -> Option<std::result::Result<Option<Frame>, E>>,
        deferred: &mut Option<std::result::Result<Option<Frame>, E>>,
    ) -> Self {
        use crate::frame::FrameType;
        let mut parts = [const { Bytes::new() }; 4];
        parts[0] = first.payload;
        let mut count = 1;
        if combine && (16 * 1024..=64 * 1024).contains(&parts[0].len()) {
            while count < parts.len() {
                let Some(next) = ready() else { break };
                match next {
                    Ok(Some(frame))
                        if frame.frame_type == FrameType::TcpData
                            && frame.flow_id == first.flow_id
                            && (1..=64 * 1024).contains(&frame.payload.len()) =>
                    {
                        parts[count] = frame.payload;
                        count += 1;
                    }
                    other => {
                        *deferred = Some(other);
                        break;
                    }
                }
            }
        }
        Self { parts, count }
    }
}

#[cfg(feature = "h2-io")]
impl<const N: usize> TcpWriteBatch<N> {
    pub fn payload_bytes(&self) -> usize {
        self.parts[..self.count].iter().map(Bytes::len).sum()
    }

    pub async fn write_all(
        &self,
        writer: &mut (impl tokio::io::AsyncWrite + Unpin),
        idle: std::time::Duration,
        timeout_message: &'static str,
        activity: Option<&crate::relay_activity::RelayActivity>,
    ) -> std::io::Result<()> {
        use std::io::{Error, ErrorKind, IoSlice};
        use tokio::io::AsyncWriteExt;
        if self.parts[0].is_empty() {
            return Ok(());
        }
        let mut slices = self.parts.each_ref().map(|p| IoSlice::new(p));
        let mut remaining = &mut slices[..self.count];
        while !remaining.is_empty() {
            let n = tokio::time::timeout(idle, async {
                if remaining.len() == 1 {
                    writer.write(&remaining[0]).await
                } else {
                    writer.write_vectored(remaining).await
                }
            })
            .await
            .map_err(|_| Error::new(ErrorKind::TimedOut, timeout_message))??;
            if n == 0 {
                return Err(ErrorKind::WriteZero.into());
            }
            IoSlice::advance_slices(&mut remaining, n);
            if let Some(activity) = activity {
                activity.mark();
            }
        }
        Ok(())
    }
}

// A normal response can span four HTTP/2 DATA frames. Validate the
// complete gRPC and Maverick headers before accepting any fragments.
// Anything else goes back through the general decoder, including an
// unusual flag, a split header, padding and coalesced control messages.
#[cfg(feature = "h2-io")]
fn tcp_message_length(data: &[u8], flow_id: u64, max: usize) -> Option<usize> {
    const PREFIX: usize = GRPC_MESSAGE_HEADER_LEN + FRAME_HEADER_LEN;
    let total = message_size(data, max).ok()??;
    let payload = total.checked_sub(PREFIX)?;
    if data.len() <= PREFIX || !(1..=64 * 1024).contains(&payload) {
        return None;
    }
    let mut expected = [0; FRAME_HEADER_LEN];
    Frame::put_header(
        &mut &mut expected[..],
        crate::FrameType::TcpData,
        0,
        flow_id,
        payload,
    );
    (data[GRPC_MESSAGE_HEADER_LEN..PREFIX] == expected).then_some(total)
}

#[cfg(feature = "h2-io")]
#[derive(Default)]
struct ResponseParts {
    data: [Bytes; 16],
    used: usize,
    complete: usize,
    messages: usize,
    left: usize,
}

#[cfg(feature = "h2-io")]
impl ResponseParts {
    // Stop on the first exception. Only strip headers from fully
    // assembled messages so an unfinished suffix can be replayed intact.
    fn push(&mut self, data: Bytes, flow_id: u64, max: usize) -> bool {
        let size = data.len();
        self.data[self.used] = data;
        self.used += 1;
        if self.left == 0 {
            let Some(total) = tcp_message_length(&self.data[self.complete], flow_id, max) else {
                return false;
            };
            self.left = total;
        }
        let Some(left) = self.left.checked_sub(size) else {
            return false;
        };
        self.left = left;
        if self.left == 0 {
            self.data[self.complete].advance(GRPC_MESSAGE_HEADER_LEN + FRAME_HEADER_LEN);
            self.complete = self.used;
            self.messages += 1;
        }
        self.used < self.data.len() && self.messages < 4
    }

    fn finish(mut self, buf: &mut BytesMut) -> Option<TcpWriteBatch<16>> {
        let tail = &mut self.data[self.complete..self.used];
        if !tail.is_empty() {
            buf.reserve(tail.iter().map(Bytes::len).sum());
            for part in tail {
                buf.extend_from_slice(part);
                *part = Bytes::new();
            }
        }
        (self.complete > 0).then_some(TcpWriteBatch {
            parts: self.data,
            count: self.complete,
        })
    }
}

/// Read up to four TCP messages. Wait only for the first complete
/// message. Return receive credit before every suspension, even when the
/// peer's window is smaller than one message. Keep a reset ordered after
/// any complete payloads that arrived before it.
#[cfg(feature = "h2-io")]
pub async fn receive_tcp_batch(
    stream: &mut h2::RecvStream,
    buf: &mut BytesMut,
    flow_id: u64,
    max: usize,
    deferred: &mut Option<h2::Error>,
) -> std::result::Result<Option<TcpWriteBatch<16>>, h2::Error> {
    use std::task::Poll;
    if let Some(error) = deferred.take() {
        return Err(error);
    }
    if !buf.is_empty() {
        return Ok(None);
    }
    let mut parts = ResponseParts::default();
    let result = std::future::poll_fn(|cx| {
        let mut consumed = 0;
        let result = loop {
            match stream.poll_data(cx) {
                Poll::Ready(Some(Ok(data))) => {
                    consumed += data.len();
                    if !parts.push(data, flow_id, max) {
                        break Poll::Ready(Ok(()));
                    }
                }
                Poll::Ready(Some(Err(err))) => break Poll::Ready(Err(err)),
                Poll::Pending if parts.complete == 0 => break Poll::Pending,
                Poll::Pending | Poll::Ready(None) => break Poll::Ready(Ok(())),
            }
        };
        if consumed != 0 {
            stream.flow_control().release_capacity(consumed)?;
        }
        result
    })
    .await;
    if let Err(err) = result {
        if parts.complete == 0 {
            return Err(err);
        }
        *deferred = Some(err);
    }
    Ok(parts.finish(buf))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::FrameType;

    #[cfg(feature = "h2-io")]
    #[test]
    fn small_tcp_messages_keep_their_storage_and_stop_before_control() {
        let mut parts = ResponseParts::default();
        let mut messages = Vec::new();
        for len in [1, 1024, 4095] {
            let packet =
                encode_grpc_frame(Frame::new(FrameType::TcpData, 0, 7, vec![5; len]), 4096)
                    .unwrap();
            assert!(parts.push(packet.clone(), 7, 4096));
            messages.push(packet.slice(packet.len() - len..));
        }
        let fin =
            encode_grpc_frame(Frame::new(FrameType::TcpFin, 0, 7, Bytes::new()), 4096).unwrap();
        assert!(!parts.push(fin.clone(), 7, 4096));
        let mut buf = BytesMut::new();
        let batch = parts.finish(&mut buf).unwrap();
        assert_eq!(batch.count, messages.len());
        for (actual, original) in batch.parts.iter().zip(messages) {
            assert_eq!(actual.as_ptr(), original.as_ptr());
            assert_eq!(actual, &original);
        }
        assert_eq!(buf.as_ref(), fin.as_ref());
    }

    #[cfg(feature = "h2-io")]
    #[test]
    fn complete_fragments_keep_storage_and_restore_the_unfinished_suffix() {
        let max = 65_536;
        let packet = encode_grpc_frame(
            Frame::new(FrameType::TcpData, 0, 7, vec![3; H2_RESPONSE_READ]),
            max,
        )
        .unwrap();
        let mut parts = ResponseParts::default();
        let mut source = packet.clone();
        for _ in 0..4 {
            assert!(parts.push(source.split_to(H2_RESPONSE_PART), 7, max));
        }
        assert!(parts.push(packet.slice(..4096), 7, max));
        let mut buf = BytesMut::new();
        let ready = parts.finish(&mut buf).unwrap();
        assert_eq!(ready.count, 4);
        assert_eq!(ready.parts[1].as_ptr(), packet[H2_RESPONSE_PART..].as_ptr());
        assert_eq!(
            ready.parts[..ready.count].concat(),
            vec![3; H2_RESPONSE_READ]
        );
        assert_eq!(buf.as_ref(), &packet[..4096]);
        let restored = receive_grpc_data(&mut buf, packet.slice(4096..), max)
            .unwrap()
            .unwrap();
        assert_eq!(restored.payload.len(), H2_RESPONSE_READ);
        assert!(buf.is_empty());
    }

    #[cfg(feature = "h2-io")]
    #[test]
    fn fragments_preserve_noncanonical_input_for_the_regular_decoder() {
        let max = 8192;
        let frame = Frame::new(FrameType::TcpData, 0, 7, vec![8; max]);
        let wire = encode_grpc_frame(frame, max).unwrap();
        let fallback = |data: Bytes, limit| {
            let mut parts = ResponseParts::default();
            assert!(!parts.push(data.clone(), 7, limit));
            let mut buf = BytesMut::new();
            assert!(parts.finish(&mut buf).is_none());
            assert_eq!(buf.as_ref(), data.as_ref());
        };
        for i in [0, 4, 5, 6, 14, 18] {
            let mut bytes = wire.to_vec();
            bytes[i] ^= 1;
            fallback(bytes.into(), max);
        }
        fallback(wire.clone(), max - 1);
        fallback(
            wire.slice(..GRPC_MESSAGE_HEADER_LEN + FRAME_HEADER_LEN),
            max,
        );
        let fin =
            encode_grpc_frame(Frame::new(FrameType::TcpFin, 0, 7, Bytes::new()), max).unwrap();
        fallback(fin.clone(), max);
        let mut parts = ResponseParts::default();
        assert!(parts.push(wire.slice(..4096), 7, max));
        assert!(!parts.push([&wire[4096..], &fin].concat().into(), 7, max));
        let mut buf = BytesMut::new();
        assert!(parts.finish(&mut buf).is_none());
        assert_eq!(buf.as_ref(), [wire, fin].concat());
    }

    #[cfg(feature = "h2-io")]
    #[test]
    fn bound_response_read_ahead_by_fragments_and_messages() {
        let wire =
            encode_grpc_frame(Frame::new(FrameType::TcpData, 0, 1, vec![7; 4096]), 4096).unwrap();
        let mut parts = ResponseParts::default();
        for i in 0..4 {
            assert_eq!(parts.push(wire.clone(), 1, 4096), i < 3);
        }
        assert_eq!(parts.finish(&mut BytesMut::new()).unwrap().count, 4);
        let mut parts = ResponseParts::default();
        for i in 0..16 {
            assert_eq!(parts.push(wire.slice(i * 32..i * 32 + 32), 1, 4096), i < 15);
        }
        let mut buf = BytesMut::new();
        assert!(parts.finish(&mut buf).is_none());
        assert_eq!(buf.as_ref(), &wire[..512]);
    }

    #[cfg(feature = "h2-io")]
    #[tokio::test]
    async fn ready_batch_limits_read_ahead_and_preserves_partial_write_order() -> std::io::Result<()>
    {
        use tokio::io::{duplex, AsyncReadExt};
        use tokio::time::Duration;

        let data = |byte| Frame::new(FrameType::TcpData, 0, 7, vec![byte; 16 * 1024]);
        let mut frames = (2..=5).map(data);
        let mut deferred = None;
        let batch = TcpWriteBatch::collect(
            data(1),
            true,
            || Some(Ok::<_, ()>(frames.next())),
            &mut deferred,
        );
        assert_eq!(batch.count, 4);
        assert!(deferred.is_none());
        assert_eq!(frames.next(), Some(data(5)));

        // The first write ends in the second slice. Subsequent writes
        // cross different boundaries as the small reader makes room.
        let (mut writer, mut reader) = duplex(16 * 1024 + 1);
        let mut received = vec![0; 64 * 1024];
        tokio::try_join!(
            batch.write_all(&mut writer, Duration::from_secs(2), "stalled", None),
            reader.read_exact(&mut received),
        )?;
        for (i, block) in received.chunks(16 * 1024).enumerate() {
            assert!(block.iter().all(|b| *b == i as u8 + 1));
        }
        Ok(())
    }

    #[cfg(feature = "h2-io")]
    #[test]
    fn batch_stops_at_flow_changes_control_eof_and_errors() {
        let data = || Frame::new(FrameType::TcpData, 0, 1, vec![0; 16 * 1024]);
        for event in [
            Ok(Some(Frame::new(FrameType::TcpFin, 0, 1, Bytes::new()))),
            Ok(Some(Frame::new(FrameType::TcpReset, 0, 1, Bytes::new()))),
            Ok(Some(Frame::new(FrameType::TcpData, 0, 2, vec![1]))),
            Ok(None),
            Err("failed"),
        ] {
            let mut deferred = None;
            let mut input = [Some(event.clone())].into_iter();
            let batch =
                TcpWriteBatch::collect(data(), true, || input.next().unwrap(), &mut deferred);
            assert_eq!(batch.count, 1);
            assert_eq!(deferred, Some(event));
        }
        let mut deferred = None;
        let batch = TcpWriteBatch::collect::<()>(data(), true, || None, &mut deferred);
        assert_eq!(batch.count, 1);
        assert!(deferred.is_none());
        for (first, combine) in [
            (data(), false),
            (Frame::new(FrameType::TcpData, 0, 1, vec![9]), true),
        ] {
            let batch = TcpWriteBatch::collect(
                first,
                combine,
                || panic!("unexpected read ahead"),
                &mut deferred,
            );
            assert_eq!(batch.count, 1);
        }
    }

    #[test]
    fn complete_data_keeps_payload_and_fragments_still_reassemble() {
        let frame = Frame::new(FrameType::TcpData, 1, 97, vec![24; 128]);
        let wire = encode_grpc_frame(frame.clone(), 128).unwrap();
        let mut buf = BytesMut::new();
        let decoded = receive_grpc_data(&mut buf, wire.clone(), 128)
            .unwrap()
            .unwrap();
        assert_eq!(decoded, frame);
        assert_eq!(
            decoded.payload.as_ptr(),
            wire[GRPC_MESSAGE_HEADER_LEN + FRAME_HEADER_LEN..].as_ptr()
        );
        assert!(buf.is_empty());
        for cut in 0..wire.len() {
            assert!(receive_grpc_data(&mut buf, wire.slice(..cut), 128)
                .unwrap()
                .is_none());
            let rest = Bytes::from([&wire[cut..], &wire].concat());
            assert_eq!(
                receive_grpc_data(&mut buf, rest, 128).unwrap(),
                Some(frame.clone())
            );
            assert_eq!(
                decode_grpc_frame_from(&mut buf, 128).unwrap(),
                Some(frame.clone())
            );
            assert!(buf.is_empty());
        }
    }

    #[test]
    fn complete_data_still_checks_both_lengths_type_and_compression() {
        let frame = Frame::new(FrameType::TcpData, 0, 1, vec![21; 64]);
        let wire = encode_grpc_frame(frame, 64).unwrap();
        assert!(receive_grpc_data(&mut BytesMut::new(), wire.clone(), 63).is_err());
        for (at, byte) in [(0, 1), (5, 255), (18, 63), (18, 65)] {
            let mut bad = wire.to_vec();
            bad[at] = byte;
            assert!(receive_grpc_data(&mut BytesMut::new(), bad.into(), 65).is_err());
        }
    }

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
    async fn after_wait(scratch: &mut BytesMut, first: usize, data: &[u8]) -> Result<Bytes> {
        use tokio::io::AsyncWriteExt;
        let (mut w, mut r) = tokio::io::duplex(65_536);
        let ((wire, n), ()) = tokio::try_join!(biased;
            read_tcp_block(&mut r, scratch, 7, first, 65_536),
            async { w.write_all(data).await?; Ok::<_, Error>(()) }
        )?;
        assert_eq!(n, data.len());
        Ok(wire)
    }

    #[cfg(feature = "h2-io")]
    #[tokio::test]
    async fn small_reads_share_spare_space_and_reclaim_it_while_waiting() -> Result<()> {
        use tokio::io::AsyncWriteExt;

        let limit = 64 * 1024;
        for first in [H2_REQUEST_READ, H2_RESPONSE_READ] {
            let mut scratch = BytesMut::new();
            let one = after_wait(&mut scratch, first, &[1; 4096]).await?;
            let two = after_wait(&mut scratch, first, &[2; 16 * 1024]).await?;
            assert_eq!(one.as_ptr_range().end, two.as_ptr());
            let (mut write, mut read) = tokio::io::duplex(limit);
            let ((full, n), ()) = tokio::try_join!(biased;
                read_tcp_block(&mut read, &mut scratch, 7, first, limit),
                async move {
                    // The first poll has only part of the buffer available.
                    assert_eq!(decode_message(one, limit)?.payload, vec![1; 4096]);
                    assert_eq!(decode_message(two, limit)?.payload, vec![2; 16 * 1024]);
                    write.write_all(&vec![3; limit]).await?;
                    Ok::<_, Error>(())
                }
            )?;
            assert_eq!(n, limit);
            assert_eq!(decode_message(full, limit)?.payload, vec![3; limit]);
        }
        Ok(())
    }

    #[cfg(feature = "h2-io")]
    #[tokio::test]
    async fn queued_slices_survive_a_full_buffer_and_a_change_of_read_limit() -> Result<()> {
        let mut scratch = BytesMut::new();
        let mut held = Vec::new();
        for byte in 1..=7 {
            let data = vec![byte; 16 * 1024];
            let wire = after_wait(&mut scratch, H2_RESPONSE_READ, &data).await?;
            held.push((wire, data));
        }
        let data = vec![8; 65_536];
        let (full, n) = read_tcp_message(&mut data.as_slice(), &mut scratch, 9, data.len()).await?;
        assert_eq!(n, data.len());
        assert_eq!(decode_message(full, n)?.payload, data);
        for (wire, expected) in held {
            assert_eq!(decode_message(wire, 65_536)?.payload, expected);
        }
        Ok(())
    }

    #[cfg(feature = "h2-io")]
    #[tokio::test]
    async fn ready_and_waiting_reads_preserve_alignment_and_negotiated_limits() -> Result<()> {
        use tokio::io::AsyncWriteExt;

        let full = 64 * 1024;
        let source = (0..full).map(|i| i as u8).collect::<Vec<_>>();
        let mut scratch = BytesMut::new();
        for first in [
            tcp_read_size(full, false),
            H2_REQUEST_READ,
            H2_RESPONSE_READ,
        ] {
            let mut ready = source.as_slice();
            let (wire, n) = read_tcp_block(&mut ready, &mut scratch, 3, first, full).await?;
            assert_eq!(n, first);
            assert_eq!(ready, &source[first..]);
            assert_eq!(decode_message(wire, full)?.payload, &source[..first]);

            let (mut write, mut read) = tokio::io::duplex(full);
            let ((wire, n), ()) = tokio::try_join!(biased;
                read_tcp_block(&mut read, &mut scratch, 3, first, full),
                async { write.write_all(&source).await?; Ok::<_, Error>(()) }
            )?;
            assert_eq!(n, full);
            assert_eq!(wire.len(), H2_TCP_MESSAGE);
            assert_eq!(decode_message(wire.clone(), full)?.payload.as_ref(), source);
            assert!(decode_message(wire, full - 1).is_err());
        }
        for (first, limit) in [(0, full), (full, full - 1), (1, full + 1)] {
            let mut ready = source.as_slice();
            assert!(read_tcp_block(&mut ready, &mut scratch, 3, first, limit)
                .await
                .is_err());
            assert_eq!(ready.len(), full);
        }
        Ok(())
    }

    #[cfg(feature = "h2-io")]
    #[tokio::test]
    async fn short_tail_does_not_hold_the_next_read_buffer() {
        let mut scratch = BytesMut::new();
        let mut reader = &b"tail"[..];
        let (tail, n) = read_tcp_message(&mut reader, &mut scratch, 1, H2_RESPONSE_READ)
            .await
            .unwrap();
        assert_eq!(n, 4);
        assert!(scratch.capacity() >= H2_RESPONSE_READ);
        let retained = scratch.as_ptr();
        let (fin, n) = read_tcp_message(&mut reader, &mut scratch, 1, H2_RESPONSE_READ)
            .await
            .unwrap();
        assert_eq!(scratch.as_ptr(), retained);
        assert_eq!(n, 0);
        assert!(tail.ends_with(b"tail"));
        assert_eq!(fin.len(), GRPC_MESSAGE_HEADER_LEN + FRAME_HEADER_LEN);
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
