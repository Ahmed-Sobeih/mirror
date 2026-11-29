//! Immutable, content-addressed private state snapshots. Chain selection owns the
//! selected checkpoint. No mutable private pointer needs a cross-store commit.
use std::{
    collections::BTreeSet,
    fs::{self, DirBuilder, File},
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Path, PathBuf},
};

use mirror_chain::v2::ChainV2;
use mirror_core::v2::{SignedOperationV2, experimental::ExperimentalAction};
use mirror_crypto::{Hash256, Keypair, sha256d};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{
    experimental::{batch, unix_time},
    private_files,
};

use super::{
    BootstrapCapture, ClockMode, Id, PrivateState, RegistryResult, Request, SignedRequest, hash,
    payout, random_id, state::Effect,
};

const ZERO: Id = [0; 32];
const MAX_SNAPSHOT_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_PRIVATE_INPUT_BYTES: usize = 1024 * 1024;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u16,
    config: Id,
    genesis: Id,
    parent: Id,
    salt: Id,
    state: PrivateState,
    receipts: Vec<SignedRequest>,
}

pub struct Registry {
    snapshots: PathBuf,
}

impl Registry {
    pub fn create(path: &Path) -> RegistryResult<Self> {
        let parent = path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        DirBuilder::new().mode(0o700).create(path)?;
        let snapshots = path.join("snapshots");
        DirBuilder::new().mode(0o700).create(&snapshots)?;
        File::open(path)?.sync_all()?;
        File::open(parent)?.sync_all()?;
        Self::open(path)
    }

    pub fn open(path: &Path) -> RegistryResult<Self> {
        let snapshots = path.join("snapshots");
        for directory in [path, &snapshots] {
            let metadata = fs::symlink_metadata(directory)?;
            // SAFETY: geteuid takes no input and has no pointer or ownership preconditions.
            if !metadata.is_dir()
                || metadata.mode() & 0o077 != 0
                || metadata.uid() != unsafe { libc::geteuid() }
            {
                return Err("private registry requires directories owned by this user with mode 0700 or stricter".into());
            }
        }
        Ok(Self { snapshots })
    }

    pub fn initialize(
        &self,
        chain: &ChainV2,
        operator: &Keypair,
        mode: ClockMode,
        time: &str,
        captures: Vec<BootstrapCapture>,
        periodic_days: u16,
    ) -> RegistryResult<Vec<SignedOperationV2>> {
        if checkpoint(chain)? != ZERO {
            return Err("the selected branch already has a private registry checkpoint".into());
        }
        let now = match (mode, time) {
            (_, "now") => unix_time()?,
            (ClockMode::Controlled, value) => value.parse()?,
            (ClockMode::Realtime, _) => {
                return Err("explicit time requires a controlled registry".into());
            }
        };
        let state = PrivateState::bootstrap(chain, mode, now, captures, periodic_days)?;
        self.checkpoint_batch(chain, operator, state, None, None, &[])
    }

    pub fn apply(
        &self,
        chain: &ChainV2,
        operator: &Keypair,
        time: &str,
        requests: &[SignedRequest],
        miner: &SignedRequest,
    ) -> RegistryResult<Vec<SignedOperationV2>> {
        let mut state = self.load(chain)?;
        state.advance(time)?;
        let mut seen = BTreeSet::new();
        let mut keys = BTreeSet::new();
        let identity = chain.manifest().identity();
        let checkpoint = checkpoint(chain)?;
        if requests.len() > 64 {
            return Err("one registry update accepts up to 64 signed requests".into());
        }
        let mut digests = Vec::with_capacity(requests.len());
        for request in requests {
            let digest = request.verify(identity, checkpoint)?;
            if !seen.insert(digest) {
                return Err("duplicated signed request in this batch".into());
            }
            digests.push(digest);
            if let Request::AcceptKey { human } = request.request() {
                keys.insert((*human, request.signer()));
            }
        }
        let mut effect = None;
        for (request, digest) in requests.iter().zip(digests) {
            let outcome = state.apply(request.signer(), request.request(), digest, &keys)?;
            if outcome.is_some() {
                if effect.is_some() {
                    return Err(
                        "a registry update can confirm, merge or rotate at most one identity"
                            .into(),
                    );
                }
                effect = outcome;
            }
        }
        state.schedule()?;
        self.checkpoint_batch(chain, operator, state, effect, Some(miner), requests)
    }

    pub fn authorize(
        &self,
        chain: &ChainV2,
        operator: &Keypair,
        time: &str,
        miner: &SignedRequest,
        operations: Vec<SignedOperationV2>,
    ) -> RegistryResult<Vec<SignedOperationV2>> {
        self.verify_mining_request(chain, miner)?;
        let state = self.load(chain)?;
        let (_, band) = state.miner(miner.signer(), time)?;
        batch::authorize(chain, operations, payout(miner.signer()), band, operator)
    }

    pub fn inbox(
        &self,
        chain: &ChainV2,
        request: &SignedRequest,
    ) -> RegistryResult<serde_json::Value> {
        request.verify(chain.manifest().identity(), checkpoint(chain)?)?;
        if !matches!(request.request(), Request::Inbox) {
            return Err("a signed inbox request is required".into());
        }
        self.load(chain)?.inbox(request.signer())
    }

