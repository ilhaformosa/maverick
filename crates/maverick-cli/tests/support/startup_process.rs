//! Optional app endpoints for the single-association startup comparison.
//! The parent owns the SOCKS lease and keeps its UDP descriptor for socket
//! accounting. Each helper inherits that same connected socket on stdin.
//! A private Unix stream on stderr carries setup and verified times only.
use super::*;
use std::io::Read;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;

pub(super) struct Worker {
    child: Child,
    link: tokio::net::UnixStream,
    writer: bool,
    anchor: Instant,
    uncertainty: Duration,
}

impl Drop for Worker {
    fn drop(&mut self) {
        // The outer startup deadline also owns any unfinished helpers.
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

pub(super) async fn prepare(
    case: Case,
    app: &UdpSocket,
    targets: &[Target],
) -> Result<Vec<Worker>> {
    if !matches!(case.driver, Driver::Reader | Driver::Split) {
        return Ok(Vec::new());
    }
    ensure!(case.one_association && case.opening == Opening::Cold && targets.len() == TARGETS);
    let mut workers = Vec::new();
    for writer in [false, true] {
        if writer && case.driver != Driver::Split {
            break;
        }
        let (link, other) = UnixStream::pair()?;
        link.set_nonblocking(true)?;
        let link = tokio::net::UnixStream::from_std(link)?;
        let child = Command::new(std::env::current_exe()?)
            .args(["--ignored", "--exact", "bulk::startup_udp_endpoint"])
            .env("MAVERICK_STARTUP_WORKER", "1")
            .stdin(Stdio::from(app.as_fd().try_clone_to_owned()?))
            .stdout(Stdio::null())
            .stderr(Stdio::from(OwnedFd::from(other)))
            .spawn()?;
        let mut worker = Worker {
            child,
            link,
            writer,
            anchor: Instant::now(),
            uncertainty: Duration::ZERO,
        };
        worker
            .link
            .write_all(&[u8::from(writer), u8::from(case.spread)])
            .await?;
        for target in targets {
            worker
                .link
                .write_all(&target.socket.local_addr()?.port().to_be_bytes())
                .await?;
        }
        let mut reply = [0];
        worker.link.read_exact(&mut reply).await?;
        ensure!(reply == [1], "UDP helper not ready");
        // The helper reads its monotonic reference inside this round trip.
        // Use the midpoint and retain half the round trip as the error bound.
        // No wall-clock synchronization or cross-process Instant encoding.
        let before = Instant::now();
        worker.link.write_all(&[2]).await?;
        worker.link.read_exact(&mut reply).await?;
        worker.uncertainty =
            Duration::from_nanos(before.elapsed().as_nanos().div_ceil(2).try_into()?);
        worker.anchor = before + worker.uncertainty;
        ensure!(reply == [3], "UDP helper clock handshake failed");
        workers.push(worker);
    }
    Ok(workers)
}

type Timings = Vec<Vec<Option<u64>>>;

impl Worker {
    pub(super) async fn begin(&mut self, start: Instant) -> Result<()> {
        let offset: u64 = start.duration_since(self.anchor).as_nanos().try_into()?;
        self.link.write_all(&offset.to_be_bytes()).await?;
        Ok(())
    }

    pub(super) async fn finish(&mut self, start: Instant, records: &mut [Record]) -> Result<Value> {
        let mut data = Vec::new();
        self.link.read_to_end(&mut data).await?;
        ensure!(self.child.wait()?.success(), "isolated UDP endpoint failed");
        let (cpu, rows): (Value, Timings) = serde_json::from_slice(&data)?;
        ensure!(rows.len() == TARGETS);
        let to_time = |ns| start + Duration::from_nanos(ns);
        for (record, row) in records.iter_mut().zip(rows) {
            ensure!(row.len() == STRIDE && row[PRIME].is_none());
            if self.writer {
                record.retained = row[RETAINED].map(to_time);
                record.sent = row[..MESSAGES]
                    .iter()
                    .map(|ns| ns.map(to_time).context("missing UDP send"))
                    .collect::<Result<_>>()?;
            } else {
                record.replies = row.into_iter().map(|ns| ns.map(to_time)).collect();
            }
        }
        Ok(json!({"role":if self.writer {"sender"} else {"reader"},
            "clock_uncertainty_ns":self.uncertainty.as_nanos(),"cpu_ms":cpu}))
    }
}

pub(in crate::bulk) async fn run() -> Result<()> {
    ensure!(matches!(
        std::env::var("MAVERICK_STARTUP_WORKER").as_deref(),
        Ok("1")
    ));
    let mut link = UnixStream::from(std::io::stderr().as_fd().try_clone_to_owned()?);
    link.set_read_timeout(Some(Duration::from_secs(5)))?;
    let socket = std::net::UdpSocket::from(std::io::stdin().as_fd().try_clone_to_owned()?);
    ensure!(socket.local_addr()?.ip().is_loopback() && socket.peer_addr()?.ip().is_loopback());
    socket.set_nonblocking(true)?;
    let app = Arc::new(UdpSocket::from_std(socket)?);
    let mut input = [0; 2 + TARGETS * 2];
    link.read_exact(&mut input)?;
    let writer = input[0] == 1;
    let plan = Plan {
        stagger: input[1] == 1,
        ..Plan::STANDARD
    };
    let packets = Arc::new(
        input[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .enumerate()
            .map(|(i, port)| {
                packets_for(
                    i,
                    SocketAddr::from(([127, 0, 0, 1], u16::from_be_bytes(*port))),
                    SizeOrder::Fixed,
                )
            })
            .collect::<Packets>(),
    );
    let [before] = soak::process_clocks([std::process::id()])?;
    link.write_all(&[1])?;
    let mut byte = [0];
    link.read_exact(&mut byte)?;
    let anchor = Instant::now();
    link.write_all(&[3])?;
    ensure!(byte == [2]);
    let mut offset = [0; 8];
    link.read_exact(&mut offset)?;
    let start = anchor + Duration::from_nanos(u64::from_be_bytes(offset));
    let rows = if writer {
        let mut jobs = JoinSet::new();
        for i in 0..TARGETS {
            jobs.spawn(send_all(
                i,
                Arc::clone(&app),
                Arc::clone(&packets),
                start,
                Opening::Cold,
                plan,
            ));
        }
        let mut rows = vec![Vec::new(); TARGETS];
        while let Some(done) = jobs.join_next().await {
            let (i, record) = done??;
            let mut sent: Replies = record.sent.into_iter().map(Some).collect();
            sent.extend([None, record.retained]);
            rows[i] = sent;
        }
        rows
    } else {
        let deadline = start + LOAD + Duration::from_secs(1);
        tokio::spawn(receive(app, packets, 0..TARGETS, deadline, false))
            .await??
            .1
    };
    let [after] = soak::process_clocks([std::process::id()])?;
    let times: Timings = rows
        .into_iter()
        .map(|row| {
            row.into_iter()
                .map(|at| at.map(|t| t.duration_since(start).as_nanos() as u64))
                .collect()
        })
        .collect();
    link.write_all(&serde_json::to_vec(&(after.elapsed_ms(before), times))?)?;
    Ok(())
}
