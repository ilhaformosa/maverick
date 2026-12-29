//! The same upload as h2_interval, with optional study timing at each block.
use super::h2_interval::Source;
use super::*;
use maverick_core::grpc::StudyClock;
use std::io::{Cursor, Read, Seek};

const SIZE: usize = 4 * MIB;
const BLOCKS: usize = SIZE / BLOCK;

pub(super) async fn upload(
    source: &Source,
    receiver: TcpStream,
    sender: TcpStream,
    clock: &StudyClock,
) -> Result<Value> {
    match source {
        Source::File(source) => {
            let prepare = Instant::now();
            let output = tempfile::tempfile()?;
            let mut input = source.try_clone()?;
            input.rewind()?;
            transfer(
                receiver,
                sender,
                input,
                output,
                Some(std::fs::File::sync_data),
                prepare,
                clock,
            )
            .await
        }
        Source::Memory(bytes) => {
            let prepare = Instant::now();
            let output = Cursor::new(Vec::<u8>::with_capacity(SIZE));
            transfer(
                receiver,
                sender,
                Cursor::new(Arc::clone(bytes)),
                output,
                None,
                prepare,
                clock,
            )
            .await
        }
    }
}

fn ordered(rows: &[[Instant; 3]], first: Instant, last: Instant) -> bool {
    rows.len() == BLOCKS
        && first <= rows[0][0]
        && rows.iter().flatten().is_sorted()
        && rows[BLOCKS - 1][2] <= last
}

