//! State for one bidirectional HTTP/3 request. Keep all waits local to the
//! request. A stalled consumer must not block the connection's packet loop.
use super::*;
use crate::datagram::READY_BURST;
use std::pin::Pin;
use std::task::{Context as TaskContext, Poll};

type Wake = Pin<Box<dyn Future<Output = ()> + Send>>;

pub(super) struct Request {
    pub id: u64,
    pub headers: bool,
    pub readable: bool,
    pub peer_fin: bool,
    pub reset: bool,
    pub datagram_limit: Option<usize>,
    response_pending: bool,
    opening_left: u8,
    can_send: bool,
    wire_in: BytesMut,
    pending_delivery: Option<Wake>,
    eof_delivered: bool,
    receiver_closed: Wake,
    // Drop both cloned inbound senders before the transport publishes
    // the end of this request to a blocked target writer.
    pub app: TransportChannel,
    receiver_done: bool,
    wire_out: Bytes,
    queued_terminal: Option<h3_channel::WireFrame>,
    end_out: bool,
    fin_sent: bool,
    datagrams_open: bool,
    large_tcp: bool,
    pub offered: u64,
    key: u64,
    pub study_conn: usize,
    born: u64,
    side: bool,
    prepared: Vec<[u64; 18]>,
    read_times: [u64; 2],
    returns: Vec<Arc<AtomicU64>>,
    pub counts: Option<Arc<[AtomicU64; 5]>>,
    wait: [u64; 10],
    incoming: Vec<[u64; 3]>,
    tracking: bool,
}

pub(super) enum Action {
    Frame(Option<(h3_channel::WireFrame, bool)>),
    Datagram(Option<Bytes>),
    Delivered,
    ReceiverClosed,
}

impl Request {
    pub fn new(id: u64, app: TransportChannel, server: bool) -> Self {
        let inbound = app.inbound.clone();
        Self {
            id,
            app,
            headers: false,
            readable: false,
            peer_fin: false,
            reset: false,
            datagram_limit: None,
            response_pending: false,
            opening_left: if cfg!(target_os = "macos") && server {
                2
            } else {
                0
            },
            can_send: !server,
            wire_in: BytesMut::new(),
            pending_delivery: None,
            eof_delivered: false,
            receiver_closed: Box::pin(async move { inbound.closed().await }),
            receiver_done: false,
            wire_out: Bytes::new(),
            queued_terminal: None,
            end_out: false,
            fin_sent: false,
            datagrams_open: true,
            large_tcp: false,
            offered: 0,
            key: 0,
            study_conn: 0,
            born: if h3_channel::study_enabled() {
                h3_channel::sample_us()
            } else {
                0
            },
            side: server,
            prepared: Vec::new(),
            read_times: [0; 2],
            returns: Vec::new(),
            counts: None,
            wait: [0; 10],
            incoming: Vec::new(),
            tracking: false,
        }
    }

    pub fn on_headers(&mut self, server: bool, accepted: bool) {
        if self.headers || !accepted {
            self.reset = true;
        } else {
            self.headers = true;
            self.response_pending = server;
        }
    }

    fn accepts_datagrams(&self) -> bool {
        self.datagrams_open && self.can_send && !self.fin_sent
    }

    // Only take an existing burst from an admitted association. Leave
    // sparse traffic, pending control and closure to the normal poll.
    pub fn take_queued_datagram(&mut self, server: bool) -> Option<Bytes> {
        if !self.accepts_datagrams()
            || self.app.datagrams.outbound.len() < READY_BURST
            || self.reset
            || !self.headers
            || self.datagram_limit.is_none()
            || self.peer_fin
            || self.end_out
            || !self.wire_out.is_empty()
            || !self.app.outbound.is_empty()
            || self.app.outbound.is_closed()
            || (!server && self.app.inbound.is_closed())
            || !self.app.datagrams.enabled.load(Ordering::Acquire)
        {
            return None;
        }
        self.app.datagrams.outbound.try_recv().ok()
    }

