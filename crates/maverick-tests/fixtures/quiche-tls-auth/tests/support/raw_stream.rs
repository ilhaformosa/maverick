//! Cost of quiche without the H3 codec, application tasks or proxy sockets.
//! One thread alternates both endpoints for both controls.
use super::{loopback::Endpoint, tls};
use anyhow::{ensure, Result};
use std::time::{Duration, Instant};

const SIZE: usize = 64 * 1024 * 1024;

fn pump(from: &mut Endpoint, to: &mut Endpoint, udp: bool) -> Result<()> {
    if from
        .conn
        .timeout_instant()
        .is_some_and(|at| at <= Instant::now())
    {
        from.conn.on_timeout();
    }
    let mut packet = [0; 1351];
    for _ in 0..16 {
        let (mut n, info) = match from.conn.send(&mut packet[..1350]) {
            Ok(tuple) => tuple,
            Err(quiche::Error::Done) => break,
            Err(error) => return Err(error.into()),
        };
        ensure!(info.to == to.address && info.from == from.address);
        if udp {
            ensure!(from.socket.send_to(&packet[..n], info.to)? == n);
            let (received, peer) = to.socket.recv_from(&mut packet)?;
            ensure!(peer == from.address && received == n);
            n = received;
        }
        let recv = quiche::RecvInfo {
            from: info.from,
            to: info.to,
        };
        match to.conn.recv(&mut packet[..n], recv) {
            Ok(_) | Err(quiche::Error::Done) => (),
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn download(udp: bool) -> Result<()> {
    let mut pair = tls::pair_with(tls::Peer::Valid, |config| {
        config.set_initial_max_data(131_072);
        config.set_initial_max_stream_data_bidi_local(65_536);
        config.set_initial_max_stream_data_bidi_remote(65_536);
        config.set_max_connection_window(4 * 1024 * 1024);
        config.set_max_stream_window(2 * 1024 * 1024);
        config.enable_dgram(true, 64, 64);
    })?;
    pair.handshake()?;
    ensure!(pair.client.conn.stream_send(0, &[1], true)? == 1);
    while !pair.server.conn.stream_readable(0) {
        pair.advance()?;
    }
    ensure!(pair.server.conn.stream_recv(0, &mut [0])? == (1, true));
    // Flush any pending handshake packets before changing packet delivery.
    for _ in 0..3 {
        pair.advance()?;
    }
    let (client, server) = (&mut pair.client, &mut pair.server);
    if udp {
        for end in [&client, &server] {
            end.socket.set_nonblocking(false)?;
            end.socket.set_read_timeout(Some(Duration::from_secs(1)))?;
            end.socket.set_write_timeout(Some(Duration::from_secs(1)))?;
        }
    }
    let input = [0x5a; 16 * 1024];
    let mut output = [0; 16 * 1024];
    let (mut sent, mut received) = (0, 0);
    let start = Instant::now();
    loop {
        ensure!(
            start.elapsed() < Duration::from_secs(20),
            "raw transfer stalled"
        );
        if sent < SIZE {
            let len = (SIZE - sent).min(input.len());
            match server
                .conn
                .stream_send(0, &input[..len], sent + len == SIZE)
            {
                Ok(n) => sent += n,
                Err(quiche::Error::Done) => (),
                Err(err) => return Err(err.into()),
            }
        }
        pump(server, client, udp)?;
        pump(client, server, udp)?;
        match client.conn.stream_recv(0, &mut output) {
            Ok((n, fin)) => {
                ensure!(input[..n] == output[..n]);
                received += n;
                if fin {
                    break;
                }
            }
            Err(quiche::Error::Done) => (),
            Err(err) => return Err(err.into()),
        }
    }
    let seconds = start.elapsed().as_secs_f64();
    ensure!(sent == SIZE && received == SIZE);
    println!(
        "quiche udp={udp} bytes={received} seconds={seconds:.6} mbit_s={:.2} lost={}",
        received as f64 * 8.0 / 1e6 / seconds,
        server.conn.stats().lost
    );
    Ok(())
}

#[test]
#[ignore = "manual release-mode serial raw QUIC controls"]
fn verified_quic_stream() -> Result<()> {
    ensure!(!cfg!(debug_assertions), "requires --release");
    for udp in [false, true, true, false, false, true] {
        download(udp)?;
    }
    Ok(())
}
