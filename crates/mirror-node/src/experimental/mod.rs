//! Operator tools around the bounded, validated V2 chain and profile 2.
pub mod batch;
pub mod network;
pub mod registry;

use std::{
    io::{self, Read},
    os::unix::fs::OpenOptionsExt,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use mirror_crypto::{Hash256, Keypair, wallet::WALLET_FILE_LEN};

pub type CommandResult<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub fn random_hash() -> CommandResult<Hash256> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| io::Error::other("system randomness unavailable"))?;
    Ok(Hash256::from_bytes(bytes))
}

pub fn unix_time() -> CommandResult<u64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())
}

pub fn hex<const N: usize>(text: &str) -> CommandResult<[u8; N]> {
    if text.len() != 2 * N || !text.bytes().all(is_lower_hex) {
        return Err("invalid lowercase hexadecimal field".into());
    }
    let mut output = [0; N];
    for (index, byte) in output.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * index..2 * index + 2], 16)?;
    }
    Ok(output)
}

pub fn is_lower_hex(byte: u8) -> bool {
    byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase()
}

pub fn read_public(path: &Path, limit: usize) -> CommandResult<Vec<u8>> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > limit as u64 {
        return Err("public input must be a bounded regular file".into());
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() != metadata.len() as usize {
        return Err("public input changed while reading".into());
    }
    Ok(bytes)
}

pub fn open_wallet(path: &Path, password: &[u8]) -> CommandResult<Keypair> {
    let file = crate::private_files::read(path, WALLET_FILE_LEN)?;
    Ok(Keypair::open_wallet(&file, password)?)
}
