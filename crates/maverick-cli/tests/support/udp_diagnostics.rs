use super::native_udp::{packet, socks_udp};
use super::*;
use tokio::net::UdpSocket;

#[derive(Clone, Copy)]
enum Expected {
    OpenFailed,
    Replies(&'static str),
    SilentTarget(&'static str),
}

struct DiagnosticCase {
    name: &'static str,
    settings: &'static str,
    allowed: &'static str,
    expected: Expected,
    fault: Fault,
}

pub(super) async fn next_event(events: &mut mpsc::UnboundedReceiver<String>) -> Result<String> {
    timeout(Duration::from_secs(8), events.recv())
        .await
        .context("timed out waiting for a SOCKS UDP diagnostic")?
        .context("CLI exited before its diagnostic")
}

// Distinguish cases even when their lengths and selected carriers agree.
// The test marker identifies synthetic content only, never a sending peer.
fn numbered_upload(expected: Expected, round: u64, index: u8) -> Vec<u8> {
    // Both fixed H2 and an eligible fallback can carry a first packet
    // larger than the native H3 ceiling.
    let mut upload = if matches!(expected, Expected::Replies("h2_reliable")) {
        vec![7; 1201]
    } else {
        b"synthetic upload".to_vec()
    };
    upload[..8].copy_from_slice(&round.to_be_bytes());
    upload[8] = index;
    upload
}

fn matches_upload(read: &[u8], known: &[u8], capacity: usize) -> bool {
    // A full receive buffer can hide a longer datagram.
    read.len() < capacity && read == known
}

async fn first_upload(
    target: &UdpSocket,
    expected: &[u8],
    earlier: &[Vec<u8>],
    buffer: &mut [u8],
) -> Result<SocketAddr> {
    let (size, peer) = target.recv_from(buffer).await?;
    let first = &buffer[..size];
    if matches_upload(first, expected, buffer.len()) {
        return Ok(peer);
    }

    // The first mismatch is final. Observe at most one more datagram inside
    // the case deadline, without replying, retrying or logging either peer.
    let shape = if first.is_empty() {
        "empty"
    } else if first == expected {
        "full_buffer"
    } else if expected.starts_with(first) {
        "short_prefix"
    } else if first.starts_with(expected) {
        "extra_bytes"
    } else {
        "different"
    };
    // Report only the one-based position from our own table. Never use
    // an index decoded from an unrecognized datagram.
    let content = match earlier
        .iter()
        .position(|upload| matches_upload(first, upload, buffer.len()))
    {
        Some(i) => format!("other_case_{}", i + 1),
        None => "unknown".to_owned(),
    };
    let next = match timeout(Duration::from_millis(100), target.recv_from(buffer)).await {
        Ok(Ok((n, source))) => format!(
            "matches={} same_sender={}",
            matches_upload(&buffer[..n], expected, buffer.len()),
            source == peer
        ),
        Ok(Err(_)) => "receive_error".to_owned(),
        Err(_) => "not_seen_in_100ms".to_owned(),
    };
    bail!(
        "unexpected first UDP upload: expected={} read={size} buffer_full={} shape={shape} content={content} next={next}",
        expected.len(),
        size == buffer.len()
    )
}

impl DiagnosticCase {
    fn event(&self, id: u64, stage: &str, carrier: &str, reply: &str) -> String {
        format!(
            "{id} stage={stage} allowed={} carrier={carrier} target_reply={reply}",
            self.allowed
        )
    }

    async fn run(
        &self,
        fixture: &Fixture,
        server: SocketAddr,
        upload: &[u8],
        earlier: &[Vec<u8>],
    ) -> Result<()> {
        let filename = format!("{}.yaml", self.name);
        fixture.client_config(&filename, server, true, self.fault)?;
        let path = fixture.directory.path().join(&filename);
        let yaml = std::fs::read_to_string(&path)?;
        ensure!(yaml.contains("  quiche_h3: true"));
        std::fs::write(path, yaml.replace("  quiche_h3: true", self.settings))?;
        let (send, mut events) = mpsc::unbounded_channel();
        let mut client = Cli::spawn(
            fixture.directory.path(),
            "client",
            &filename,
            &["--diagnose-udp"],
            Some(send),
        )?;
        let socks = client.ready(SOCKS_READY).await?;
        client.ready(HTTP_READY).await?;
        let (control, local) = socks_udp(socks).await?;
        let target = UdpSocket::bind("127.0.0.1:0").await?;
        let wire = packet(target.local_addr()?, upload);
        let sent = local.send(&wire).await?;
        ensure!(
            sent == wire.len(),
            "short SOCKS UDP send: sent={sent} expected={}",
            wire.len()
        );
        ensure!(
            next_event(&mut events).await? == self.event(1, "opening", "unknown", "not_observed"),
            "incorrect opening diagnostic"
        );
        let mut buffer = [0; 1280];
        let carrier = match self.expected {
            Expected::Replies(carrier) | Expected::SilentTarget(carrier) => carrier,
            Expected::OpenFailed => {
                ensure!(
                    next_event(&mut events).await?
                        == self.event(1, "open_failed", "unknown", "not_observed"),
                    "failed session reported admission or receipt"
                );
                ensure!(
                    matches!(target.try_recv(&mut buffer), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock)
                );
                return Ok(());
            }
        };
        ensure!(
            next_event(&mut events).await? == self.event(1, "admitted", carrier, "not_observed"),
            "incorrect admitted carrier"
        );
        let peer = first_upload(&target, upload, earlier, &mut buffer).await?;

        // Two overlapping fixed-target sessions: the first target stays silent
        // while the second returns an empty datagram.
        if matches!(self.expected, Expected::SilentTarget(_)) {
            let second = UdpSocket::bind("127.0.0.1:0").await?;
            local
                .send(&packet(second.local_addr()?, b"second target"))
                .await?;
            ensure!(
                next_event(&mut events).await?
                    == self.event(2, "opening", "unknown", "not_observed")
            );
            ensure!(
                next_event(&mut events).await?
                    == self.event(2, "admitted", carrier, "not_observed")
            );
            let (size, second_peer) = second.recv_from(&mut buffer).await?;
            ensure!(&buffer[..size] == b"second target");
            second.send_to(b"", second_peer).await?;
            let n = local.recv(&mut buffer).await?;
            ensure!(buffer[..n] == packet(second.local_addr()?, b""));
            ensure!(
                next_event(&mut events).await? == self.event(2, "first_reply", carrier, "observed")
            );
            drop(control);
            let ends = [
                next_event(&mut events).await?,
                next_event(&mut events).await?,
            ];
            ensure!(
                ends.contains(&self.event(1, "ended", carrier, "not_observed"))
                    && ends.contains(&self.event(2, "ended", carrier, "observed"))
            );
            return Ok(());
        }

        for (i, response) in [b"first".as_slice(), b"second"].into_iter().enumerate() {
            if i != 0 {
                local.send(&packet(target.local_addr()?, b"again")).await?;
                let (size, from) = target.recv_from(&mut buffer).await?;
                ensure!(&buffer[..size] == b"again");
                target.send_to(response, from).await?;
            } else {
                target.send_to(response, peer).await?;
            }
            let n = local.recv(&mut buffer).await?;
            ensure!(buffer[..n] == packet(target.local_addr()?, response));
            if i == 0 {
                ensure!(
                    next_event(&mut events).await?
                        == self.event(1, "first_reply", carrier, "observed")
                );
            }
        }
        drop(control);
        ensure!(
            next_event(&mut events).await? == self.event(1, "ended", carrier, "observed"),
            "expected one first-reply event per session"
        );
        Ok(())
    }
}

#[tokio::test]
async fn a_later_expected_upload_never_hides_the_first_mismatch() -> Result<()> {
    let target = UdpSocket::bind("127.0.0.1:0").await?;
    let destination = target.local_addr()?;
    let one = UdpSocket::bind("127.0.0.1:0").await?;
    let two = UdpSocket::bind("127.0.0.1:0").await?;
    let repeated = [7; 1201];
    let route = Expected::Replies("h2_reliable");
    let earlier = [
        numbered_upload(Expected::Replies("h3_native"), 11, 1),
        numbered_upload(route, 11, 2),
    ];
    let current = numbered_upload(route, 11, 6);
    let stale = numbered_upload(route, 10, 2);
    let wanted = current.as_slice();
    let prior = earlier[1].as_slice();
    for (first, expected, same, shape, content) in [
        (
            &repeated[..1200],
            &repeated[..],
            true,
            "short_prefix",
            "unknown",
        ),
        (&[8; 1201][..], &repeated[..], false, "different", "unknown"),
        (
            earlier[0].as_slice(),
            wanted,
            true,
            "different",
            "other_case_1",
        ),
        (prior, wanted, false, "different", "other_case_2"),
        (&prior[..1200], wanted, true, "different", "unknown"),
        (stale.as_slice(), wanted, false, "different", "unknown"),
    ] {
        one.send_to(first, destination).await?;
        // Establish which datagram reached the target first, including
        // when the two senders are different.
        let (size, sender) =
            timeout(Duration::from_secs(2), target.peek_from(&mut [0; 1280])).await??;
        ensure!(size == first.len() && sender == one.local_addr()?);
        let next = if same { &one } else { &two };
        next.send_to(expected, destination).await?;
        let error = first_upload(&target, expected, &earlier, &mut [0; 1280])
            .await
            .err()
            .context("a correct second upload must not rescue a wrong first one")?;
        ensure!(
            error.to_string() == format!(
                "unexpected first UDP upload: expected=1201 read={} buffer_full=false shape={shape} content={content} next=matches=true same_sender={same}",
                first.len()
            ),
            "unexpected diagnostic fields"
        );
    }
    Ok(())
}

#[test]
fn upload_identity_requires_a_complete_untruncated_datagram() {
    for (route, length) in [
        (Expected::Replies("h2_reliable"), 1201),
        (Expected::Replies("h3_native"), 16),
    ] {
        let upload = numbered_upload(route, 11, 1);
        assert_eq!(upload.len(), length);
        assert!(matches_upload(&upload, &upload, 1280));
        assert!(!matches_upload(&upload, &upload, length));
        assert!(!matches_upload(
            &upload,
            &numbered_upload(route, 11, 2),
            1280
        ));
        let mut changed = upload.clone();
        changed[length - 1] ^= 1;
        assert!(!matches_upload(&changed, &upload, 1280));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cli_diagnose_udp_observes_admission_and_target_replies() -> Result<()> {
    let fixture = Fixture::for_transport(true, 16)?;
    let mut config = selection::server_config(&fixture)?;
    let (h3, tcp_guard) = selection::server_with_guard(config.clone(), TcpListener::bind).await?;
    config.advanced.quiche_h3 = false;
    let (h2, _silent_udp) = selection::server_with_guard(config, UdpSocket::bind).await?;
    let auto = "  auto_h3: true\n  udp_policy: allow_reliable";
    let round = rand::random::<u64>();
    let mut earlier = Vec::new();
    for (server, case) in [
        (
            h3.local_addr,
            DiagnosticCase {
                name: "healthy-auto",
                settings: auto,
                allowed: "h3_native,h2_reliable",
                expected: Expected::Replies("h3_native"),
                fault: Fault::None,
            },
        ),
        (
            h2.local_addr,
            DiagnosticCase {
                name: "fallback",
                settings: auto,
                allowed: "h3_native,h2_reliable",
                expected: Expected::Replies("h2_reliable"),
                fault: Fault::None,
            },
        ),
        (
            h2.local_addr,
            DiagnosticCase {
                name: "native-required",
                settings: "  auto_h3: true\n  udp_policy: native_required",
                allowed: "h3_native",
                expected: Expected::OpenFailed,
                fault: Fault::None,
            },
        ),
        (
            h3.local_addr,
            DiagnosticCase {
                name: "wrong-pin",
                settings: auto,
                allowed: "h3_native,h2_reliable",
                expected: Expected::OpenFailed,
                fault: Fault::Pin,
            },
        ),
        (
            h3.local_addr,
            DiagnosticCase {
                name: "fixed-h3-silent",
                settings: "  quiche_h3: true\n  udp_policy: allow_reliable",
                allowed: "h3_native",
                expected: Expected::SilentTarget("h3_native"),
                fault: Fault::None,
            },
        ),
        (
            h2.local_addr,
            DiagnosticCase {
                name: "fixed-reliable",
                settings: "  udp_policy: allow_reliable",
                allowed: "h2_reliable",
                expected: Expected::Replies("h2_reliable"),
                fault: Fault::None,
            },
        ),
        (
            h3.local_addr,
            DiagnosticCase {
                name: "auto-omitted",
                settings: "  auto_h3: true",
                allowed: "h3_native",
                expected: Expected::Replies("h3_native"),
                fault: Fault::None,
            },
        ),
        (
            h2.local_addr,
            DiagnosticCase {
                name: "legacy",
                settings: "",
                allowed: "h2_legacy",
                expected: Expected::Replies("h2_legacy"),
                fault: Fault::None,
            },
        ),
    ] {
        let upload = numbered_upload(case.expected, round, u8::try_from(earlier.len() + 1)?);
        timeout(
            Duration::from_secs(20),
            case.run(&fixture, server, &upload, &earlier),
        )
        .await
        .context(case.name)?
        .with_context(|| case.name)?;
        earlier.push(upload);
    }
    ensure!(
        timeout(Duration::from_millis(80), tcp_guard.accept())
            .await
            .is_err(),
        "unexpected H2 connection on H3 test port"
    );
    // No flag: exercise an actual exchange and drain the reader before checking
    // that the ordinary CLI emitted no session observations.
    let (send, mut events) = mpsc::unbounded_channel();
    let mut ordinary = Cli::spawn(
        fixture.directory.path(),
        "client",
        "legacy.yaml",
        &[],
        Some(send),
    )?;
    timeout(Duration::from_secs(8), async {
        let socks = ordinary.ready(SOCKS_READY).await?;
        ordinary.ready(HTTP_READY).await?;
        let (_control, local) = socks_udp(socks).await?;
        let target = UdpSocket::bind("127.0.0.1:0").await?;
        local
            .send(&packet(target.local_addr()?, b"ordinary"))
            .await?;
        let mut buffer = [0; 128];
        let (n, peer) = target.recv_from(&mut buffer).await?;
        ensure!(&buffer[..n] == b"ordinary");
        target.send_to(b"reply", peer).await?;
        let n = local.recv(&mut buffer).await?;
        ensure!(buffer[..n] == packet(target.local_addr()?, b"reply"));
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("ordinary CLI timed out")??;
    drop(ordinary);
    ensure!(
        events.recv().await.is_none(),
        "ordinary CLI emitted UDP diagnostics"
    );
    h3.shutdown().await?;
    h2.shutdown().await
}
