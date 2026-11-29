//! Single-owner local storage helpers. Callers must control the directory namespace.
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

use mirror_crypto::Hash256;

/// Read a bounded, owner-only regular file without following its final link.
pub fn read(path: &Path, max: usize) -> io::Result<Vec<u8>> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file()
        || metadata.mode() & 0o077 != 0
        // SAFETY: geteuid takes no input and has no memory or ownership preconditions.
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.nlink() != 1
        || metadata.len() > max as u64
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "private input must be a bounded regular file owned by this user with mode 0600 or stricter",
        ));
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(max as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() != metadata.len() as usize {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "private input changed while reading",
        ));
    }
    Ok(bytes)
}

/// Durably publish a new private file without replacing an existing path.
pub fn create(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let directory = File::open(parent)?;
    let mut random = [0; 32];
    getrandom::fill(&mut random).map_err(|_| io::Error::other("file randomness unavailable"))?;
    let temp = parent.join(format!(".mirror-{}.tmp", Hash256::from_bytes(random)));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)?;
    let publication = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::hard_link(&temp, path)
    })();
    drop(file);
    let cleanup = fs::remove_file(&temp);
    publication?;
    cleanup?;
    directory.sync_all()
}
