//! One receiver per application socket, one echo task per target and a
//! separate producer per target. No per-packet lock or progress logging.
use super::*;
use window::{Pace, Trace, LATE_US, MESSAGES, SIZES};

const PRIME: usize = MESSAGES;
const RETAINED: usize = MESSAGES + 1;
const STRIDE: usize = MESSAGES + 2;
type Replies = Vec<Option<Instant>>;
type Echoes = Vec<Option<(Instant, Instant)>>;
type ExpiredRead = Option<(usize, Instant)>;

struct Target {
    socket: UdpSocket,
    packets: Vec<Vec<u8>>,
    warm: Option<(SocketAddr, u64)>,
}

pub(super) struct Endpoints {
    _leases: Vec<TcpStream>,
    apps: Vec<Arc<UdpSocket>>,
    targets: Arc<Vec<Target>>,
    opening: Opening,
}

#[derive(Default)]
pub(super) struct Record {
    sent: Vec<Instant>,
    primer: Option<Instant>,
    retained: Option<Instant>,
    echoes: Echoes,
    expired_target: ExpiredRead,
    replies: Replies,
}

// Count user-visible outstanding messages at the observed resume signal.
// These include missing messages and work in flight at any handoff. A
// later pause cannot supply a successful recovery for an earlier interval.
pub(super) fn resumption(records: &[Record], stops: &[[Instant; 3]]) -> Vec<Value> {
    let mut events = Vec::new();
    for (index, &[_due, _stop, resumed]) in stops.iter().enumerate() {
        let next = stops.get(index + 1).map(|t| t[1]);
        let mut pending = 0;
        let mut recovered = 0;
        let mut missing = 0;
        let mut first = None;
        let mut new_reply = None;
        for record in records {
            for (&sent, &reply) in record.sent.iter().zip(&record.replies) {
                if sent < resumed && reply.is_none_or(|at| at >= resumed) {
                    pending += 1;
                    missing += usize::from(reply.is_none());
                }
                let Some(at) = reply.filter(|&t| t >= resumed && next.is_none_or(|end| t < end))
                else {
                    continue;
                };
                first = Some(first.map_or(at, |earlier: Instant| earlier.min(at)));
                if sent < resumed {
                    recovered += 1;
                } else if at >= sent {
                    new_reply = Some(new_reply.map_or(at, |earlier: Instant| earlier.min(at)));
                }
            }
        }
        events.push(json!({"outstanding":pending, "returned":recovered,
            "missing_at_cutoff":missing, "first_reply_us":first.map(|t| us(t,resumed)),
            "first_new_reply_us":new_reply.map(|t| us(t,resumed))}));
    }
    events
}

fn primer_offset(opening: Opening, index: usize) -> Option<Duration> {
    match opening {
        Opening::Cold | Opening::Warm => None,
        Opening::Together => Some(Duration::ZERO),
        Opening::Staged => Some(Duration::from_millis(5 * index as u64)),
    }
}

fn locate(data: &[u8], priming: bool) -> Result<(usize, usize)> {
    let id = u32::from_be_bytes(data.get(..4).context("short UDP sequence")?.try_into()?) as usize;
    let (target, index) = (id / STRIDE, id % STRIDE);
    ensure!(
        target < TARGETS && (priming || index != PRIME),
        "unexpected UDP sequence"
    );
    Ok((target, index))
}

async fn send_all(
    index: usize,
    app: Arc<UdpSocket>,
    targets: Arc<Vec<Target>>,
    start: Instant,
    opening: Opening,
) -> Result<(usize, Record)> {
    let target = &targets[index];
    let send = async |n: usize| -> Result<Instant> {
        let wire = &target.packets[n];
        ensure!(app.send(wire).await? == wire.len(), "partial local request");
        Ok(Instant::now())
    };
    let mut record = Record {
        sent: Vec::with_capacity(MESSAGES),
        ..Record::default()
    };
    if let Some(offset) = primer_offset(opening, index) {
        sleep_until((start + offset).into()).await;
        record.primer = Some(send(PRIME).await?);
    }
    let pace = Pace::new(Plan::STANDARD, index, TARGETS, false);
    for i in 0..MESSAGES {
        if i.is_multiple_of(Plan::STANDARD.burst) {
            sleep_until(pace.due(start, i).into()).await;
        }
        record.sent.push(send(i).await?);
    }
    sleep_until((start + LOAD).into()).await;
    record.retained = Some(send(RETAINED).await?);
    Ok((index, record))
}

