//! Versioned authenticated storage for a single local Ed25519 key.
use std::fmt;

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, aead::AeadInPlace};
use zeroize::Zeroizing;

use crate::Keypair;

const MAGIC: &[u8; 4] = b"MWL1";
const SALT_END: usize = 20;
const HEADER_LEN: usize = 44;
const SEED_LEN: usize = 32;
pub const WALLET_FILE_LEN: usize = HEADER_LEN + SEED_LEN + 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalletError {
    InvalidPasswordLength,
    InvalidFile,
    Randomness,
    Derivation,
    Authentication,
}

impl fmt::Display for WalletError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidPasswordLength => "wallet password must contain 8 to 256 bytes",
            Self::InvalidFile => "unsupported or malformed wallet file",
            Self::Randomness => "wallet randomness unavailable",
            Self::Derivation => "wallet password derivation failed",
            Self::Authentication => "wallet authentication failed",
        })
    }
}

impl std::error::Error for WalletError {}

fn check_password(password: &[u8]) -> Result<(), WalletError> {
    if !(8..=256).contains(&password.len()) {
        return Err(WalletError::InvalidPasswordLength);
    }
    Ok(())
}

fn cipher(password: &[u8], salt: &[u8]) -> Result<XChaCha20Poly1305, WalletError> {
    let params = Params::new(19 * 1024, 2, 1, Some(32)).map_err(|_| WalletError::Derivation)?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = Zeroizing::new([0; 32]);
    argon
        .hash_password_into(password, salt, &mut *key)
        .map_err(|_| WalletError::Derivation)?;
    Ok(XChaCha20Poly1305::new((&*key).into()))
}

impl Keypair {
    /// Generate and seal a fresh signing key. The seed never leaves this crate.
    pub fn create_wallet(password: &[u8]) -> Result<(Self, [u8; WALLET_FILE_LEN]), WalletError> {
        check_password(password)?;
        let mut seed = Zeroizing::new([0u8; SEED_LEN]);
        getrandom::fill(&mut *seed).map_err(|_| WalletError::Randomness)?;
        let key = Self::from_secret_bytes(*seed);
        let mut file = [0; WALLET_FILE_LEN];
        let (header, ciphertext) = file.split_at_mut(HEADER_LEN);
        header[..MAGIC.len()].copy_from_slice(MAGIC);
        getrandom::fill(&mut header[MAGIC.len()..]).map_err(|_| WalletError::Randomness)?;
        let cipher = cipher(password, &header[MAGIC.len()..SALT_END])?;
        let (encrypted_seed, tag_bytes) = ciphertext.split_at_mut(SEED_LEN);
        let tag = cipher
            .encrypt_in_place_detached(header[SALT_END..].into(), header, &mut *seed)
            .map_err(|_| WalletError::Authentication)?;
        encrypted_seed.copy_from_slice(&*seed);
        tag_bytes.copy_from_slice(&tag);
        Ok((key, file))
    }

    /// Authenticate the fixed version and restore the enclosed signing key.
    pub fn open_wallet(file: &[u8], password: &[u8]) -> Result<Self, WalletError> {
        check_password(password)?;
        if file.len() != WALLET_FILE_LEN || !file.starts_with(MAGIC) {
            return Err(WalletError::InvalidFile);
        }
        let (header, ciphertext) = file.split_at(HEADER_LEN);
        let mut seed = Zeroizing::new([0; SEED_LEN]);
        seed.copy_from_slice(&ciphertext[..SEED_LEN]);
        cipher(password, &header[MAGIC.len()..SALT_END])?
            .decrypt_in_place_detached(
                header[SALT_END..].into(),
                header,
                &mut *seed,
                ciphertext[SEED_LEN..].into(),
            )
            .map_err(|_| WalletError::Authentication)?;
        Ok(Self::from_secret_bytes(*seed))
    }
}
