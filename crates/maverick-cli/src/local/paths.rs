//! Application-side probes. Every address belongs to this practice run.
use super::*;
use tokio::net::UdpSocket;

pub(super) async fn http(proxy: Option<SocketAddr>, echo: SocketAddr) -> Result<()> {
    let mut app = TcpStream::connect(proxy.context("missing HTTP listener")?).await?;
    let request = format!("CONNECT {echo} HTTP/1.1\r\nHost: {echo}\r\n\r\n");
    app.write_all(request.as_bytes()).await?;
    let expected = b"HTTP/1.1 200 Connection Established\r\n\r\n";
    let mut reply = [0; 64];
    app.read_exact(&mut reply[..expected.len()]).await?;
    ensure!(&reply[..expected.len()] == expected);
    app.write_all(b"via CONNECT").await?;
    app.read_exact(&mut reply[..11]).await?;
    ensure!(&reply[..11] == b"via CONNECT");
    Ok(())
}

pub(super) async fn socks_udp(proxy: SocketAddr) -> Result<()> {
    let mut control = TcpStream::connect(proxy).await?;
    control.write_all(&[5, 1, 0]).await?;
    let mut response = [0; 10];
    control.read_exact(&mut response[..2]).await?;
    ensure!(response[..2] == [5, 0]);
    control.write_all(&[5, 3, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
    control.read_exact(&mut response).await?;
    ensure!(response[..8] == [5, 0, 0, 1, 127, 0, 0, 1]);
    let relay = u16::from_be_bytes([response[8], response[9]]);
    let app = UdpSocket::bind("127.0.0.1:0").await?;
    app.connect((std::net::Ipv4Addr::LOCALHOST, relay)).await?;
    let target = UdpSocket::bind("127.0.0.1:0").await?;
    let mut packet = vec![0, 0, 0, 1, 127, 0, 0, 1];
    packet.extend_from_slice(&target.local_addr()?.port().to_be_bytes());
    packet.extend_from_slice(b"request");
    app.send(&packet).await?;
    let mut buf = [0; 64];
    let (size, peer) = target.recv_from(&mut buf).await?;
    ensure!(&buf[..size] == b"request");
    target.send_to(b"response", peer).await?;
    let size = app.recv(&mut buf).await?;
    ensure!(size == 18 && buf[..10] == packet[..10] && &buf[10..18] == b"response");
    control.shutdown().await?;
    Ok(())
}

pub(super) async fn dns(listener: Option<SocketAddr>, upstream: &UdpSocket) -> Result<()> {
    let app = UdpSocket::bind("127.0.0.1:0").await?;
    app.connect(listener.context("missing local DNS relay")?)
        .await?;
    // A root SOA query and a synthetic empty answer. No system resolver.
    let query = [0x65, 0x22, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 6, 0, 1];
    app.send(&query).await?;
    let mut buf = [0; 64];
    let (size, peer) = upstream.recv_from(&mut buf).await?;
    ensure!(buf[..size] == query);
    let mut answer = query;
    answer[2] = 0x81;
    upstream.send_to(&answer, peer).await?;
    let size = app.recv(&mut buf).await?;
    ensure!(buf[..size] == answer);
    Ok(())
}