    // The driver is the only consumer. Observe an occupied channel
    // only while its output slot is empty. Never reserve or take a frame.
    fn observe_ready(&mut self) -> bool {
        if self.born == 0
            || self.prepared.len() >= 8
            || !self.can_send
            || self.end_out
            || !self.wire_out.is_empty()
            || self.reset
            || self.queued_terminal.is_some()
            || self.app.outbound.is_empty()
        {
            return false;
        }
        if self.wait[0] == 0 {
            self.wait[0] = h3_channel::sample_us();
            if let Some(counts) = &self.counts {
                for (dst, value) in self.wait[5..].iter_mut().zip(counts.iter()) {
                    *dst = value.load(Ordering::Relaxed);
                }
            }
        }
        true
    }

    pub fn observe_skip(&mut self, first: bool) {
        if self.observe_ready() {
            self.wait[2] += 1;
            self.wait[3] += u64::from(first);
        }
    }

    // Keep the closed and backpressure futures registered across select!
    // iterations. Recreating a pending reservation would lose its wakeup.
    pub fn poll_app(
        &mut self,
        cx: &mut TaskContext<'_>,
        server: bool,
        datagram_space: bool,
    ) -> Poll<Action> {
        if !self.receiver_done
            && (!server || self.fin_sent)
            && self.receiver_closed.as_mut().poll(cx).is_ready()
        {
            return Poll::Ready(Action::ReceiverClosed);
        }
        if let Some(pending) = &mut self.pending_delivery {
            if pending.as_mut().poll(cx).is_ready() {
                return Poll::Ready(Action::Delivered);
            }
        }
        if self.wire_out.is_empty() && !self.end_out {
            if let Some(frame) = self.queued_terminal.take() {
                return Poll::Ready(Action::Frame(Some((frame, true))));
            }
            let before = if self.observe_ready() {
                self.wait[4] += 1;
                h3_channel::sample_us()
            } else {
                0
            };
            if let Poll::Ready(frame) = self.app.outbound.poll_recv(cx) {
                if self.born != 0 && self.prepared.len() < 8 {
                    self.read_times = [before, h3_channel::sample_us()];
                }
                return Poll::Ready(Action::Frame(frame));
            }
        } else if self.receiver_done
            && !server
            && self.peer_fin
            && !self.end_out
            && self.queued_terminal.is_none()
            && self.app.outbound.is_closed()
        {
            // After an early response FIN, a blocked request body can hide
            // cancellation. With the sender gone the single slot holds the
            // last frame, if any. Preserve an end behind the partial write.
            match self.app.outbound.poll_recv(cx) {
                Poll::Ready(Some((frame, true))) => self.queued_terminal = Some(frame),
                Poll::Ready(_) => return Poll::Ready(Action::Frame(None)),
                Poll::Pending => {}
            }
        }
        if datagram_space && self.accepts_datagrams() {
            if let Poll::Ready(packet) = self.app.datagrams.outbound.poll_recv(cx) {
                return Poll::Ready(Action::Datagram(packet));
            }
        }
        Poll::Pending
    }

    pub fn action(&mut self, action: Action, server: bool, max: usize) -> Result<Option<Bytes>> {
        match action {
            Action::Frame(Some((frame, end))) => self.prepare(frame, end, max)?,
            Action::Frame(None) => self.reset = true,
            Action::ReceiverClosed => {
                self.receiver_done = true;
                // Closing a download before its EOF cancels only this request,
                // including after the upload FIN disabled outbound.recv().
                if !server && !self.peer_fin {
                    self.reset = true;
                }
            }
            Action::Delivered => self.pending_delivery = None,
            Action::Datagram(None) => self.datagrams_open = false,
            Action::Datagram(Some(bytes))
                if bytes.len() <= h3_channel::MAX_NATIVE_UDP_PAYLOAD
                    && self.app.datagrams.enabled.load(Ordering::Acquire) =>
            {
                return Ok(Some(bytes))
            }
            Action::Datagram(Some(_)) => {}
        }
        Ok(None)
    }