async fn echo(
    index: usize,
    targets: Arc<Vec<Target>>,
    deadline: Instant,
    priming: bool,
) -> Result<(usize, Echoes, ExpiredRead)> {
    let target = &targets[index];
    let mut peer = target.warm.map(|(addr, _)| addr);
    let mut got = vec![None; STRIDE];
    let mut expired = None;
    let mut buf = [0u8; 1201];
    for _ in 0..MESSAGES + 1 + usize::from(priming) {
        let Ok(res) =
            tokio::time::timeout_at(deadline.into(), target.socket.recv_from(&mut buf)).await
        else {
            break;
        };
        let (n, from) = res?;
        let arrived = Instant::now();
        let (owner, seq) = locate(&buf[..n], priming)?;
        ensure!(
            owner == index && got[seq].is_none() && buf[..n] == target.packets[seq][10..],
            "wrong, repeated or misrouted UDP request for target {index}"
        );
        ensure!(
            *peer.get_or_insert(from) == from,
            "target {index} saw the source socket change"
        );
        // A ready socket can win timeout_at even after its deadline.
        // Keep evidence of that read without generating a late echo.
        if arrived >= deadline {
            expired = Some((seq, arrived));
            break;
        }
        ensure!(
            target.socket.send_to(&buf[..n], from).await? == n,
            "partial UDP echo"
        );
        let back = Instant::now();
        got[seq] = Some((arrived, back));
        if back >= deadline {
            break;
        }
    }
    Ok((index, got, expired))
}

async fn receive(
    app: Arc<UdpSocket>,
    targets: Arc<Vec<Target>>,
    owners: std::ops::Range<usize>,
    deadline: Instant,
    priming: bool,
) -> Result<(usize, Vec<Replies>)> {
    let mut rows = vec![vec![None; STRIDE]; owners.len()];
    let mut buf = [0u8; 1211];
    for _ in 0..owners.len() * (MESSAGES + 1 + usize::from(priming)) {
        let Ok(res) = tokio::time::timeout_at(deadline.into(), app.recv(&mut buf)).await else {
            break;
        };
        let n = res?;
        let received = Instant::now();
        ensure!(n >= 14, "short SOCKS reply");
        let (owner, seq) = locate(&buf[10..n], priming)?;
        ensure!(
            owners.contains(&owner) && buf[..n] == targets[owner].packets[seq],
            "changed UDP reply or wrong association for target {owner}"
        );
        let at = &mut rows[owner - owners.start][seq];
        ensure!(at.is_none(), "duplicate UDP reply for target {owner}");
        *at = Some(received);
        if received >= deadline {
            break;
        }
    }
    Ok((owners.start, rows))
}

impl Endpoints {
    pub(super) async fn prepare(socks: SocketAddr, case: Case) -> Result<Self> {
        let mut leases = Vec::new();
        let mut apps = Vec::new();
        for _ in 0..if case.one_association { 1 } else { TARGETS } {
            let (lease, app) = native_udp::socks_udp(socks).await?;
            leases.push(lease);
            apps.push(Arc::new(app));
        }
        let mut targets = Vec::new();
        for i in 0..TARGETS {
            let socket = UdpSocket::bind("127.0.0.1:0").await?;
            let address = socket.local_addr()?;
            let packets = (0..STRIDE)
                .map(|n| {
                    let size = if n < MESSAGES {
                        SIZES[n % SIZES.len()]
                    } else {
                        4
                    };
                    let mut data = vec![0xa8; size];
                    data[..4].copy_from_slice(&((i * STRIDE + n) as u32).to_be_bytes());
                    native_udp::packet(address, &data)
                })
                .collect();
            targets.push(Target {
                socket,
                packets,
                warm: None,
            });
        }
        if case.opening == Opening::Warm {
            // A quiet preflight completes one verified round trip per
            // target before bulk starts. Keep those exact sockets for recovery.
            for (i, target) in targets.iter_mut().enumerate() {
                let app = &apps[i % apps.len()];
                let wire = &target.packets[PRIME];
                let mut buf = [0u8; 64];
                let started = Instant::now();
                ensure!(app.send(wire).await? == wire.len());
                let (n, peer) = target.socket.recv_from(&mut buf).await?;
                ensure!(buf[..n] == wire[10..], "wrong quiet primer");
                ensure!(target.socket.send_to(&buf[..n], peer).await? == n);
                let n = app.recv(&mut buf).await?;
                ensure!(buf[..n] == wire[..], "wrong quiet reply");
                target.warm = Some((peer, us(Instant::now(), started)));
            }
        }
        Ok(Self {
            _leases: leases,
            apps,
            targets: Arc::new(targets),
            opening: case.opening,
        })
    }

