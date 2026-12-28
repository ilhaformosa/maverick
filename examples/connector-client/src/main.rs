#![forbid(unsafe_code)]

//! A client-only Rust application. The operator starts a separate local server.
//! Input is a temporary private client on stdin. Never print its values.
mod recovery;

use anyhow::{ensure, Context, Result};
use maverick_sdk::{
    client_config_from_yaml, Bytes, ClientConfig, OpenFailure, ProxyConnector, TargetAddr,
    TcpSession, TransportKind, UdpCarrier,
};
use std::{
    future::Future,
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddrV4},
    time::Duration,
};
use tokio::{
    io::{self, AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream, UdpSocket},
    time::{timeout, timeout_at, Instant},
};

const CLOSE_TIMEOUT: Duration = Duration::from_secs(3);

// Drop unfinished application work before waiting for the connector. A
// successful check must still finish by its original deadline. On failure
// leave up to half a second beyond it to drain, inside the driver's limit.
async fn with_shutdown<T>(
    deadline: Instant,
    work: impl Future<Output = Result<T>>,
    close: impl Future<Output = Result<()>>,
) -> Result<T> {
    let result = timeout_at(deadline, work).await;
    let until = if matches!(result, Ok(Ok(_))) {
        deadline
    } else {
        deadline + Duration::from_millis(500)
    };
    let closed = timeout_at(until, close).await;
    // The first failure identifies the operation that failed.
    let value = result??;
    closed??;
    Ok(value)
}

fn loopback() -> TargetAddr {
    TargetAddr::Ipv4(Ipv4Addr::LOCALHOST)
}

fn check_endpoint(config: &ClientConfig) -> Result<()> {
    let addr: SocketAddrV4 = config.server.address.parse()?;
    ensure!(addr.ip() == &Ipv4Addr::LOCALHOST && addr.port() != 0);
    Ok(())
}

// Classify an opening error at the call site. The same I/O error while
// reading the input pipe or restoring a profile has a different meaning.
fn open_failure(error: anyhow::Error) -> OpenFailure {
    OpenFailure::classify(&error)
}

fn failure_label(stage: &str, error: &anyhow::Error) -> &'static str {
    if stage == "profile recovery" {
        "profile_recovery"
    } else if let Some(failure) = error.downcast_ref::<OpenFailure>() {
        failure.as_str()
    } else if error.is::<tokio::time::error::Elapsed>() {
        "timeout"
    } else if stage == "configuration" {
        if error.is::<std::io::Error>() {
            "local_io"
        } else {
            "config"
        }
    } else {
        "other"
    }
}

async fn tcp(connector: &ProxyConnector) -> Result<TransportKind> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let port = listener.local_addr()?.port();
    let session = connector
        .connect_tcp(loopback(), port)
        .await
        .map_err(open_failure)?;
    let (target, _) = listener.accept().await?;
    transfer(session, target).await
}

async fn transfer(session: TcpSession, mut target: TcpStream) -> Result<TransportKind> {
    let carrier = session.carrier();
    let (mut app, local) = io::duplex(64);
    // Both halves belong to this operation. No detached relay survives
    // an I/O error, a failed receipt check or the application deadline.
    let exchange = async {
        app.write_all(b"count these bytes").await?;
        app.shutdown().await?;
        let mut request = Vec::new();
        target.read_to_end(&mut request).await?;
        ensure!(request == b"count these bytes");
        target.write_u32(request.len() as u32).await?;
        target.shutdown().await?;
        ensure!(app.read_u32().await? == 17);
        ensure!(app.read(&mut [0]).await? == 0);
        Ok(())
    };
    tokio::try_join!(session.relay(local), exchange)?;
    Ok(carrier)
}

async fn udp(connector: &ProxyConnector) -> Result<UdpCarrier> {
    let target = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    // The temporary target must also be able to return a maximum-sized
    // datagram. In particular, the macOS default may be much smaller.
    let options = socket2::SockRef::from(&target);
    options.set_send_buffer_size(131_072)?;
    options.set_recv_buffer_size(131_072)?;
    let mut session = connector
        .open_udp(loopback(), target.local_addr()?.port())
        .await
        .map_err(open_failure)?;
    let carrier = session.carrier();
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
        let reply = timeout(Duration::from_secs(2), session.recv())
            .await
            .context("no echo before the application deadline")??;
        ensure!(reply == expected);
        // The session returns the target payload directly. Only a SOCKS
        // listener can record a separate local socket delivery event.
        let events = connector.connection_snapshot().activity;
        let reply = events.udp_first_reply.context("missing UDP reply")?;
        ensure!(reply.sequence > open.sequence && reply.at >= open.at);
        ensure!(*first.get_or_insert(reply) == reply && events.udp_first_delivery.is_none());
    }
    // This last packet has no acknowledgement. Closing can discard it.
    // The next TCP open checks slot reuse without assuming delivery.
    ensure!(session.send(Bytes::from_static(b"unconfirmed"))?);
    session.close().await?;
    Ok(carrier)
}

