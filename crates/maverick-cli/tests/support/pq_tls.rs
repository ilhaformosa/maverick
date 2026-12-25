use super::*;
use rustls::crypto::aws_lc_rs::kx_group::{SECP384R1, X25519, X25519MLKEM768};

fn require_hybrid(file: &Path) -> Result<()> {
    let yaml = std::fs::read_to_string(file)?;
    std::fs::write(
        file,
        yaml.replace(
            "advanced:\n",
            "advanced:\n  tls_key_exchange: require_hybrid\n",
        ),
    )?;
    Ok(())
}

async fn echo_flow(socks: SocketAddr) -> Result<()> {
    let target = TcpListener::bind("127.0.0.1:0").await?;
    let address = target.local_addr()?;
    timeout(Duration::from_secs(10), async {
        tokio::try_join!(
            async { echo(target.accept().await?.0).await },
            exchange(socks, address, false, b"pq loopback")
        )?;
        Ok::<_, anyhow::Error>(())
    })
    .await?
}

async fn check_auto_probe(socket: &tokio::net::UdpSocket) -> Result<()> {
    // Confirm the automatic client actually tried UDP before using H2.
    let n = timeout(Duration::from_secs(1), socket.recv(&mut [0; PROBE_BUFFER]))
        .await
        .context("missing automatic UDP probe")??;
    ensure!(n > 0, "empty automatic UDP probe");
    Ok(())
}

#[tokio::test]
async fn pq_tls_reports_direct_groups_and_auto_fallback() -> Result<()> {
    for (h3, automatic, strict, leg) in [
        (false, false, false, "outer_h2"),
        (true, false, false, "outer_h3"),
        (false, false, true, "outer_h2"),
        (true, false, true, "outer_h3"),
        (false, true, true, "outer_h2"),
    ] {
        let f = Fixture::for_transport(h3, 4)?;
        let dir = f.directory.path();
        f.server_config(false)?;
        if strict {
            require_hybrid(&dir.join("server.yaml"))?;
        }
        let ready = if h3 { SERVER_READY } else { H2_SERVER_READY };
        let (_server, addr, silent) = start_test_server(dir, ready, automatic).await?;
        f.client_config("client.yaml", addr, false, Fault::None)?;
        if automatic {
            let file = dir.join("client.yaml");
            let yaml = std::fs::read_to_string(&file)?.replace("quiche_h3: false", "auto_h3: true");
            std::fs::write(file, yaml)?;
        }
        if strict {
            require_hybrid(&dir.join("client.yaml"))?;
        }
        let (events, mut recv) = mpsc::unbounded_channel();
        let mut client = Cli::spawn(
            dir,
            "client",
            "client.yaml",
            &["--diagnose-tls"],
            Some(events),
        )?;
        let socks = client.ready(SOCKS_READY).await?;
        client.ready(HTTP_READY).await?;
        echo_flow(socks).await.with_context(|| {
            format!("TLS exchange on {leg}, automatic={automatic}, strict={strict}")
        })?;
        if automatic {
            check_auto_probe(silent.as_ref().context("missing UDP guard")?).await?;
        }
        let event = timeout(Duration::from_secs(3), recv.recv())
            .await?
            .context("missing TLS observation")?;
        ensure!(
            event == format!("{leg} version=tls13 group=x25519_mlkem768 kind=full"),
            "unexpected TLS observation: {event}"
        );
    }
    Ok(())
}

fn peer_tls(
    f: &Fixture,
    group: &'static dyn rustls::crypto::SupportedKxGroup,
) -> Result<tokio_rustls::TlsAcceptor> {
    use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
    let dir = f.directory.path();
    let mut provider = rustls::crypto::aws_lc_rs::default_provider();
    provider.kx_groups = vec![group];
    let mut config = rustls::ServerConfig::builder_with_provider(Arc::new(provider))
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from_pem_file(dir.join("cert.pem"))?],
            PrivateKeyDer::from_pem_file(dir.join("key.pem"))?,
        )?;
    config.alpn_protocols = vec![b"h2".to_vec()];
    Ok(Arc::new(config).into())
}