    // Only use this after measure() and the fresh recovery exchange pass.
    pub(super) fn verified_probe_count(&self) -> u64 {
        let per_target = 1 + u64::from(self.opening != Opening::Cold);
        per_target * TARGETS as u64 + 1
    }

    pub(super) async fn measure(&self, start: Instant) -> Result<Vec<Record>> {
        let deadline = start + LOAD + Duration::from_secs(1);
        let priming = primer_offset(self.opening, 0).is_some();
        let mut readers = JoinSet::new();
        let mut echoes = JoinSet::new();
        let mut writers = JoinSet::new();
        for (i, app) in self.apps.iter().enumerate() {
            let owners = if self.apps.len() == 1 {
                0..TARGETS
            } else {
                i..i + 1
            };
            readers.spawn(receive(
                Arc::clone(app),
                Arc::clone(&self.targets),
                owners,
                deadline,
                priming,
            ));
        }
        for i in 0..TARGETS {
            echoes.spawn(echo(i, Arc::clone(&self.targets), deadline, priming));
            writers.spawn(send_all(
                i,
                Arc::clone(&self.apps[i % self.apps.len()]),
                Arc::clone(&self.targets),
                start,
                self.opening,
            ));
        }
        let mut records: Vec<_> = (0..TARGETS).map(|_| Record::default()).collect();
        while let Some(job) = writers.join_next().await {
            let (i, sent) = job??;
            records[i] = sent;
        }
        while let Some(job) = echoes.join_next().await {
            let (i, got, expired) = job??;
            records[i].echoes = got;
            records[i].expired_target = expired;
        }
        while let Some(job) = readers.join_next().await {
            let (offset, rows) = job??;
            for (i, row) in rows.into_iter().enumerate() {
                records[offset + i].replies = row;
            }
        }
        Ok(records)
    }

    pub(super) fn audit(&self, records: &[Record], start: Instant) -> Result<(bool, Vec<Value>)> {
        ensure!(records.len() == TARGETS);
        let mut valid = true;
        let mut targets = Vec::with_capacity(TARGETS);
        for (index, record) in records.iter().enumerate() {
            let (ok, mut row) = record.audit(index, start, self.opening)?;
            let app = index % self.apps.len();
            row["app"] = json!(app);
            if !ok {
                row["endpoint_socket_drops"] = json!(window::endpoint_drops(
                    &self.targets[index].socket,
                    &self.apps[app]
                ));
            }
            valid &= ok;
            targets.push(row);
        }
        Ok((valid, targets))
    }

    pub(super) fn summarize(&self, records: Vec<Record>, start: Instant) -> Result<Value> {
        let mut sends = Vec::with_capacity(TARGETS * MESSAGES);
        let mut rows = Vec::new();
        for (i, record) in records.into_iter().enumerate() {
            let app = i % self.apps.len();
            let (row, stamps) =
                record.describe(start, i, &self.targets[i], &self.apps[app], self.opening)?;
            rows.push(json!({"target":i,"app":app,"udp":row}));
            sends.extend(stamps);
        }
        sends.sort_unstable();
        Ok(
            json!({"samples":rows,"associations":self.apps.len(),"opening":format!("{:?}",self.opening),
            "app_buffer_bytes":socket2::SockRef::from(self.apps[0].as_ref()).recv_buffer_size()?,
            "target_buffer_bytes":socket2::SockRef::from(&self.targets[0].socket).recv_buffer_size()?,
            "peak_sends_1ms":window::peak_sends(&sends,Duration::from_millis(1)),
            "peak_sends_10ms":window::peak_sends(&sends,Duration::from_millis(10))}),
        )
    }
}