    fn prepare(&mut self, frame: h3_channel::WireFrame, end: bool, max: usize) -> Result<()> {
        let made = frame.1;
        let taken = if made == 0 {
            0
        } else {
            h3_channel::sample_us()
        };
        let returned = frame.2.clone();
        self.wire_out = frame.into_bytes(max)?;
        if self.born != 0 {
            if self.wire_out[0] == maverick_core::FrameType::OpenTcp as u8 {
                self.key = h3_channel::study_target(&self.wire_out[FRAME_HEADER_LEN..]);
            }
            self.tracking = made != 0 && self.prepared.len() < 8;
            if self.tracking {
                let mut row = [0; 18];
                row[..4].copy_from_slice(&[
                    self.wire_out[0] as u64,
                    (self.wire_out.len() - FRAME_HEADER_LEN) as u64,
                    made,
                    taken,
                ]);
                // Keep the original commit at [4]. Read the sender's
                // completion stamp at teardown, after this frame was taken.
                self.returns.push(returned.expect("observed handoff"));
                row[6..11].copy_from_slice(&self.wait[..5]);
                if self.wait[0] != 0 {
                    if let Some(counts) = &self.counts {
                        for ((dst, old), counter) in row[11..16]
                            .iter_mut()
                            .zip(&self.wait[5..])
                            .zip(counts.iter())
                        {
                            *dst = counter.load(Ordering::Relaxed) - old;
                        }
                    }
                }
                // Bound the successful receive, not the subsequent prepare.
                // Unknown sides and a previously buffered terminal stay zero.
                row[16..].copy_from_slice(&self.read_times);
                self.prepared.push(row);
            }
            self.wait = [0; 10];
            self.read_times = [0; 2];
        }
        self.opening_left = self.opening_left.saturating_sub(1);
        self.end_out = end;
        Ok(())
    }

    // The first two frames normally carry the hello and admission reply.
    // Use an empty output slot during a mixed turn. Padding consumes the
    // same allowance. Never wait, skip a partial frame or read past FIN.
    fn take_opening(&mut self, max: usize) -> Result<()> {
        if self.opening_left > 0 && self.can_send && !self.end_out && self.wire_out.is_empty() {
            let before = if self.born != 0 {
                h3_channel::sample_us()
            } else {
                0
            };
            if let Ok((frame, end)) = self.app.outbound.try_recv() {
                if self.born != 0 {
                    self.read_times = [before, h3_channel::sample_us()];
                }
                self.prepare(frame, end, max)?;
            }
        }
        Ok(())
    }