// A hybrid edge terminates only the envelope. The independent inner TLS
// acceptor offers a single classical group and reports whether a handshake completed.
async fn mixed_peer(
    listener: TcpListener,
    outer: tokio_rustls::TlsAcceptor,
    inner: tokio_rustls::TlsAcceptor,
) -> Result<bool> {
    use maverick_core::h2_io::{H2Io, CONTENT_TYPE};
    let tls = outer.accept(listener.accept().await?.0).await?;
    let mut connection = h2::server::handshake(tls).await?;
    let (request, mut respond) = connection
        .accept()
        .await
        .context("missing outer envelope")??;
    let send = respond.send_response(
        http::Response::builder()
            .status(200)
            .header(http::header::CONTENT_TYPE, CONTENT_TYPE)
            .body(())?,
        false,
    )?;
    let io = H2Io::new(request.into_body(), send);
    let driver = tokio::spawn(async move { while connection.accept().await.is_some() {} });
    let accepted = inner.accept(io).await;
    if let Ok(mut tls) = accepted {
        let mut preface = [0; 24];
        tls.read_exact(&mut preface).await?;
        ensure!(&preface == b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n");
        driver.abort();
        return Ok(true);
    }
    driver.abort();
    Ok(false)
}

#[tokio::test]
async fn pq_tls_distinguishes_hybrid_edge_and_classical_origin() -> Result<()> {
    compare_classical_origin(X25519, "group=x25519 kind=full").await?;
    compare_classical_origin(SECP384R1, "group=secp384r1 kind=full_retry").await
}

async fn compare_classical_origin(
    group: &'static dyn rustls::crypto::SupportedKxGroup,
    expected: &str,
) -> Result<()> {
    for strict in [false, true] {
        let edge = Fixture::for_transport(false, 4)?;
        let origin = Fixture::for_transport(false, 4)?;
        let dir = edge.directory.path();
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        edge.client_config("pair.yaml", listener.local_addr()?, false, Fault::None)?;
        let file = dir.join("pair.yaml");
        let ca = serde_json::to_string(&origin.directory.path().join("ca.pem"))?;
        let policy = if strict {
            "require_hybrid"
        } else {
            "prefer_hybrid"
        };
        let settings = format!(
        "advanced:\n  tls_key_exchange: {policy}\n  end_to_end:\n    server_name: localhost\n    ca_cert: {ca}\n    cert_pin: '{}'\n", origin.pin);
        let yaml = std::fs::read_to_string(&file)?.replace("advanced:\n", &settings);
        std::fs::write(file, yaml)?;
        let peer = tokio::spawn(mixed_peer(
            listener,
            peer_tls(&edge, X25519MLKEM768)?,
            peer_tls(&origin, group)?,
        ));
        let (send, mut events) = mpsc::unbounded_channel();
        let mut client = Cli::spawn(dir, "client", "pair.yaml", &["--diagnose-tls"], Some(send))?;
        let socks = client.ready(SOCKS_READY).await?;
        client.ready(HTTP_READY).await?;
        let target = TcpListener::bind("127.0.0.1:0").await?;
        let (_, status) = timeout(
            Duration::from_secs(8),
            socks_connect(socks, target.local_addr()?),
        )
        .await??;
        ensure!(
            status != 0,
            "test peer does not implement the application protocol"
        );
        let origin_accepted = timeout(Duration::from_secs(4), peer).await???;
        ensure!(
            origin_accepted != strict,
            "unexpected inner handshake result"
        );
        let outer = timeout(Duration::from_secs(3), events.recv())
            .await?
            .context("missing edge report")?;
        ensure!(
            outer == "outer_h2 version=tls13 group=x25519_mlkem768 kind=full",
            "unexpected outer TLS observation"
        );
        if !strict {
            let inner = timeout(Duration::from_secs(3), events.recv())
                .await?
                .context("missing origin report")?;
            ensure!(
                inner == format!("origin_h2 version=tls13 {expected}"),
                "unexpected inner TLS observation"
            );
        }
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires both verified installed executables"]
async fn strict_with_published_hybrid_peer() -> Result<()> {
    let old = std::env::var_os("MAVERICK_BASELINE_CLI").context("missing published executable")?;
    let new = tested_cli();
    for h3 in [false, true] {
        for new_client in [false, true] {
            let f = Fixture::for_transport(h3, 4)?;
            let dir = f.directory.path();
            f.server_config(false)?;
            if !new_client {
                require_hybrid(&dir.join("server.yaml"))?;
            }
            let mut server = Cli::spawn_binary(
                if new_client { &old } else { &new },
                dir,
                "server",
                "server.yaml",
                &[],
                None,
            )?;
            let address = server
                .ready(if h3 { SERVER_READY } else { H2_SERVER_READY })
                .await?;
            f.client_config("client.yaml", address, false, Fault::None)?;
            if new_client {
                require_hybrid(&dir.join("client.yaml"))?;
            }
            let mut client = Cli::spawn_binary(
                if new_client { &new } else { &old },
                dir,
                "client",
                "client.yaml",
                &[],
                None,
            )?;
            let socks = client.ready(SOCKS_READY).await?;
            client.ready(HTTP_READY).await?;
            echo_flow(socks).await?;
        }
    }
    Ok(())
}

#[tokio::test]
async fn pq_tls_private_ml_dsa_h2_transfer() -> Result<()> {
    let f = Fixture::with_certificate(false, 4, &rcgen::PKCS_ML_DSA_65)?;
    let dir = f.directory.path();
    f.server_config(false)?;
    require_hybrid(&dir.join("server.yaml"))?;
    let mut server = Cli::start(dir, "server", "server.yaml")?;
    let address = server.ready(H2_SERVER_READY).await?;
    f.client_config("client.yaml", address, false, Fault::None)?;
    let path = dir.join("client.yaml");
    require_hybrid(&path)?;
    std::fs::write(
        &path,
        std::fs::read_to_string(&path)?.replace("browser_mimic", "rustls_default"),
    )?;
    let mut client = Cli::start(dir, "client", "client.yaml")?;
    let socks = client.ready(SOCKS_READY).await?;
    client.ready(HTTP_READY).await?;
    echo_flow(socks).await
}

#[tokio::test]
async fn pq_tls_auto_fallback_refuses_classical_h2() -> Result<()> {
    let f = Fixture::for_transport(false, 4)?;
    let dir = f.directory.path();
    let (listener, silent) = reserve_test_pair().await?;
    f.client_config("client.yaml", listener.local_addr()?, false, Fault::None)?;
    let path = dir.join("client.yaml");
    require_hybrid(&path)?;
    std::fs::write(
        &path,
        std::fs::read_to_string(&path)?.replace("quiche_h3: false", "auto_h3: true"),
    )?;
    let acceptor = peer_tls(&f, X25519)?;
    let mut client = Cli::start(dir, "client", "client.yaml")?;
    let socks = client.ready(SOCKS_READY).await?;
    client.ready(HTTP_READY).await?;
    let target = TcpListener::bind("127.0.0.1:0").await?;
    let peer = async {
        Ok::<_, anyhow::Error>(acceptor.accept(listener.accept().await?.0).await.is_err())
    };
    let ((_, status), rejected) = timeout(Duration::from_secs(10), async {
        tokio::try_join!(socks_connect(socks, target.local_addr()?), peer)
    })
    .await??;
    check_auto_probe(&silent).await?;
    ensure!(
        status != 0 && rejected,
        "automatic H2 fallback admitted a classical peer"
    );
    Ok(())
}

#[tokio::test]
async fn pq_tls_strict_server_refuses_classical_client() -> Result<()> {
    use rustls::pki_types::{pem::PemObject, CertificateDer};
    let f = Fixture::for_transport(false, 4)?;
    let dir = f.directory.path();
    let mut roots = rustls::RootCertStore::empty();
    roots.add(CertificateDer::from_pem_file(dir.join("ca.pem"))?)?;
    let mut provider = rustls::crypto::aws_lc_rs::default_provider();
    provider.kx_groups = vec![rustls::crypto::aws_lc_rs::kx_group::X25519];
    let mut classical = rustls::ClientConfig::builder_with_provider(Arc::new(provider))
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_root_certificates(roots)
        .with_no_client_auth();
    classical.alpn_protocols = vec![b"h2".to_vec()];
    let tls = tokio_rustls::TlsConnector::from(Arc::new(classical));
    f.server_config(false)?;
    for strict in [false, true] {
        if strict {
            require_hybrid(&dir.join("server.yaml"))?;
        }
        let mut server = Cli::start(dir, "server", "server.yaml")?;
        let addr = server.ready(H2_SERVER_READY).await?;
        let stream = TcpStream::connect(addr).await?;
        let handshake = timeout(
            Duration::from_secs(3),
            tls.connect("localhost".try_into()?, stream),
        )
        .await?;
        ensure!(
            handshake.is_err() == strict,
            "classical client received the wrong server policy"
        );
    }
    Ok(())
}
