//! Single-owner local storage helpers. Callers must control the directory namespace.
use std::{
    ffi::CString,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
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
        publish_new(&temp, path)
    })();
    drop(file);
    if publication.is_err() {
        let _ = fs::remove_file(&temp);
    }
    publication?;
    directory.sync_all()
}

fn publish_new(source: &Path, target: &Path) -> io::Result<()> {
    let source = CString::new(source.as_os_str().as_bytes())?;
    let target = CString::new(target.as_os_str().as_bytes())?;
    // SAFETY: each path is a live, NUL-terminated byte string for the syscall.
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            source.as_ptr(),
            libc::AT_FDCWD,
            target.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

pub fn password() -> io::Result<zeroize::Zeroizing<Vec<u8>>> {
    use std::io::IsTerminal;

    let stdin = io::stdin();
    if stdin.is_terminal() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "redirect a password to stdin from a secure source",
        ));
    }
    let mut bytes = zeroize::Zeroizing::new(Vec::with_capacity(258));
    stdin.lock().take(258).read_to_end(&mut bytes)?;
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
    }
    if !(8..=256).contains(&bytes.len()) || bytes.contains(&b'\n') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "provide one password containing 8 to 256 bytes",
        ));
    }
    Ok(bytes)
}