async fn transfer<R, W>(
    receiver: TcpStream,
    sender: TcpStream,
    mut input: R,
    mut output: W,
    sync: Option<fn(&W) -> std::io::Result<()>>,
    prepare: Instant,
    clock: &StudyClock,
) -> Result<Value>
where
    R: Read + Send + 'static,
    W: Read + Write + Seek + Send + 'static,
{
    let mut sender = sender.into_std()?;
    let mut receiver = receiver.into_std()?;
    for socket in [&sender, &receiver] {
        socket.set_nonblocking(false)?;
        socket.set_read_timeout(Some(Duration::from_secs(10)))?;
        socket.set_write_timeout(Some(Duration::from_secs(10)))?;
    }

    // Allocate before the transfer. Each blocking task owns its timestamps.
    let mut tx_blocks = Vec::with_capacity(BLOCKS);
    let mut rx_blocks = Vec::with_capacity(BLOCKS);
    let mut readback_blocks = Vec::with_capacity(BLOCKS);
    // Bracket the local origin once. Keep clock conversion off both hot paths.
    let epoch_ns = clock.now();
    let start = Instant::now();
    let upper = clock.now();
    let tx = tokio::task::spawn_blocking(move || -> Result<_> {
        let started = Instant::now();
        let mut block = vec![0; BLOCK];
        let mut reads = Duration::ZERO;
        for _ in 0..BLOCKS {
            let read = Instant::now();
            input.read_exact(&mut block)?;
            let write = Instant::now();
            reads += write - read;
            sender.write_all(&block)?;
            tx_blocks.push([read, write, Instant::now()]);
        }
        let submitted = Instant::now();
        sender.shutdown(std::net::Shutdown::Write)?;
        let closed = Instant::now();
        ensure!(sender.read(&mut [0])? == 0);
        Ok((reads, started, tx_blocks, submitted, closed, Instant::now()))
    });
    let rx = tokio::task::spawn_blocking(move || -> Result<_> {
        let started = Instant::now();
        receiver.shutdown(std::net::Shutdown::Write)?;
        let closed = Instant::now();
        let mut block = vec![0; BLOCK];
        let mut writes = Duration::ZERO;
        for _ in 0..BLOCKS {
            let read = Instant::now();
            receiver.read_exact(&mut block)?;
            let full = Instant::now();
            output.write_all(&block)?;
            let done = Instant::now();
            writes += done - full;
            rx_blocks.push([read, full, done]);
        }
        let written = Instant::now();
        ensure!(receiver.read(&mut [0])? == 0);
        let eof = Instant::now();
        if let Some(sync) = sync {
            sync(&output)?;
        }
        Ok((
            output,
            writes,
            rx_blocks,
            started,
            closed,
            written,
            eof,
            Instant::now(),
        ))
    });
    let (sent, received) = tokio::join!(tx, rx);
    let (reads, tx_start, tx_blocks, tx_last, tx_closed, tx_eof) = sent??;
    let (mut output, writes, rx_blocks, rx_start, rx_closed, written, rx_eof, rx_done) = received??;
    let end = Instant::now();

    output.rewind()?;
    let mut block = vec![0; BLOCK];
    let mut expected = vec![0x5a; BLOCK];
    for i in 0..BLOCKS as u64 {
        expected[..8].copy_from_slice(&i.to_be_bytes());
        let read = Instant::now();
        output.read_exact(&mut block)?;
        let full = Instant::now();
        ensure!(block == expected, "upload contents or order differ");
        readback_blocks.push([read, full, Instant::now()]);
    }
    ensure!(
        output.read(&mut [0])? == 0,
        "unexpected trailing upload data"
    );
    let verified = Instant::now();

    // The receiver can finish a read before the sender's write_all returns.
    // It cannot finish that block before the corresponding source read.
    ensure!(
        [start, tx_start, tx_last, tx_closed, tx_eof, end].is_sorted()
            && [start, rx_start, rx_closed, written, rx_eof, rx_done, end].is_sorted()
            && ordered(&tx_blocks, tx_start, tx_last)
            && ordered(&rx_blocks, rx_closed, written)
            && ordered(&readback_blocks, end, verified)
            && tx_blocks
                .iter()
                .zip(&rx_blocks)
                .all(|(tx, rx)| tx[1] <= rx[1]),
        "inconsistent upload block timing"
    );
    let epoch_error_ns = upper
        .checked_sub(epoch_ns)
        .context("upload clock moved backwards")?;
    ensure!(
        upper
            .checked_add(u64::try_from((verified - start).as_nanos())?)
            .is_some(),
        "upload time outside study clock range"
    );

    // Keep the original interval fields, including the post-loop boundaries.
    let [tx_read, tx_write, tx_first] = tx_blocks[0];
    let [rx_read, rx_first, _] = rx_blocks[0];
    let rx_last = rx_blocks[BLOCKS - 1][1];
    let at = |event: Instant| (event - start).as_micros();
    let mut io = json!({
        "bytes": SIZE, "block_bytes": BLOCK, "file": sync.is_some(),
        "prepare_us": (start - prepare).as_micros(), "transfer_us": at(end),
        "read_us": reads.as_micros(), "write_us": writes.as_micros(),
        "sync_us": sync.map(|_| (rx_done - rx_eof).as_micros()),
        "readback_us": (verified - end).as_micros(),
        "tx_start_us": at(tx_start), "tx_first_read_us": at(tx_read),
        "tx_first_write_us": at(tx_write), "tx_first_submit_us": at(tx_first),
        "tx_last_submit_us": at(tx_last), "tx_shutdown_us": at(tx_closed),
        "tx_eof_us": at(tx_eof), "rx_start_us": at(rx_start),
        "rx_shutdown_us": at(rx_closed), "rx_first_read_us": at(rx_read),
        "rx_first_full_us": at(rx_first), "rx_last_full_us": at(rx_last),
        "rx_last_write_us": at(written), "rx_eof_us": at(rx_eof),
        "rx_done_us": at(rx_done), "rx_verified_us": at(verified),
        "tx_wait_us": (tx_eof - tx_closed).as_micros(),
        "rx_wait_us": (rx_eof - written).as_micros(),
        "join_us": (end - tx_eof.max(rx_done)).as_micros()
    });
    // Absolute offsets from the study epoch. The driver's additional
    // uncertainty is common to all samples in this upload, from 0 to
    // epoch_error_ns. Within this trace, subtract offsets directly.
    let ns = |event: Instant| epoch_ns + (event - start).as_nanos() as u64;
    io["epoch_ns"] = json!(epoch_ns);
    io["epoch_error_ns"] = json!(epoch_error_ns);
    for (key, event) in [
        ("tx_start_ns", tx_start),
        ("tx_last_submit_ns", tx_last),
        ("tx_shutdown_ns", tx_closed),
        ("tx_eof_ns", tx_eof),
        ("rx_start_ns", rx_start),
        ("rx_shutdown_ns", rx_closed),
        ("rx_last_write_ns", written),
        ("rx_eof_ns", rx_eof),
        ("rx_done_ns", rx_done),
        ("transfer_end_ns", end),
        ("rx_verified_ns", verified),
    ] {
        io[key] = json!(ns(event));
    }
    // Columns: read start, full read, write_all return (or comparison end).
    for (key, rows) in [
        ("tx_blocks", tx_blocks),
        ("rx_blocks", rx_blocks),
        ("readback_blocks", readback_blocks),
    ] {
        let offsets: Vec<_> = rows.into_iter().map(|row| row.map(ns)).collect();
        io[key] = json!(offsets);
    }
    Ok(io)
}