async fn cancel(connector: &ProxyConnector) -> Result<()> {
    let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let port = server.local_addr()?.port();
    let session = connector
        .connect_tcp(loopback(), port)
        .await
        .map_err(open_failure)?;
    let (mut peer, _) = server.accept().await?;
    let (mut app, relay) = io::duplex(16);
    let check = async {
        app.write_u8(42).await?;
        ensure!(peer.read_u8().await? == 42);
        let full = connector
            .connect_tcp(loopback(), port)
            .await
            .err()
            .context("flow cap")?;
        ensure!(OpenFailure::classify(&full) == OpenFailure::LocalCapacity);
        Ok::<_, anyhow::Error>(())
    };
    // Leaving select drops the running relay, including on check failure.
    tokio::select! {
        result = session.relay(relay) => {
            result?;
            anyhow::bail!("relay ended before cancellation");
        }
        result = check => result?,
    }
    ensure!(connector.connection_snapshot().active_tcp_relays == 0);
    // The next operation must be able to acquire the released slot.
    Ok(())
}

// Keep one UDP flow alive while cancelling and replacing a TCP relay on
// this same pool. Identify each reply by its bytes, not a pool timestamp.
async fn overlap(
    connector: &ProxyConnector,
    expected_tcp: TransportKind,
    expected_udp: UdpCarrier,
) -> Result<()> {
    let target = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let mut session = connector
        .open_udp(loopback(), target.local_addr()?.port())
        .await
        .map_err(open_failure)?;
    ensure!(session.carrier() == expected_udp);
    let mut buf = [0; 32];
    ensure!(session.send(Bytes::from_static(b"pending"))?);
    let (size, peer) = target.recv_from(&mut buf).await?;
    ensure!(&buf[..size] == b"pending");
    // The target has the packet but has deliberately withheld the reply.
    // Give up this wait only. Keep the original session and never replay.
    ensure!(timeout(Duration::from_millis(20), session.recv())
        .await
        .is_err());
    ensure!(connector
        .connection_snapshot()
        .activity
        .udp_first_reply
        .is_none());

    cancel(connector).await?;
    ensure!(tcp(connector).await? == expected_tcp);
    connector.close();
    target.send_to(b"delayed", peer).await?;
    let delayed = timeout(Duration::from_secs(2), session.recv())
        .await
        .context("no delayed reply before the application deadline")??;
    ensure!(delayed.as_ref() == b"delayed");
    ensure!(session.send(Bytes::from_static(b"still here"))?);
    let (size, same_peer) = target.recv_from(&mut buf).await?;
    ensure!(same_peer == peer && &buf[..size] == b"still here");
    target.send_to(b"confirmed", peer).await?;
    let confirmed = timeout(Duration::from_secs(2), session.recv())
        .await
        .context("no second reply before the application deadline")??;
    ensure!(confirmed.as_ref() == b"confirmed");
    session.close().await?;

    let stats = connector.connection_snapshot();
    // Include the cancelled session. The replacement alone cannot prove
    // both opens used the requested transport.
    ensure!(
        stats.tcp_h2 == 2 * u64::from(expected_tcp == TransportKind::H2)
            && stats.tcp_h3 == 2 * u64::from(expected_tcp == TransportKind::H3)
            && stats.udp_h2_reliable == u64::from(expected_udp == UdpCarrier::H2Reliable)
            && stats.udp_h3_native == u64::from(expected_udp == UdpCarrier::H3Native)
    );
    let ends = stats.tcp_relay_ends;
    ensure!(
        ends.cancelled == 1
            && ends.graceful == 1
            && ends.reset == 0
            && ends.interrupted == 0
            && ends.idle_timeouts == 0
            && ends.failures_after_reply == 0
    );
    ensure!(stats.active_tcp_relays == 0 && stats.tcp_with_reply == 1);
    ensure!(
        stats.activity.udp_first_reply.is_some() && stats.activity.udp_first_delivery.is_none()
    );
    Ok(())
}

// A returned session remains the caller's responsibility even when
// another owner closes the connector. Stop accepting work, then release
// outstanding handles. This sample also checks the closed pool rejects UDP.
async fn shutdown(connector: &ProxyConnector) -> Result<()> {
    let target = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let port = target.local_addr()?.port();
    let held = connector
        .connect_tcp(loopback(), port)
        .await
        .map_err(open_failure)?;
    let (peer, _) = target.accept().await?;
    let at_limit = connector
        .open_udp(loopback(), port)
        .await
        .err()
        .context("expected capacity limit")?;
    ensure!(OpenFailure::classify(&at_limit) == OpenFailure::LocalCapacity);
    connector.close();
    let closed = connector
        .open_udp(loopback(), port)
        .await
        .err()
        .context("expected closed pool")?;
    ensure!(OpenFailure::classify(&closed) == OpenFailure::Closed);
    transfer(held, peer).await?;
    let closed = connector
        .connect_tcp(loopback(), port)
        .await
        .err()
        .context("expected closed pool")?;
    ensure!(OpenFailure::classify(&closed) == OpenFailure::Closed);
    Ok(())
}