    pub fn overview(
        &self,
        chain: &ChainV2,
        operator: &Keypair,
    ) -> RegistryResult<serde_json::Value> {
        if chain.config().experimental_operator() != Some(operator.public_key()) {
            return Err("wallet is not the pinned experimental operator".into());
        }
        Ok(self.load(chain)?.overview())
    }

    fn verify_mining_request(
        &self,
        chain: &ChainV2,
        request: &SignedRequest,
    ) -> RegistryResult<()> {
        request.verify(chain.manifest().identity(), checkpoint(chain)?)?;
        if !matches!(request.request(), Request::Mine)
            || request.parent() != *chain.tip_hash().as_bytes()
        {
            return Err("a signed mining request is required".into());
        }
        Ok(())
    }

    fn checkpoint_batch(
        &self,
        chain: &ChainV2,
        operator: &Keypair,
        state: PrivateState,
        effect: Option<Effect>,
        miner: Option<&SignedRequest>,
        receipts: &[SignedRequest],
    ) -> RegistryResult<Vec<SignedOperationV2>> {
        let (mining_payout, band) = match miner {
            Some(miner) => {
                self.verify_mining_request(chain, miner)?;
                let (_, band) = state.miner_at_snapshot(miner.signer())?;
                (payout(miner.signer()), band)
            }
            None if checkpoint(chain)? == ZERO => {
                let seed = chain
                    .manifest()
                    .bootstrap()
                    .seeds()
                    .first()
                    .ok_or("missing bootstrap human")?;
                (payout(*seed.public_key().as_bytes()), 10_000)
            }
            _ => return Err("missing mining request".into()),
        };

        let snapshot = Snapshot {
            version: 1,
            config: *chain.config().context().as_bytes(),
            genesis: *chain.manifest().genesis_hash().as_bytes(),
            parent: checkpoint(chain)?,
            salt: random_id()?,
            state,
            receipts: receipts.to_vec(),
        };
        let bytes = serde_json::to_vec(&snapshot)?;
        if bytes.len() > MAX_SNAPSHOT_BYTES {
            return Err("protected snapshot exceeds configured limit".into());
        }
        let commitment = digest(&bytes);
        let action = match effect {
            Some(Effect::Confirm { human, key }) => ExperimentalAction::Confirm {
                human: hash(human),
                payout: payout(key),
                checkpoint: commitment,
            },
            Some(Effect::Merge {
                duplicate,
                survivor,
            }) => ExperimentalAction::Merge {
                duplicate: hash(duplicate),
                survivor: hash(survivor),
                checkpoint: commitment,
            },
            Some(Effect::Rotate { human, key }) => ExperimentalAction::Rotate {
                human: hash(human),
                payout: payout(key),
                checkpoint: commitment,
            },
            None => ExperimentalAction::Checkpoint {
                checkpoint: commitment,
            },
        };
        let sequence = chain
            .ledger()
            .experimental()
            .ok_or("experimental profile required")?
            .next_operator_sequence();
        let operation = batch::sign(chain, action, sequence, operator)?;
        let operations = batch::authorize(chain, vec![operation], mining_payout, band, operator)?;
        private_files::create(&self.snapshots.join(commitment.to_hex()), &bytes)?;
        Ok(operations)
    }

    fn load(&self, chain: &ChainV2) -> RegistryResult<PrivateState> {
        let selected = hash(checkpoint(chain)?);
        if selected == Hash256::default() {
            return Err("the selected chain has no accepted private registry checkpoint".into());
        }
        let path = self.snapshots.join(selected.to_hex());
        let bytes = private_files::read(&path, MAX_SNAPSHOT_BYTES)
            .map_err(|_| "the selected private registry snapshot is missing or inaccessible")?;
        if digest(&bytes) != selected {
            return Err("private registry snapshot differs from the accepted commitment".into());
        }
        let snapshot: Snapshot = from_private_json(&bytes)?;
        if snapshot.version != 1
            || snapshot.config != *chain.config().context().as_bytes()
            || snapshot.genesis != *chain.manifest().genesis_hash().as_bytes()
        {
            return Err(
                "private registry snapshot belongs to a different network or version".into(),
            );
        }
        Ok(snapshot.state)
    }

    pub fn read_input<T: DeserializeOwned>(path: &Path) -> RegistryResult<T> {
        from_private_json(&private_files::read(path, MAX_PRIVATE_INPUT_BYTES)?)
    }
}

fn from_private_json<T: DeserializeOwned>(bytes: &[u8]) -> RegistryResult<T> {
    serde_json::from_slice(bytes).map_err(|_| "invalid private JSON envelope".into())
}

fn checkpoint(chain: &ChainV2) -> RegistryResult<Id> {
    Ok(*chain
        .ledger()
        .experimental()
        .ok_or("experimental profile required")?
        .checkpoint()
        .as_bytes())
}

fn digest(bytes: &[u8]) -> Hash256 {
    let mut preimage = Vec::with_capacity(bytes.len() + 32);
    preimage.extend_from_slice(b"MIRROR_PRIVATE_REGISTRY_SNAPSHOT_1");
    preimage.extend_from_slice(bytes);
    sha256d(&preimage)
}

#[cfg(test)]
mod tests;
