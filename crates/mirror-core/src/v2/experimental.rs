//! Profile 2 attested transitions. Private capture and review data stay off-chain.
use mirror_crypto::{Hash256, Keypair, SignatureBytes, verify_hash};
use mirror_personhood::v2::{
    ConfigV2, OPERATION_PREFIX_LEN_V2, OperationHeaderV2, ParentChainViewV2,
};

use crate::Address;

use super::operation::{
    Reader, TransferErrorV2, domain_hash, encode_header, parse_header, validate_anchor,
    validate_window,
};

const LEN: usize = OPERATION_PREFIX_LEN_V2 + 96 + 64;
pub const EXPERIMENTAL_KINDS: std::ops::RangeInclusive<u8> = 4..=8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExperimentalAction {
    Confirm {
        human: Hash256,
        payout: Address,
        checkpoint: Hash256,
    },
    Merge {
        duplicate: Hash256,
        survivor: Hash256,
        checkpoint: Hash256,
    },
    Checkpoint {
        checkpoint: Hash256,
    },
    Mine {
        payout: Address,
        preceding_operations: Hash256,
        reward_nusa: u64,
    },
    Rotate {
        human: Hash256,
        payout: Address,
        checkpoint: Hash256,
    },
}

impl ExperimentalAction {
    pub const fn kind(self) -> u8 {
        match self {
            Self::Confirm { .. } => 4,
            Self::Merge { .. } => 5,
            Self::Checkpoint { .. } => 6,
            Self::Mine { .. } => 7,
            Self::Rotate { .. } => 8,
        }
    }

    fn fields(self) -> [[u8; 32]; 3] {
        match self {
            Self::Confirm {
                human,
                payout,
                checkpoint,
            }
            | Self::Rotate {
                human,
                payout,
                checkpoint,
            } => [
                *human.as_bytes(),
                *payout.as_bytes(),
                *checkpoint.as_bytes(),
            ],
            Self::Merge {
                duplicate,
                survivor,
                checkpoint,
            } => [
                *duplicate.as_bytes(),
                *survivor.as_bytes(),
                *checkpoint.as_bytes(),
            ],
            Self::Checkpoint { checkpoint } => [[0; 32], [0; 32], *checkpoint.as_bytes()],
            Self::Mine {
                payout,
                preceding_operations,
                reward_nusa,
            } => {
                let mut band = [0; 32];
                band[..8].copy_from_slice(&reward_nusa.to_le_bytes());
                [*payout.as_bytes(), *preceding_operations.as_bytes(), band]
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SignedExperimentalOperation {
    header: OperationHeaderV2,
    action: ExperimentalAction,
    signature: SignatureBytes,
}

impl SignedExperimentalOperation {
    pub fn sign(
        header: OperationHeaderV2,
        action: ExperimentalAction,
        signer: &Keypair,
    ) -> Result<Self, TransferErrorV2> {
        if header.actor_public_key != signer.public_key() {
            return Err(TransferErrorV2::WrongSigningKey);
        }
        let mut operation = Self {
            header,
            action,
            signature: SignatureBytes::from_bytes([0; 64]),
        };
        operation.signature = signer.sign_hash(&operation.signing_hash());
        Ok(operation)
    }

    pub const fn header(&self) -> &OperationHeaderV2 {
        &self.header
    }

    pub const fn action(&self) -> ExperimentalAction {
        self.action
    }

    pub const fn encoded_len(&self) -> usize {
        LEN
    }

    fn unsigned_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN - 64);
        encode_header(&self.header, self.action.kind(), &mut bytes);
        for field in self.action.fields() {
            bytes.extend_from_slice(&field);
        }
        bytes
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = self.unsigned_bytes();
        bytes.extend_from_slice(self.signature.as_bytes());
        bytes
    }

    pub fn signing_hash(&self) -> Hash256 {
        domain_hash(b"MIRROR_EXPERIMENTAL_OPERATION_1", &self.unsigned_bytes())
    }

    pub fn id(&self) -> Hash256 {
        domain_hash(b"MIRROR_EXPERIMENTAL_OPERATION_ID_1", &self.encode())
    }

    // Called after the V2 envelope has checked length cap and version.
    pub(super) fn decode(bytes: &[u8]) -> Result<Self, TransferErrorV2> {
        if bytes.len() != LEN {
            return Err(TransferErrorV2::InvalidLength);
        }
        let mut reader = Reader { bytes, position: 3 };
        let header = parse_header(&mut reader)?;
        let first = reader.take()?;
        let second = reader.take()?;
        let third = reader.take()?;
        let checkpoint = Hash256::from_bytes(third);
        let action = match bytes[2] {
            4 => ExperimentalAction::Confirm {
                human: Hash256::from_bytes(first),
                payout: Address::from_bytes(second),
                checkpoint,
            },
            5 => ExperimentalAction::Merge {
                duplicate: Hash256::from_bytes(first),
                survivor: Hash256::from_bytes(second),
                checkpoint,
            },
            6 if first == [0; 32] && second == [0; 32] => {
                ExperimentalAction::Checkpoint { checkpoint }
            }
            7 if third[8..] == [0; 24] => ExperimentalAction::Mine {
                payout: Address::from_bytes(first),
                preceding_operations: Hash256::from_bytes(second),
                reward_nusa: u64::from_le_bytes(third[..8].try_into().expect("fixed reward width")),
            },
            8 => ExperimentalAction::Rotate {
                human: Hash256::from_bytes(first),
                payout: Address::from_bytes(second),
                checkpoint,
            },
            _ => return Err(TransferErrorV2::InvalidExperimentalFields),
        };
        let signature = SignatureBytes::from_bytes(reader.take()?);
        Ok(Self {
            header,
            action,
            signature,
        })
    }

    pub fn verify_signature(&self) -> Result<(), TransferErrorV2> {
        verify_hash(
            &self.header.actor_public_key,
            &self.signing_hash(),
            &self.signature,
        )
        .map_err(TransferErrorV2::Crypto)
    }

    pub fn validate_for_parent<V: ParentChainViewV2 + ?Sized>(
        &self,
        config: &ConfigV2,
        parent: &V,
    ) -> Result<(), TransferErrorV2> {
        if config.experimental_operator() != Some(self.header.actor_public_key) {
            return Err(TransferErrorV2::UnauthorizedOperator);
        }
        validate_window(config, parent, &self.header, LEN)?;
        if self.header.anchor_height != parent.parent_height()
            || self.header.valid_from != self.header.valid_until
        {
            return Err(TransferErrorV2::WrongExperimentalParent);
        }
        validate_anchor(parent, &self.header)?;
        self.verify_signature()
    }
}
