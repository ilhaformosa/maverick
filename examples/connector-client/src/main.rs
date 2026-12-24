#![forbid(unsafe_code)]

//! A client-only Rust application. The operator starts a separate local server.
//! Input is a temporary private client on stdin. Never print its values.
mod recovery;

use anyhow::{ensure, Context, Result};
use maverick_sdk::{client_config_from_yaml, Bytes, OpenFailure, ProxyConnector, TargetAddr};
use std::{
    io::Read,
    net::{Ipv4Addr, SocketAddrV4},
    time::Duration,
};
use tokio::{
    io::{self, AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, UdpSocket},
};

fn loopback() -> TargetAddr {
    TargetAddr::Ipv4(Ipv4Addr::LOCALHOST)
}

async fn tcp(connector: &ProxyConnector) -> Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let port = listener.local_addr()?.port();
    let session = connector.connect_tcp(loopback(), port).await?;
    let carrier = session.carrier().as_str();
    let (mut target, _) = listener.accept().await?;
    let (mut app, local) = io::duplex(64);
    let relay = tokio::spawn(session.relay(local));
    app.write_all(b"count these bytes").await?;
    app.shutdown().await?;
    let mut request = Vec::new();
    target.read_to_end(&mut request).await?;
    ensure!(request == b"count these bytes");
    target.write_u32(request.len() as u32).await?;
    target.shutdown().await?;
    ensure!(app.read_u32().await? == 17);
    relay.await??;
    println!("TCP {carrier} half-close OK");
    Ok(())
}

async fn udp(connector: &ProxyConnector) -> Result<()> {
    let target = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    // The temporary target must also be able to return a maximum-sized
    // datagram. In particular, the macOS default may be much smaller.
    let options = socket2::SockRef::from(&target);
    options.set_send_buffer_size(131_072)?;
    options.set_recv_buffer_size(131_072)?;
    let mut session = connector
        .open_udp(loopback(), target.local_addr()?.port())
        .await?;
    let carrier = session.carrier().as_str();
    let admitted = connector.connection_snapshot().activity;
    let open = admitted.udp_admitted.context("missing UDP admission")?;
    ensure!(admitted.udp_first_reply.is_none() && admitted.udp_first_delivery.is_none());
    let cap = session.max_payload();
    ensure!(cap > 0 && !session.send(Bytes::from(vec![0; cap + 1]))?);
    // A true return means queued. Observe arrival independently at the target.
    let mut first = None;
    for length in [0, cap] {
        let expected = Bytes::from(vec![0x21; length]);
        ensure!(session.send(expected.clone())?);
        let mut buf = vec![0; cap + 1];
        let (size, peer) = target.recv_from(&mut buf).await?;
        ensure!(buf[..size] == expected[..]);
        target.send_to(&buf[..size], peer).await?;
        ensure!(session.recv().await? == expected);
        // The session returns the target payload directly. Only a SOCKS
        // listener can record a separate local socket delivery event.
        let events = connector.connection_snapshot().activity;
        let reply = events.udp_first_reply.context("missing UDP reply")?;
        ensure!(reply.sequence > open.sequence && reply.at >= open.at);
        ensure!(*first.get_or_insert(reply) == reply && events.udp_first_delivery.is_none());
    }
    session.close().await?;
    println!("UDP {carrier} empty and maximum payload OK");
    Ok(())
}

async fn cancel(connector: &ProxyConnector) -> Result<()> {
    let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let port = server.local_addr()?.port();
    let session = connector.connect_tcp(loopback(), port).await?;
    let (mut peer, _) = server.accept().await?;
    let (mut app, relay) = io::duplex(16);
    let task = tokio::spawn(session.relay(relay));
    app.write_u8(42).await?;
    ensure!(peer.read_u8().await? == 42);
    let full = connector
        .connect_tcp(loopback(), port)
        .await
        .err()
        .context("flow cap")?;
    ensure!(OpenFailure::classify(&full) == OpenFailure::LocalCapacity);
    // Back off instead of looping on LocalCapacity. The caller owns the
    // relay task and waits for cancellation before trying the slot again.
    task.abort();
    ensure!(task.await.is_err_and(|e| e.is_cancelled()));
    ensure!(connector.connection_snapshot().active_tcp_relays == 0);
    // The next operation must be able to acquire the same single flow slot.
    Ok(())
}

// A returned session remains the caller's responsibility even when
// another owner closes the connector. Stop accepting work, then release
// outstanding handles. This sample also checks the closed pool rejects UDP.
async fn shutdown(connector: &ProxyConnector) -> Result<()> {
    let target = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let port = target.local_addr()?.port();
    let held = connector.connect_tcp(loopback(), port).await?;
    let (_peer, _) = target.accept().await?;
    let at_limit = connector
        .open_udp(loopback(), port)
        .await
        .err()
        .context("expected capacity limit")?;
    ensure!(OpenFailure::classify(&at_limit) == OpenFailure::LocalCapacity);
    connector.close();
    drop(held);
    connector.close();
    let closed = connector
        .open_udp(loopback(), port)
        .await
        .err()
        .context("expected closed pool")?;
    ensure!(OpenFailure::classify(&closed) == OpenFailure::Closed);
    let closed = connector
        .connect_tcp(loopback(), port)
        .await
        .err()
        .context("expected closed pool")?;
    ensure!(OpenFailure::classify(&closed) == OpenFailure::Closed);
    Ok(())
}

async fn run(stage: &mut &'static str) -> Result<()> {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input)?;
    // The driver supplies both the private input and its handoff directory.
    let config = client_config_from_yaml(&input)?.with_ca_base(&std::env::current_dir()?);
    drop(input);
    let addr: SocketAddrV4 = config.server.address.parse()?;
    ensure!(addr.ip() == &Ipv4Addr::LOCALHOST && addr.port() != 0);
    *stage = "profile recovery";
    let mut config = recovery::exercise(config)?;
    *stage = "configuration";
    config.advanced.max_concurrent_flows = 1;
    let connector = ProxyConnector::new(config)?;
    *stage = "cancellation";
    cancel(&connector).await?;
    *stage = "TCP";
    tcp(&connector).await?;
    *stage = "UDP";
    udp(&connector).await?;
    *stage = "lifecycle";
    let stats = connector.connection_snapshot();
    ensure!(stats.tcp_with_reply == 1 && stats.last_udp_carrier.is_some());
    ensure!(stats.active_tcp_relays == 0);
    // These opens were sequential on one connector. Overlapping flows
    // cannot be paired by comparing their latest event timestamps.
    let activity = stats.activity;
    let open = activity.tcp_admitted.context("missing TCP admission")?;
    let reply = activity.tcp_first_reply.context("missing TCP reply")?;
    ensure!(reply.sequence > open.sequence && reply.at >= open.at);
    shutdown(&connector).await?;
    println!("Cancellation, flow reuse, observations and shutdown OK");
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    let mut stage = "configuration";
    let failure = match tokio::time::timeout(Duration::from_secs(30), run(&mut stage)).await {
        Ok(Ok(())) => return std::process::ExitCode::SUCCESS,
        Ok(Err(e)) => OpenFailure::classify(&e).as_str(),
        Err(_) => "timeout",
    };
    eprintln!("Stage {stage}");
    eprintln!("Client check failed ({failure})");
    std::process::ExitCode::FAILURE
}