    fn deliver(&mut self, frame: Option<Frame>) {
        if let Some(f) = frame.as_ref().filter(|_| self.born != 0) {
            if f.frame_type == maverick_core::FrameType::OpenTcp {
                self.key = h3_channel::study_target(&f.payload);
            }
            if self.incoming.len() < 8 && f.payload.len() <= 8192 - FRAME_HEADER_LEN {
                self.incoming.push([
                    f.frame_type as u64,
                    f.payload.len() as u64,
                    h3_channel::sample_us(),
                ]);
            }
        }
        self.eof_delivered = frame.is_none();
        self.large_tcp = frame.as_ref().is_some_and(|f| {
            f.frame_type == maverick_core::FrameType::TcpData && f.payload.len() >= 16 * 1024
        });
        match self.app.inbound.try_send(Ok(frame)) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Closed(_)) => self.eof_delivered = true,
            Err(mpsc::error::TrySendError::Full(frame)) => {
                let sender = self.app.inbound.clone();
                self.pending_delivery = Some(Box::pin(async move {
                    let _ = sender.send(frame).await;
                }));
            }
        }
    }

    /// Advance at most one body chunk in each direction before returning to
    /// the other streams. A true result asks the driver for another turn.
    pub fn pump(
        &mut self,
        conn: &mut crate::Transport,
        h3: &mut h3::Connection,
        max: usize,
        burst: &mut super::driver::BulkBurst,
    ) -> Result<bool> {
        if self.observe_ready() {
            self.wait[1] += 1;
        }
        if burst.competing {
            self.take_opening(max)?;
        }
        // Application wakes and cancellation are handled by poll_app.
        // With no pending HTTP work, skip the decoder on this turn.
        if !self.response_pending
            && !self.readable
            && !self.peer_fin
            && self.wire_in.is_empty()
            && self.wire_out.is_empty()
        {
            return Ok(false);
        }
        let mut progress = false;
        if self.response_pending {
            match h3.send_response(conn, self.id, &[Header::new(b":status", b"200")], false) {
                Ok(()) => {
                    self.response_pending = false;
                    self.can_send = true;
                }
                Err(h3::Error::StreamBlocked | h3::Error::Done) => {}
                Err(error) => return Err(error.into()),
            }
        }
        if self.can_send && !self.wire_out.is_empty() && burst.permits(self.wire_out.len()) {
            let len = self.wire_out.len();
            match h3.send_body_zc(conn, self.id, &mut self.wire_out, self.end_out) {
                Ok(written) => {
                    burst.record(written, conn.max_send_udp_payload_size());
                    // quiche 0.30 leaves the input intact on a full write
                    // and replaces it with the remainder on a partial write.
                    if len == written {
                        if self.tracking {
                            self.prepared.last_mut().unwrap()[4] = h3_channel::sample_us();
                            self.tracking = false;
                        }
                        self.wire_out = Bytes::new();
                    } else {
                        debug_assert_eq!(self.wire_out.len(), len - written);
                    }
                    if self.wire_out.is_empty() && self.end_out {
                        self.fin_sent = true;
                        self.app.outbound.close();
                    }
                    progress = written != 0 && !self.wire_out.is_empty();
                }
                Err(h3::Error::Done | h3::Error::StreamBlocked) => {}
                Err(error) => return Err(error.into()),
            }
        }
        if self.pending_delivery.is_none() && !self.eof_delivered {
            if let Some(frame) = Frame::decode_from(&mut self.wire_in, max)? {
                self.deliver(Some(frame));
                progress = true;
            } else if self.headers && self.readable {
                // A full 64 KiB payload also carries Maverick's header.
                // Keep the negotiated cap even when a partial frame is held.
                let capacity =
                    (64 * 1024 + FRAME_HEADER_LEN).min(max + FRAME_HEADER_LEN - self.wire_in.len());
                // A complete large TCP frame predicts another fragmented
                // body. Grow once, never on the strength of a length header
                // alone, and keep the negotiated read bound below.
                if self.large_tcp {
                    let block = max.min(64 * 1024) + FRAME_HEADER_LEN;
                    self.wire_in
                        .reserve(block.saturating_sub(self.wire_in.len()));
                }
                let buf = bytes::BufMut::limit(&mut self.wire_in, capacity);
                match h3.recv_body_buf(conn, self.id, buf) {
                    Ok(0) | Err(h3::Error::Done) => {
                        self.readable = false;
                        progress = true;
                    }
                    Ok(_) => {
                        let frame = Frame::decode_from(&mut self.wire_in, max)?;
                        let buffered = frame.is_some() && !self.wire_in.is_empty();
                        if let Some(frame) = frame {
                            self.deliver(Some(frame));
                        }
                        // Rearm the HTTP/3 DATA event here if the transport
                        // has run dry. A whole extra driver turn just to see
                        // Done would rescan every idle request. A partial
                        // frame has room for at least one more byte.
                        if !buffered && !conn.stream_readable(self.id) {
                            let next = bytes::BufMut::limit(&mut self.wire_in, 1);
                            match h3.recv_body_buf(conn, self.id, next) {
                                Ok(0) | Err(h3::Error::Done) => self.readable = false,
                                Ok(_) => {}
                                Err(error) => return Err(error.into()),
                            }
                        }
                        progress |= self.readable || self.peer_fin || conn.stream_finished(self.id);
                    }
                    Err(error) => return Err(error.into()),
                }
            } else if self.peer_fin {
                ensure!(self.wire_in.is_empty(), "truncated Maverick frame");
                self.deliver(None);
            }
        }
        Ok(progress)
    }

    pub fn drained(&self, conn: &mut crate::Transport, server: bool) -> bool {
        if conn.is_closed() || conn.is_draining() {
            // Deliver already buffered data before closing the application channel.
            return self.pending_delivery.is_none()
                && (self.eof_delivered || (!self.readable && !self.peer_fin));
        }
        // After the request FIN a silent target might never write again.
        // Observe STOP_SENDING here so quiche can return the stream credit
        // and dropping the channel can wake the server's response task.
        if server
            && self.peer_fin
            && !self.fin_sent
            && matches!(
                conn.stream_capacity(self.id),
                Err(quiche::Error::StreamStopped(_))
            )
        {
            return true;
        }
        // quiche collects the bidirectional stream after its receive FIN
        // is consumed and the final nonempty DATA write + FIN are ACKed.
        self.fin_sent
            && self.receiver_done
            && matches!(
                conn.stream_capacity(self.id),
                Err(quiche::Error::InvalidStreamState(_))
            )
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        if self.key == 0 {
            return;
        }
        let now = h3_channel::sample_us();
        for (row, mark) in self.prepared.iter_mut().zip(&self.returns) {
            row[5] = mark.load(Ordering::Acquire);
        }
        h3_channel::study_flow((
            self.key,
            self.side,
            self.id,
            self.study_conn,
            self.offered,
            self.born,
            now,
            std::mem::take(&mut self.prepared),
            std::mem::take(&mut self.incoming),
            self.reset,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observing_an_occupied_slot_does_not_consume_or_reorder_its_frame() -> Result<()> {
        let (app, transport) = h3_channel::channel();
        let mut stream = Request::new(4, transport, false);
        let counters: Arc<[AtomicU64; 5]> = Arc::default();
        stream.counts = Some(counters.clone());
        stream.born = h3_channel::sample_us();
        let packet = Frame::new(maverick_core::FrameType::WindowUpdate, 0, 1, Bytes::new());
        let mut wire = h3_channel::WireFrame::encode(packet, 1024)?;
        wire.1 = h3_channel::sample_us();
        let mark = Arc::new(AtomicU64::new(0));
        wire.2 = Some(mark.clone());
        let original = wire.1;
        stream.observe_skip(true);
        // Reserving a slot is not a published message.
        let permit = app.outbound.try_reserve().unwrap();
        assert!(!stream.observe_ready());
        permit.send((wire, false));
        stream.wire_out = Bytes::from_static(b"unfinished");
        stream.observe_skip(false);
        assert_eq!(stream.wait, [0; 10]);
        stream.wire_out = Bytes::new();
        counters[3].store(8, Ordering::Relaxed);
        stream.observe_skip(true);
        counters[3].store(11, Ordering::Relaxed);
        stream.observe_skip(false);
        assert_eq!(stream.app.outbound.len(), 1);
        let mut cx = TaskContext::from_waker(std::task::Waker::noop());
        let Poll::Ready(action @ Action::Frame(Some(_))) = stream.poll_app(&mut cx, false, true)
        else {
            panic!("queued frame was not returned");
        };
        stream.action(action, false, 1024)?;
        let record = &stream.prepared[0];
        assert_eq!(record[2], original);
        assert!(record[2] <= record[6] && record[6] <= record[3]);
        assert!(record[6] <= record[16] && record[16] <= record[17] && record[17] <= record[3]);
        assert_eq!(&record[7..16], &[0, 2, 1, 1, 0, 0, 0, 3, 0]);
        assert_eq!(stream.wait, [0; 10]);
        assert_eq!(stream.app.outbound.len(), 0);
        // The sender can finish its observation after the driver has taken the frame.
        mark.store(999, Ordering::Release);
        assert_eq!(stream.returns[0].load(Ordering::Acquire), 999);
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn opening_turn_shares_the_normal_slot_and_stops_at_two_frames() -> Result<()> {
        let (app, transport) = h3_channel::channel();
        let mut stream = Request::new(0, transport, true);
        let frame = || {
            let payload = Frame::new(maverick_core::FrameType::WindowUpdate, 0, 1, Bytes::new());
            h3_channel::WireFrame::encode(payload, 1024).unwrap()
        };
        app.outbound.try_send((frame(), false)).unwrap();
        stream.take_opening(1024)?;
        assert_eq!(stream.app.outbound.len(), 1);
        stream.can_send = true;
        stream.take_opening(1024)?;
        assert_eq!(stream.opening_left, 1);
        assert!(!stream.wire_out.is_empty());

        app.outbound.try_send((frame(), false)).unwrap();
        stream.take_opening(1024)?;
        assert_eq!(stream.app.outbound.len(), 1);
        stream.wire_out = Bytes::new();
        let normal = stream.app.outbound.try_recv().unwrap();
        stream.action(Action::Frame(Some(normal)), true, 1024)?;
        assert_eq!(stream.opening_left, 0);
        stream.wire_out = Bytes::new();
        app.outbound.try_send((frame(), false)).unwrap();
        stream.take_opening(1024)?;
        assert_eq!(stream.app.outbound.len(), 1);
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn opening_turn_preserves_the_normal_wake_and_fin_boundary() -> Result<()> {
        let (app, transport) = h3_channel::channel();
        let mut stream = Request::new(0, transport, true);
        stream.can_send = true;
        stream.take_opening(1024)?;
        assert_eq!(stream.opening_left, 2);
        let mut cx = TaskContext::from_waker(std::task::Waker::noop());
        assert!(stream.poll_app(&mut cx, true, false).is_pending());
        let frame = || {
            let fin = Frame::new(maverick_core::FrameType::CloseFlow, 0, 1, Bytes::new());
            h3_channel::WireFrame::encode(fin, 1024).unwrap()
        };
        app.outbound.try_send((frame(), true)).unwrap();
        let Poll::Ready(action) = stream.poll_app(&mut cx, true, false) else {
            panic!("opening response was not polled");
        };
        stream.action(action, true, 1024)?;
        stream.wire_out = Bytes::new();
        app.outbound.try_send((frame(), true)).unwrap();
        stream.take_opening(1024)?;
        assert_eq!(stream.app.outbound.len(), 1);
        Ok(())
    }

    #[test]
    fn cancelled_upload_does_not_wait_for_a_blocked_body_after_peer_fin() -> Result<()> {
        use maverick_core::FrameType;
        for pending in [None, Some(false), Some(true)] {
            let (app, transport) = h3_channel::channel();
            let mut stream = Request::new(0, transport, false);
            stream.peer_fin = true;
            stream.wire_out = Bytes::from_static(b"partially written");
            let mut cx = TaskContext::from_waker(std::task::Waker::noop());
            drop(app.inbound);
            let Poll::Ready(closed) = stream.poll_app(&mut cx, false, false) else {
                panic!("missing response receiver closure");
            };
            stream.action(closed, false, 1024)?;
            // The application can still upload after a response FIN.
            assert!(!stream.reset);
            assert!(stream.poll_app(&mut cx, false, false).is_pending());
            if let Some(end) = pending {
                let kind = if end {
                    FrameType::TcpFin
                } else {
                    FrameType::TcpData
                };
                let frame = Frame::new(kind, 0, 1, Bytes::new());
                app.outbound
                    .try_send((h3_channel::WireFrame::encode(frame, 1024)?, end))
                    .unwrap();
                assert!(stream.poll_app(&mut cx, false, false).is_pending());
                assert_eq!(stream.app.outbound.len(), 1);
            }
            drop(app.outbound);
            if pending == Some(true) {
                for _ in 0..2 {
                    assert!(stream.poll_app(&mut cx, false, false).is_pending());
                    assert_eq!(stream.wire_out.as_ref(), b"partially written");
                    assert!(!stream.end_out && !stream.reset);
                }
                stream.wire_out = Bytes::new();
                let Poll::Ready(Action::Frame(Some((frame, true)))) =
                    stream.poll_app(&mut cx, false, false)
                else {
                    panic!("missing queued upload FIN");
                };
                assert_eq!(frame.decode(1024)?.frame_type, FrameType::TcpFin);
            } else {
                let Poll::Ready(cancelled) = stream.poll_app(&mut cx, false, false) else {
                    panic!("unfinished upload retained a blocked request");
                };
                stream.action(cancelled, false, 1024)?;
                assert!(stream.reset);
            }
        }
        Ok(())
    }

    #[test]
    fn reply_burst_waits_for_admission_and_yields_to_control() {
        let (app, transport) = h3_channel::channel();
        let mut stream = Request::new(0, transport, true);
        let enqueue = || {
            app.datagrams
                .outbound
                .try_send(Bytes::from_static(b"reply"))
                .unwrap()
        };
        for _ in 0..READY_BURST {
            enqueue();
        }
        assert!(stream.take_queued_datagram(true).is_none());
        stream.headers = true;
        stream.can_send = true;
        assert!(stream.take_queued_datagram(true).is_none());
        app.datagrams.enable();
        assert!(stream.take_queued_datagram(true).is_none());
        stream.datagram_limit = Some(1200);
        stream.peer_fin = true;
        assert!(stream.take_queued_datagram(true).is_none());
        stream.peer_fin = false;
        assert_eq!(
            stream.take_queued_datagram(true).unwrap().as_ref(),
            b"reply"
        );
        assert!(stream.take_queued_datagram(true).is_none());
        enqueue();
        let close = Frame::new(maverick_core::FrameType::CloseFlow, 0, 1, Bytes::new());
        app.outbound
            .try_send((h3_channel::WireFrame::encode(close, 1024).unwrap(), true))
            .unwrap();
        assert!(stream.take_queued_datagram(true).is_none());
        assert_eq!(stream.app.datagrams.outbound.len(), READY_BURST);
    }

    #[test]
    fn queued_upload_waits_for_admission_and_yields_to_client_cancellation() {
        let (app, transport) = h3_channel::channel();
        let mut stream = Request::new(0, transport, false);
        stream.headers = true;
        stream.datagram_limit = Some(1200);
        for _ in 0..=READY_BURST {
            app.datagrams
                .outbound
                .try_send(Bytes::from_static(b"upload"))
                .unwrap();
        }
        assert!(stream.take_queued_datagram(false).is_none());
        app.datagrams.enable();
        assert_eq!(
            stream.take_queued_datagram(false).unwrap().as_ref(),
            b"upload"
        );

        drop(app.inbound);
        assert!(stream.take_queued_datagram(false).is_none());
        let mut cx = TaskContext::from_waker(std::task::Waker::noop());
        assert!(matches!(
            stream.poll_app(&mut cx, false, true),
            Poll::Ready(Action::ReceiverClosed)
        ));
        assert_eq!(stream.app.datagrams.outbound.len(), READY_BURST);
    }

    #[test]
    fn full_datagram_queue_leaves_packets_in_place_and_control_live() {
        let (app, transport) = h3_channel::channel();
        let mut stream = Request::new(0, transport, false);
        let mut cx = TaskContext::from_waker(std::task::Waker::noop());
        app.datagrams
            .outbound
            .try_send(Bytes::from_static(b"reply"))
            .unwrap();
        assert!(stream.poll_app(&mut cx, false, false).is_pending());
        let control = Frame::new(maverick_core::FrameType::CloseFlow, 0, 1, Bytes::new());
        app.outbound
            .try_send((h3_channel::WireFrame::encode(control, 1024).unwrap(), true))
            .unwrap();
        assert!(matches!(
            stream.poll_app(&mut cx, false, false),
            Poll::Ready(Action::Frame(Some((_, true))))
        ));
        assert!(
            matches!(stream.poll_app(&mut cx, false, true),Poll::Ready(Action::Datagram(Some(bytes))) if bytes.as_ref()==b"reply")
        );
        assert!(stream.poll_app(&mut cx, false, true).is_pending());
    }
}
