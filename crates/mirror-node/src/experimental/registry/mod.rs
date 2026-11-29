//! Protected off-chain enrollment and verification for the experimental profile.
mod capture;
mod request;
mod state;
mod storage;

pub use capture::{Capture, Ecg, Finger, Fingerprint};
pub use request::{Accommodation, Answer, Request, SignedRequest};
pub use state::{BootstrapCapture, ClockMode, DEFAULT_PERIOD_DAYS, PrivateState, check_bootstrap};
pub use storage::Registry;

use mirror_crypto::{Hash256, PublicKey};

use super::{CommandResult, random_hash};

pub type Id = [u8; 32];
type RegistryResult<T> = CommandResult<T>;

fn random_id() -> RegistryResult<Id> {
    Ok(*random_hash()?.as_bytes())
}

fn hash(id: Id) -> Hash256 {
    Hash256::from_bytes(id)
}

fn payout(key: Id) -> mirror_core::Address {
    mirror_core::Address::from_public_key(&PublicKey::from_bytes(key))
}