impl Record {
    // Keep the workload deadline, the actual recovery send and the final
    // receive cutoff separate. A stalled sender cannot extend the load.
    fn audit(&self, index: usize, start: Instant, opening: Opening) -> Result<(bool, Value)> {
        ensure!(
            self.sent.len() == MESSAGES
                && self.echoes.len() == STRIDE
                && self.replies.len() == STRIDE
        );
        let end = start + LOAD;
        let cutoff = end + Duration::from_secs(1);
        let probe = |n: usize, sent: Option<Instant>| {
            let response = self.replies[n];
            let echo = self.echoes[n];
            if self.expired_target.is_some_and(|(seq, _)| seq == n)
                || sent.is_some_and(|t| t >= cutoff)
                || echo.is_some_and(|(a, b)| a >= cutoff || b >= cutoff)
                || response.is_some_and(|t| t >= cutoff)
            {
                "expired"
            } else if sent.is_none() {
                "missing_send"
            } else if echo.is_none() {
                "missing_target"
            } else if response.is_none() {
                "missing_reply"
            } else if n == RETAINED
                && [sent, echo.map(|(a, _)| a), response]
                    .into_iter()
                    .flatten()
                    .any(|t| t < end)
            {
                "early"
            } else {
                "verified"
            }
        };
        let primer = primer_offset(opening, index).map(|_| probe(PRIME, self.primer));
        let retained = probe(RETAINED, self.retained);
        let issued = self
            .sent
            .iter()
            .filter(|&&t| (start..end).contains(&t))
            .count();
        let replies = &self.replies[..MESSAGES];
        let targets = &self.echoes[..MESSAGES];
        let within = replies
            .iter()
            .flatten()
            .filter(|&&t| (start..end).contains(&t))
            .count();
        let tail = replies
            .iter()
            .flatten()
            .filter(|&&t| (end..cutoff).contains(&t))
            .count();
        let before_marker = replies
            .iter()
            .flatten()
            .filter(|&&t| self.retained.is_some_and(|at| t < at))
            .count();
        let expired_echo = self
            .echoes
            .iter()
            .position(|v| v.is_some_and(|(_, t)| t >= cutoff));
        let expired_reply = self
            .replies
            .iter()
            .position(|v| v.is_some_and(|t| t >= cutoff));
        let valid = issued == MESSAGES
            && within > 0
            && self.expired_target.is_none()
            && expired_echo.is_none()
            && expired_reply.is_none()
            && retained == "verified"
            && primer.is_none_or(|p| p == "verified");
        Ok((
            valid,
            json!({"target":index,"valid":valid,"sent_in_window":issued,
            "at_target":targets.iter().flatten().filter(|(at,_)| *at<cutoff).count(),
            "target_sent":targets.iter().flatten().filter(|(_,back)| *back<cutoff).count(),
            "in_load":within,"in_tail":tail,"before_retained":before_marker,
            "retained_sent_us":self.retained.map(|t|us(t,start)),
            "primer":primer,"retained":retained,"expired_target":self.expired_target.map(|(seq,_)|seq),
            "expired_echo":expired_echo,"expired_reply":expired_reply,
            "expired_target_us":self.expired_target.map(|(_,at)|us(at,start)),
            "expired_echo_us":expired_echo.and_then(|n|self.echoes[n].map(|(_,at)|us(at,start))),
            "expired_reply_us":expired_reply.and_then(|n|self.replies[n].map(|at|us(at,start)))}),
        ))
    }

    fn probe(&self, start: Instant, n: usize, due: Instant, sent: Instant) -> Result<[u64; 5]> {
        let (received, back) = self.echoes[n].context("probe never reached target")?;
        let reply = self.replies[n].context("probe reply never reached application")?;
        Ok([due, sent, received, back, reply].map(|at| us(at, start)))
    }

    fn describe(
        mut self,
        start: Instant,
        index: usize,
        target: &Target,
        app: &UdpSocket,
        opening: Opening,
    ) -> Result<(Value, Vec<Instant>)> {
        ensure!(
            self.sent.len() == MESSAGES
                && self.echoes.len() == STRIDE
                && self.replies.len() == STRIDE
        );
        let prime = if let Some(offset) = primer_offset(opening, index) {
            Some(
                self.probe(
                    start,
                    PRIME,
                    start + offset,
                    self.primer.context("missing primer")?,
                )
                .with_context(|| format!("primer for target {index}"))?,
            )
        } else {
            None
        };
        let checked = self.retained.context("missing retained probe")?;
        ensure!(
            self.replies[..MESSAGES]
                .iter()
                .flatten()
                .any(|&t| (start..start + LOAD).contains(&t)),
            "target {index} had no verified pressure exchange in load"
        );
        let retained = self
            .probe(start, RETAINED, start + LOAD, checked)
            .with_context(|| format!("retained UDP target {index}"))?;
        self.echoes.truncate(MESSAGES);
        self.replies.truncate(MESSAGES);
        let mut first_quarter = [0usize; 3];
        let mut inversions = [0usize; 2];
        for (i, &sent) in self.sent.iter().enumerate() {
            if let Some((arrived, back)) = self.echoes[i] {
                inversions[0] += usize::from(arrived < sent);
                inversions[1] += usize::from(self.replies[i].is_some_and(|t| t < back));
            }
            if i < 250 {
                match self.replies[i] {
                    None => first_quarter[0] += 1,
                    Some(t) if t < sent => first_quarter[2] += 1,
                    Some(t) if us(t, sent) > LATE_US => first_quarter[1] += 1,
                    _ => {}
                }
            }
        }
        let trace = Trace {
            sent: self.sent,
            received: self.echoes,
            replies: self.replies,
        };
        let pace = Pace::new(Plan::STANDARD, index, TARGETS, false);
        let (mut row, stamps) = window::summarize(
            start,
            (index * STRIDE) as u32,
            pace,
            || window::endpoint_drops(&target.socket, app),
            trace,
        )?;
        row["first_250"] = json!({"missing":first_quarter[0],"late":first_quarter[1],
            "rtt_samples":250-first_quarter[0]-first_quarter[2]});
        row["inversions"] = json!(inversions);
        row["quiet_rtt_us"] = json!(target.warm.map(|(_, rtt)| rtt));
        row["primer_us"] = json!(prime);
        row["retained_us"] = json!(retained);
        Ok((row, stamps))
    }
}

