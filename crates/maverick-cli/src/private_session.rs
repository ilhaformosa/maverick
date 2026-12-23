//! One private startup frame. Status, diagnostics and CLI output never
//! carry the document. The ordinary input lease resumes at the next byte.
use std::io::{self, Read};

const VERSION: &[u8; 4] = b"MVS\x01";
const LIMIT: usize = 1024 * 1024;

pub(super) fn read(mut input: impl Read) -> io::Result<String> {
    let mut header = [0; 8];
    input.read_exact(&mut header)?;
    let size = u32::from_be_bytes(header[4..].try_into().unwrap()) as usize;
    if &header[..4] != VERSION || !(1..=LIMIT).contains(&size) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; size];
    input.read_exact(&mut bytes)?;
    String::from_utf8(bytes).map_err(|_| io::ErrorKind::InvalidData.into())
}

// Only a parent holding the other end of an unnamed Unix socket pair
// can collect the checked document. Never fall back to a file or stdout.
#[cfg(unix)]
pub(super) fn return_to_parent(document: &str) -> io::Result<()> {
    use std::io::Write;
    use std::os::{fd::AsFd, unix::net::UnixStream};
    let mut parent = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    if !parent.local_addr()?.is_unnamed() || !parent.peer_addr()?.is_unnamed() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    if !(1..=LIMIT).contains(&document.len()) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    parent.write_all(VERSION)?;
    parent.write_all(&(document.len() as u32).to_be_bytes())?;
    parent.write_all(document.as_bytes())?;
    parent.shutdown(std::net::Shutdown::Write)
}

#[cfg(not(unix))]
pub(super) fn return_to_parent(_: &str) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_frame_leaves_the_control_lease_intact() {
        let mut data = &b"MVS\x01\0\0\0\x04ab\nc\n"[..];
        assert_eq!(read(&mut data).unwrap(), "ab\nc");
        assert_eq!(data, b"\n");
        for invalid in [
            &b"MVS\x02\0\0\0\x01a"[..],
            b"MVS\x01\0\0\0\0",
            b"MVS\x01\0\x10\0\x01",
            b"MVS\x01\0\0\0\x02a",
            b"MVS\x01\0\0\0\x01\xff",
            b"MVS",
        ] {
            assert!(read(invalid).is_err());
        }
    }
}
