//! Matched 4 MiB uploads. Only the source, destination and file sync differ.
use super::*;
use std::io::{Cursor, Read, Seek};

const SIZE: usize = 4 * MIB;
const BLOCKS: usize = SIZE / BLOCK;

pub(super) enum Source {
    File(std::fs::File),
    Memory(Arc<[u8]>),
}

impl Source {
    // Generate both numbered sources once, before even launching the CLI pair.
    pub(super) fn prepare(file: bool) -> Result<Self> {
        if file {
            return Ok(Self::File(file_source(SIZE as u64)?));
        }
        let mut bytes = vec![0x5a; SIZE];
        for (i, block) in bytes.as_chunks_mut::<BLOCK>().0.iter_mut().enumerate() {
            block[..8].copy_from_slice(&(i as u64).to_be_bytes());
        }
        Ok(Self::Memory(bytes.into()))
    }

    pub(super) async fn upload(&self, receiver: TcpStream, sender: TcpStream) -> Result<Value> {
        match self {
            Self::File(source) => {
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
                )
                .await
            }
            Self::Memory(bytes) => {
                let prepare = Instant::now();
                let output = Cursor::new(Vec::<u8>::with_capacity(SIZE));
                transfer(
                    receiver,
                    sender,
                    Cursor::new(Arc::clone(bytes)),
                    output,
                    None,
                    prepare,
                )
                .await
            }
        }
    }
}

async fn transfer<R, W>(
    receiver: TcpStream,
    sender: TcpStream,
    mut input: R,
    mut output: W,
    sync: Option<fn(&W) -> std::io::Result<()>>,
    prepare: Instant,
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

    // Reuse file_interval's per-block source and destination timers. Record
    // only the boundary blocks separately, never individual socket calls.
    let start = Instant::now();
    let tx = tokio::task::spawn_blocking(move || -> Result<_> {
        let started = Instant::now();
        let mut block = vec![0; BLOCK];
        let mut reads = Duration::ZERO;
        let mut first = [started; 3];
        for i in 0..BLOCKS {
            let read = Instant::now();
            input.read_exact(&mut block)?;
            let write = Instant::now();
            reads += write - read;
            sender.write_all(&block)?;
            if i == 0 {
                first = [read, write, Instant::now()];
            }
        }
        let submitted = Instant::now();
        sender.shutdown(std::net::Shutdown::Write)?;
        let closed = Instant::now();
        ensure!(sender.read(&mut [0])? == 0);
        Ok((reads, started, first, submitted, closed, Instant::now()))
    });
    let rx = tokio::task::spawn_blocking(move || -> Result<_> {
        let started = Instant::now();
        receiver.shutdown(std::net::Shutdown::Write)?;
        let closed = Instant::now();
        let mut block = vec![0; BLOCK];
        let mut writes = Duration::ZERO;
        let read = Instant::now();
        let mut first = read;
        let mut last = read;
        for i in 0..BLOCKS {
            receiver.read_exact(&mut block)?;
            last = Instant::now();
            output.write_all(&block)?;
            writes += last.elapsed();
            if i == 0 {
                first = last;
            }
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
            [
                started,
                closed,
                read,
                first,
                last,
                written,
                eof,
                Instant::now(),
            ],
        ))
    });
    let (sent, received) = tokio::join!(tx, rx);
    let (reads, tx_start, [tx_read, tx_write, tx_first], tx_last, tx_closed, tx_eof) = sent??;
    let (
        mut output,
        writes,
        [rx_start, rx_closed, rx_read, rx_first, rx_last, written, rx_eof, rx_done],
    ) = received??;
    let end = Instant::now();

    output.rewind()?;
    let mut block = vec![0; BLOCK];
    let mut expected = vec![0x5a; BLOCK];
    for i in 0..BLOCKS as u64 {
        expected[..8].copy_from_slice(&i.to_be_bytes());
        output.read_exact(&mut block)?;
        ensure!(block == expected, "upload contents or order differ");
    }
    ensure!(
        output.read(&mut [0])? == 0,
        "unexpected trailing upload data"
    );
    let verified = Instant::now();

    // The two sides overlap. Submission is a local write, not peer receipt.
    let at = |event: Instant| (event - start).as_micros();
    Ok(json!({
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
    }))
}