#[test]
fn separate_control_markers_from_pressure_and_preserve_all_offsets() -> Result<()> {
    for i in 0..TARGETS {
        let id = |seq: usize| ((i * STRIDE + seq) as u32).to_be_bytes();
        ensure!(locate(&id(0), false)? == (i, 0));
        ensure!(locate(&id(MESSAGES - 1), true)? == (i, MESSAGES - 1));
        ensure!(locate(&id(PRIME), false).is_err());
        ensure!(locate(&id(PRIME), true)? == (i, PRIME));
        ensure!(locate(&id(RETAINED), false)? == (i, RETAINED));
        ensure!(primer_offset(Opening::Staged, i).unwrap() < WARM);
        ensure!(primer_offset(Opening::Together, i) == Some(Duration::ZERO));
        ensure!(primer_offset(Opening::Cold, i).is_none());
    }
    ensure!(locate(&u32::MAX.to_be_bytes(), true).is_err() && locate(&[0; 3], false).is_err());
    Ok(())
}

#[test]
fn marker_and_pressure_deadlines_are_distinct() -> Result<()> {
    let start = Instant::now();
    let end = start + LOAD;
    let cutoff = end + Duration::from_secs(1);
    let retained = end + Duration::from_millis(10);
    let mut r = Record {
        sent: vec![start + WARM; MESSAGES],
        primer: Some(start),
        retained: Some(retained),
        echoes: vec![Some((start + WARM, start + WARM)); STRIDE],
        replies: vec![Some(end); STRIDE],
        ..Record::default()
    };
    r.echoes[RETAINED] = Some((retained, retained));
    r.replies[RETAINED] = Some(retained);
    r.replies[PRIME] = Some(start + WARM);
    let audit = |r: &Record| r.audit(0, start, Opening::Together);
    let (ok, counts) = audit(&r)?;
    ensure!(
        !ok && counts["in_load"] == 0
            && counts["in_tail"] == MESSAGES
            && counts["before_retained"] == MESSAGES
    );
    r.replies[0] = Some(end - Duration::from_nanos(1));
    ensure!(audit(&r)?.0);
    r.replies[RETAINED] = Some(cutoff);
    let (ok, row) = audit(&r)?;
    ensure!(!ok && row["retained"] == "expired");
    r.replies[RETAINED] = None;
    ensure!(audit(&r)?.1["retained"] == "missing_reply");
    r.replies[RETAINED] = Some(retained);
    r.echoes[PRIME] = None;
    r.replies[PRIME] = None;
    ensure!(audit(&r)?.1["primer"] == "missing_target");
    r.expired_target = Some((PRIME, cutoff));
    ensure!(audit(&r)?.1["primer"] == "expired");
    r.expired_target = None;
    r.replies[1] = Some(cutoff);
    let (ok, row) = r.audit(0, start, Opening::Cold)?;
    ensure!(!ok && row["expired_reply"] == 1 && row["in_tail"] == MESSAGES - 2);
    Ok(())
}

#[test]
fn resume_distinguishes_backlog_new_sends_and_a_later_pause() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let marks = [[start, start, at(10)], [at(20), at(20), at(30)]];
    let record = Record {
        sent: vec![at(1), at(2), at(3), at(4), at(11), at(18)],
        replies: vec![
            Some(at(9)),
            Some(at(10)),
            None,
            Some(at(20)),
            Some(at(14)),
            Some(at(34)),
            Some(at(32)),
        ],
        ..Record::default()
    };
    assert_eq!(
        resumption(&[record], &marks),
        vec![
            json!({"outstanding":3,"returned":1,"missing_at_cutoff":1,"first_reply_us":0,"first_new_reply_us":4000}),
            json!({"outstanding":2,"returned":1,"missing_at_cutoff":1,"first_reply_us":4000,"first_new_reply_us":null}),
        ]
    );
}
