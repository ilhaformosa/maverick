//! RFC 9297 section 2.1. The QUIC varint is the request's stream ID
//! divided by four. Session payloads remain independent UDP datagrams.
use super::stream::Request;
use super::*;
const H3_DATAGRAM_ERROR: u64 = 0x33;
pub(super) const READY_BURST: usize = 8;

fn prefix(id: u64) -> (usize, u8) {
    match id >> 2 {
        0..=63 => (1, 0),
        64..=16_383 => (2, 0x40),
        16_384..=1_073_741_823 => (4, 0x80),
        _ => (8, 0xc0),
    }
}

fn encode(id: u64, packet: &[u8]) -> Vec<u8> {
    debug_assert!(id.is_multiple_of(4) && id < 1 << 62);
    let (len, tag) = prefix(id);
    let mut wire = Vec::with_capacity(len + packet.len());
    wire.extend_from_slice(&(id >> 2).to_be_bytes()[8 - len..]);
    wire[0] |= tag;
    wire.extend_from_slice(packet);
    wire
}

// All four QUIC varint widths are valid, including longer encodings of zero.
// Reject impossible IDs before shifting so they cannot alias a live request.
fn decode(packet: &[u8]) -> Option<(u64, usize)> {
    let len = 1usize << (*packet.first()? >> 6);
    let mut bytes = [0; 8];
    bytes[8 - len..].copy_from_slice(packet.get(..len)?);
    bytes[8 - len] &= 0x3f;
    let quarter = u64::from_be_bytes(bytes);
    (quarter < 1 << 60).then_some((quarter << 2, len))
}

// The driver has already selected a live, enabled association. Take
// only ready packets and check control, capacity and fairness between
// bursts. Keep each payload as its own HTTP datagram.
pub(super) fn send_ready(
    conn: &mut crate::Transport,
    stream: &mut Request,
    first: &[u8],
    counters: Option<&TransportCounters>,
) -> Result<()> {
    send(conn, stream, first, counters)?;
    let limit = if cfg!(target_os = "macos") {
        super::DATAGRAM_TURN
    } else {
        READY_BURST
    };
    for _ in 1..limit {
        if conn.is_dgram_send_queue_full() || !stream.app.outbound.is_empty() {
            break;
        }
        let Ok(packet) = stream.app.datagrams.outbound.try_recv() else {
            break;
        };
        send(conn, stream, &packet, counters)?;
    }
    Ok(())
}

fn send(
    conn: &mut crate::Transport,
    stream: &Request,
    packet: &[u8],
    counters: Option<&TransportCounters>,
) -> Result<()> {
    if stream
        .datagram_limit
        .is_some_and(|limit| packet.len() <= limit)
    {
        match conn.dgram_send_buf(encode(stream.id, packet)) {
            Ok(()) => return Ok(()),
            Err(quiche::Error::Done | quiche::Error::BufferTooShort) => {}
            Err(error) => return Err(error.into()),
        }
    }
    if let Some(counters) = counters {
        counters
            .outbound_datagram_drops
            .fetch_add(1, Ordering::Relaxed);
    }
    Ok(())
}

pub(super) fn update(
    streams: &mut [Request],
    conn: &mut crate::Transport,
    h3: &h3::Connection,
    validated: usize,
    extracted: &mut usize,
    counters: Option<&TransportCounters>,
) -> Result<()> {
    if h3.dgram_enabled_by_peer(conn) {
        let writable = conn.dgram_max_writable_len();
        for stream in streams.iter_mut() {
            // A pending discovery probe raises the send ceiling before its
            // ACK. Include short header, AEAD tag, DATAGRAM framing and ID.
            let limit = writable.map(|n| {
                n.saturating_sub(prefix(stream.id).0)
                    .min(validated.saturating_sub(64))
                    .min(h3_channel::MAX_NATIVE_UDP_PAYLOAD)
            });
            if stream.datagram_limit != limit {
                stream.datagram_limit = limit;
                stream.app.datagrams.available.send_replace(limit);
            }
        }
    }
    for _ in 0..h3_channel::DATAGRAM_QUEUE {
        let packet = match conn.dgram_recv_buf() {
            Ok(bytes) => bytes,
            Err(quiche::Error::Done) => break,
            Err(error) => return Err(error.into()),
        };
        *extracted = extracted.saturating_add(1);
        let Some((id, offset)) = decode(&packet) else {
            let _ = conn.close(true, H3_DATAGRAM_ERROR, b"");
            bail!("invalid HTTP datagram stream ID");
        };
        // Never buffer data for a future request or wait for a full queue.
        if let Some(stream) = streams.iter().find(|stream| stream.id == id) {
            if !stream.reset
                && !stream.peer_fin
                && stream.headers
                && packet.len() - offset <= h3_channel::MAX_NATIVE_UDP_PAYLOAD
                && stream.app.datagrams.enabled.load(Ordering::Acquire)
            {
                if let Err(mpsc::error::TrySendError::Full(_)) = stream
                    .app
                    .datagrams
                    .inbound
                    .try_send(Bytes::from(packet).slice(offset..))
                {
                    if let Some(counters) = counters {
                        counters
                            .inbound_datagram_drops
                            .fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quarter_stream_ids_preserve_empty_and_maximum_payloads() {
        for (quarter, width) in [
            (0, 1),
            (1, 1),
            (63, 1),
            (64, 2),
            (16383, 2),
            (16384, 4),
            ((1 << 30) - 1, 4),
            (1 << 30, 8),
            ((1 << 60) - 1, 8),
        ] {
            for payload in [vec![], vec![5; h3_channel::MAX_NATIVE_UDP_PAYLOAD]] {
                let id = quarter * 4;
                let wire = encode(id, &payload);
                assert_eq!(decode(&wire), Some((id, width)));
                assert_eq!(&wire[width..], payload);
            }
        }
        assert_eq!(encode(0, &[1, 2]), [0, 1, 2]);
        assert_eq!(encode(4, &[]), [1]);
        assert_eq!(encode(256, &[]), [0x40, 64]);
        for prefix in [
            vec![0],
            vec![0x40, 0],
            vec![0x80, 0, 0, 0],
            vec![0xc0, 0, 0, 0, 0, 0, 0, 0],
        ] {
            assert_eq!(decode(&prefix), Some((0, prefix.len())));
        }
        for invalid in [
            &[][..],
            &[0x40],
            &[0x80, 0, 0],
            &[0xc0, 0, 0, 0, 0, 0, 0],
            &[0xd0, 0, 0, 0, 0, 0, 0, 0],
        ] {
            assert!(decode(invalid).is_none());
        }
    }
}