async fn run(stage: &mut &'static str) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input)?;
    // The isolated browser fixture supplies a second, unauthorized pair
    // for rejected proposals and the predecessor of a committed selection.
    let (input, alternate) =
        if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--checkpoints")) {
            let (yaml, alternate) = serde_json::from_str(&input)?;
            (yaml, Some(alternate))
        } else {
            (input, None)
        };
    // The driver supplies both the private input and its handoff directory.
    let config = client_config_from_yaml(&input)?.with_ca_base(&std::env::current_dir()?);
    drop(input);
    check_endpoint(&config)?;
    *stage = "profile recovery";
    let mut config = recovery::exercise(config, alternate)?;
    *stage = "configuration";
    config.advanced.max_concurrent_flows = 1;
    let connector = ProxyConnector::new(config.clone())?;
    let first = async {
        *stage = "cancellation";
        cancel(&connector).await?;
        *stage = "TCP";
        let tcp_carrier = tcp(&connector).await?;
        writeln!(
            std::io::stdout(),
            "TCP {} half-close OK",
            tcp_carrier.as_str()
        )?;
        *stage = "UDP";
        let udp_carrier = udp(&connector).await?;
        writeln!(
            std::io::stdout(),
            "UDP {} empty and maximum payload OK",
            udp_carrier.as_str()
        )?;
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
        Ok((tcp_carrier, udp_carrier))
    };
    let (tcp_carrier, udp_carrier) =
        with_shutdown(deadline, first, connector.close_and_wait(CLOSE_TIMEOUT)).await?;
    *stage = "overlap";
    config.advanced.max_concurrent_flows = 2;
    let shared = ProxyConnector::new(config)?;
    with_shutdown(
        deadline,
        overlap(&shared, tcp_carrier, udp_carrier),
        shared.close_and_wait(CLOSE_TIMEOUT),
    )
    .await?;
    writeln!(
        std::io::stdout(),
        "Cancellation, flow reuse, observations and shutdown OK"
    )?;
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--resume")) {
        return if recovery::resume().await.is_ok() {
            std::process::ExitCode::SUCCESS
        } else {
            std::process::ExitCode::FAILURE
        };
    }
    let mut stage = "configuration";
    let failure = match run(&mut stage).await {
        Ok(()) => return std::process::ExitCode::SUCCESS,
        Err(e) => failure_label(stage, &e),
    };
    eprintln!("Stage {stage}");
    eprintln!("Client check failed ({failure})");
    std::process::ExitCode::FAILURE
}

#[test]
fn local_input_and_recovery_failures_are_distinct_from_open_errors() {
    let failure = || anyhow::Error::new(std::io::Error::other("private detail"));
    assert_eq!(failure_label("configuration", &failure()), "local_io");
    assert_eq!(
        failure_label("profile recovery", &failure()),
        "profile_recovery"
    );
    assert_eq!(failure_label("TCP", &failure()), "other");
    assert_eq!(
        failure_label("TCP", &open_failure(failure()).into()),
        "network"
    );
    assert_eq!(
        failure_label("UDP", &OpenFailure::TargetTimeout.into()),
        "target_timeout"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn reply_deadline_keeps_its_category_with_context() {
    let error = timeout(Duration::ZERO, std::future::pending::<()>())
        .await
        .context("no echo before the application deadline")
        .unwrap_err();
    assert_eq!(failure_label("UDP", &error), "timeout");
    assert_eq!(failure_label("overlap", &error), "timeout");
}

#[tokio::test(flavor = "current_thread")]
async fn application_error_survives_shutdown_failure() {
    let closed = std::cell::Cell::new(false);
    let error = with_shutdown(
        Instant::now() + Duration::from_secs(1),
        async { Err::<(), _>(OpenFailure::TargetTimeout.into()) },
        async {
            closed.set(true);
            anyhow::bail!("shutdown failed")
        },
    )
    .await
    .unwrap_err();
    assert!(closed.get());
    assert_eq!(failure_label("TCP", &error), "target_timeout");

    let error = with_shutdown(
        Instant::now() + Duration::from_secs(1),
        async { Ok(()) },
        async { anyhow::bail!("shutdown failed") },
    )
    .await
    .unwrap_err();
    assert_eq!(error.to_string(), "shutdown failed");
}

#[tokio::test(flavor = "current_thread")]
async fn deadline_drops_local_io_before_waiting_for_shutdown() {
    let (local, mut peer) = io::duplex(1);
    let closed = std::cell::Cell::new(false);
    let error = with_shutdown(
        Instant::now(),
        async move {
            let _local = local;
            std::future::pending::<Result<()>>().await
        },
        async {
            assert_eq!(peer.read(&mut [0]).await?, 0);
            closed.set(true);
            Ok(())
        },
    )
    .await
    .unwrap_err();
    assert!(closed.get());
    assert_eq!(failure_label("TCP", &error), "timeout");
}
