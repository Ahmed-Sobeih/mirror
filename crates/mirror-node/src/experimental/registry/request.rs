use mirror_chain::v2::{ChainV2, ManifestIdentityV2};
use mirror_crypto::{Hash256, Keypair, PublicKey, SignatureBytes, sha256d, verify_hash};
use serde::{Deserialize, Serialize};

use super::{Capture, Id, RegistryResult, random_id};

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields, tag = "action", rename_all = "snake_case")]
pub enum Request {
    Apply {
        city: String,
        accommodation: Option<Accommodation>,
    },
    MoveCity {
        city: String,
    },
    Review {
        assignment: Id,
        answer: Answer,
        capture: Option<Capture>,
    },
    Recheck,
    Inbox,
    AcceptKey {
        human: Id,
    },
    RotateKey {
        new_key: Id,
    },
    Mine,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Accommodation {
    DesignatedFingerUnavailable,
    StandardEcgUnavailable,
    OtherCaptureLimitation,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Supports,
    Contradicts,
    Inconclusive,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SignedRequest {
    statement: Statement,
    signature: String,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Statement {
    config: Id,
    genesis: Id,
    checkpoint: Id,
    parent: Id,
    nonce: Id,
    signer: Id,
    request: Request,
}

impl SignedRequest {
    pub fn sign(chain: &ChainV2, request: Request, key: &Keypair) -> RegistryResult<Self> {
        let identity = chain.manifest().identity();
        let state = chain
            .ledger()
            .experimental()
            .ok_or("experimental profile required")?;
        let statement = Statement {
            config: *identity.config_hash.as_bytes(),
            genesis: *identity.genesis_hash.as_bytes(),
            checkpoint: *state.checkpoint().as_bytes(),
            parent: *chain.tip_hash().as_bytes(),
            nonce: random_id()?,
            signer: *key.public_key().as_bytes(),
            request,
        };
        let signature = key.sign_hash(&statement.hash()?).to_hex();
        Ok(Self {
            statement,
            signature,
        })
    }

    pub fn verify(&self, identity: ManifestIdentityV2, checkpoint: Id) -> RegistryResult<Id> {
        if self.statement.config != *identity.config_hash.as_bytes()
            || self.statement.genesis != *identity.genesis_hash.as_bytes()
            || self.statement.checkpoint != checkpoint
        {
            return Err(
                "private request targets a different network or registry checkpoint".into(),
            );
        }
        let signature = SignatureBytes::from_bytes(crate::experimental::hex(&self.signature)?);
        let hash = self.statement.hash()?;
        verify_hash(
            &PublicKey::from_bytes(self.statement.signer),
            &hash,
            &signature,
        )?;
        Ok(*hash.as_bytes())
    }

    pub const fn parent(&self) -> Id {
        self.statement.parent
    }

    pub const fn signer(&self) -> Id {
        self.statement.signer
    }

    pub const fn request(&self) -> &Request {
        &self.statement.request
    }
}

impl Statement {
    fn hash(&self) -> RegistryResult<Hash256> {
        let mut bytes = b"MIRROR_PRIVATE_REQUEST_1".to_vec();
        bytes.extend_from_slice(&serde_json::to_vec(self)?);
        Ok(sha256d(&bytes))
    }
}
