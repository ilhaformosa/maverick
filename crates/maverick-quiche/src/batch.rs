//! One bounded scratch buffer per macOS UDP socket, shared by server sessions.
//! Submit only datagrams that quiche has already made available. Never wait
//! for another packet to fill a batch.
use super::{PacketIo, MAX_UDP};
use anyhow::{ensure, Result};
use quinn_udp::{Transmit, UdpSocketState};
use tokio::{io::Interest, net::UdpSocket};

pub(super) struct Sender {
    state: UdpSocketState,
    buffer: Vec<u8>,
}

impl Sender {
    pub(super) fn new(socket: &UdpSocket) -> Result<Self> {
        let state = UdpSocketState::new(socket.into())?;
        let slots = state.max_gso_segments().min(quinn_udp::BATCH_SIZE);
        Ok(Self {
            state,
            buffer: vec![0; slots * MAX_UDP],
        })
    }

    pub(super) async fn flush(
        &mut self,
        io: &PacketIo,
        conn: &mut quiche::Connection,
    ) -> Result<()> {
        loop {
            let mut used = 0;
            let mut done = false;
            for packet in self.buffer.as_chunks_mut::<MAX_UDP>().0 {
                match conn.send(packet) {
                    Ok((len, info)) => {
                        ensure!(info.to == io.peer, "unexpected QUIC peer");
                        used += len;
                        // The underlying API splits at a fixed stride. Only
                        // the last datagram may be shorter than that stride.
                        if len < MAX_UDP {
                            break;
                        }
                    }
                    Err(quiche::Error::Done) => {
                        done = true;
                        break;
                    }
                    Err(error) => return Err(error.into()),
                }
            }
            if used > MAX_UDP {
                let tx = Transmit {
                    destination: io.peer,
                    contents: &self.buffer[..used],
                    segment_size: Some(MAX_UDP),
                    ecn: None,
                    src_ip: None,
                };
                let socket = io.socket.as_ref();
                // try_send propagates errors. Tokio retries only WouldBlock.
                socket
                    .async_io(Interest::WRITABLE, || {
                        self.state.try_send(socket.into(), &tx)
                    })
                    .await?;
            } else if used != 0 {
                io.send_one(&self.buffer[..used]).await?;
            }
            if done {
                return Ok(());
            }
        }
    }
}
