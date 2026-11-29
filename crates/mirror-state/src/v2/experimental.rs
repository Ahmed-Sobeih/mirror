//! Canonical public accounting for the isolated experimental additive profile.
use std::collections::BTreeMap;

use mirror_core::{
    Address,
    monetary_policy::{
        BOOTSTRAP_GRANT_NUSA, BOOTSTRAP_MEMBER_LIMIT, POPULATION_ALLOWANCE_NUSA_PER_HUMAN,
    },
    v2::{SignedOperationV2, experimental::ExperimentalAction, operations_root_v2},
};
use mirror_crypto::{Hash256, sha256d};
use mirror_personhood::v2::ConfigV2;

use super::{AccountsStateV2, LedgerErrorV2, LedgerOperationErrorV2};

pub const BASE_REWARD_NUSA: u64 = 100_000;
pub const REWARD_BANDS_BPS: [u16; 5] = [9_000, 9_500, 10_000, 10_500, 11_000];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Human {
    payout: Address,
    merged_into: Option<Hash256>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Supply {
    pub unique_humans: u64,
    pub grant_slots: u64,
    pub grants_nusa: u64,
    pub ordinary_nusa: u64,
}

impl Supply {
    pub fn ordinary_allowance(self) -> Option<u64> {
        self.unique_humans
            .checked_mul(POPULATION_ALLOWANCE_NUSA_PER_HUMAN)
    }

    pub fn allowance(self) -> Option<u64> {
        self.grant_slots
            .checked_mul(BOOTSTRAP_GRANT_NUSA)?
            .checked_add(self.ordinary_allowance()?)
    }

    pub fn total_issued(self) -> Option<u64> {
        self.grants_nusa.checked_add(self.ordinary_nusa)
    }

    pub fn reward(self, band: u16) -> Option<u64> {
        if !REWARD_BANDS_BPS.contains(&band) {
            return None;
        }
        let nominal = BASE_REWARD_NUSA.checked_mul(u64::from(band))? / 10_000;
        let room = self
            .ordinary_allowance()?
            .saturating_sub(self.ordinary_nusa);
        Some(nominal.min(room))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExperimentalState {
    humans: BTreeMap<[u8; 32], Human>,
    payout_owners: BTreeMap<Address, Hash256>,
    next_operator_sequence: u64,
    checkpoint: Hash256,
    supply: Supply,
}

impl ExperimentalState {
    pub const fn supply(&self) -> Supply {
        self.supply
    }

    pub const fn next_operator_sequence(&self) -> u64 {
        self.next_operator_sequence
    }

    pub const fn checkpoint(&self) -> Hash256 {
        self.checkpoint
    }

    pub fn payout(&self, human: Hash256) -> Option<Address> {
        self.humans
            .get(human.as_bytes())
            .filter(|entry| entry.merged_into.is_none())
            .map(|entry| entry.payout)
    }

    /// Abstract size bound for the canonical state checked on each transition.
    pub fn state_items(&self) -> usize {
        self.humans.len() + self.payout_owners.len()
    }

    pub(super) fn confirm(
        &mut self,
        config: &ConfigV2,
        accounts: &mut AccountsStateV2,
        human: Hash256,
        payout: Address,
    ) -> Result<(), LedgerOperationErrorV2> {
        if self.humans.contains_key(human.as_bytes()) || human == Hash256::default() {
            return Err(LedgerOperationErrorV2::ExperimentalIdentity);
        }
        if self.humans.len() >= config.limits().max_records as usize {
            return Err(LedgerOperationErrorV2::ExperimentalCapacity);
        }
        self.reserve_payout(config, human, payout)?;
        self.humans.insert(
            *human.as_bytes(),
            Human {
                payout,
                merged_into: None,
            },
        );
        self.supply.unique_humans = self
            .supply
            .unique_humans
            .checked_add(1)
            .ok_or(LedgerOperationErrorV2::ExperimentalArithmetic)?;
        if self.supply.grant_slots < BOOTSTRAP_MEMBER_LIMIT {
            accounts.credit_issue(config, payout, BOOTSTRAP_GRANT_NUSA)?;
            self.supply.grant_slots += 1;
            self.supply.grants_nusa = self
                .supply
                .grants_nusa
                .checked_add(BOOTSTRAP_GRANT_NUSA)
                .ok_or(LedgerOperationErrorV2::ExperimentalArithmetic)?;
        }
        Ok(())
    }

    fn reserve_payout(
        &mut self,
        config: &ConfigV2,
        human: Hash256,
        payout: Address,
    ) -> Result<(), LedgerOperationErrorV2> {
        if payout.as_bytes() == &[0; 32] {
            return Err(LedgerOperationErrorV2::ExperimentalPayout);
        }
        if let Some(owner) = self.payout_owners.get(&payout) {
            if *owner != human {
                return Err(LedgerOperationErrorV2::ExperimentalPayout);
            }
        } else {
            if self.payout_owners.len() >= config.limits().max_accounts as usize {
                return Err(LedgerOperationErrorV2::ExperimentalCapacity);
            }
            self.payout_owners.insert(payout, human);
        }
        Ok(())
    }

    pub(super) fn apply(
        &mut self,
        config: &ConfigV2,
        accounts: &mut AccountsStateV2,
        sequence: u64,
        action: ExperimentalAction,
        preceding: &[SignedOperationV2],
        is_last: bool,
    ) -> Result<(), LedgerOperationErrorV2> {
        use LedgerOperationErrorV2 as Error;
        if sequence != self.next_operator_sequence {
            return Err(Error::ExperimentalSequence);
        }
        self.next_operator_sequence = sequence
            .checked_add(1)
            .ok_or(Error::ExperimentalArithmetic)?;
        match action {
            ExperimentalAction::Confirm {
                human,
                payout,
                checkpoint,
            } => {
                self.update_checkpoint(checkpoint)?;
                self.confirm(config, accounts, human, payout)?;
            }
            ExperimentalAction::Merge {
                duplicate,
                survivor,
                checkpoint,
            } => {
                self.update_checkpoint(checkpoint)?;
                if duplicate == survivor
                    || self.payout(survivor).is_none()
                    || self.payout(duplicate).is_none()
                {
                    return Err(Error::ExperimentalIdentity);
                }
                let entry = self
                    .humans
                    .get_mut(duplicate.as_bytes())
                    .ok_or(Error::ExperimentalIdentity)?;
                entry.merged_into = Some(survivor);
                self.supply.unique_humans = self
                    .supply
                    .unique_humans
                    .checked_sub(1)
                    .ok_or(Error::ExperimentalArithmetic)?;
            }
            ExperimentalAction::Checkpoint { checkpoint } => self.update_checkpoint(checkpoint)?,
            ExperimentalAction::Rotate {
                human,
                payout,
                checkpoint,
            } => {
                self.update_checkpoint(checkpoint)?;
                if self
                    .payout(human)
                    .filter(|current| *current != payout)
                    .is_none()
                {
                    return Err(Error::ExperimentalIdentity);
                }
                self.reserve_payout(config, human, payout)?;
                let entry = self
                    .humans
                    .get_mut(human.as_bytes())
                    .ok_or(Error::ExperimentalIdentity)?;
                entry.payout = payout;
            }
            ExperimentalAction::Mine {
                payout,
                preceding_operations,
                reward_nusa,
            } => {
                if !is_last
                    || operations_root_v2(config, preceding)
                        .map_err(Error::ExperimentalOperations)?
                        != preceding_operations
                {
                    return Err(Error::ExperimentalMiningPermit);
                }
                let human = self
                    .payout_owners
                    .get(&payout)
                    .ok_or(Error::ExperimentalPayout)?;
                if self.payout(*human) != Some(payout) {
                    return Err(Error::ExperimentalPayout);
                }
                if !REWARD_BANDS_BPS
                    .iter()
                    .any(|band| self.supply.reward(*band) == Some(reward_nusa))
                {
                    return Err(Error::ExperimentalReward);
                }
                if reward_nusa > 0 {
                    accounts.credit_issue(config, payout, reward_nusa)?;
                    self.supply.ordinary_nusa = self
                        .supply
                        .ordinary_nusa
                        .checked_add(reward_nusa)
                        .ok_or(Error::ExperimentalArithmetic)?;
                }
            }
        }
        Ok(())
    }

    fn update_checkpoint(&mut self, checkpoint: Hash256) -> Result<(), LedgerOperationErrorV2> {
        if checkpoint == Hash256::default() || checkpoint == self.checkpoint {
            return Err(LedgerOperationErrorV2::ExperimentalCheckpoint);
        }
        self.checkpoint = checkpoint;
        Ok(())
    }

    pub(super) fn root(&self) -> Hash256 {
        let mut bytes = b"MIRROR_EXPERIMENTAL_ADDITIVE_STATE_1".to_vec();
        bytes.extend_from_slice(&self.next_operator_sequence.to_le_bytes());
        bytes.extend_from_slice(self.checkpoint.as_bytes());
        for value in [
            self.supply.unique_humans,
            self.supply.grant_slots,
            self.supply.grants_nusa,
            self.supply.ordinary_nusa,
            self.humans.len() as u64,
        ] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        for (id, human) in &self.humans {
            bytes.extend_from_slice(id);
            bytes.extend_from_slice(human.payout.as_bytes());
            bytes.extend_from_slice(human.merged_into.unwrap_or_default().as_bytes());
        }
        bytes.extend_from_slice(&(self.payout_owners.len() as u64).to_le_bytes());
        for (address, owner) in &self.payout_owners {
            bytes.extend_from_slice(address.as_bytes());
            bytes.extend_from_slice(owner.as_bytes());
        }
        sha256d(&bytes)
    }

    pub(super) fn check_invariants(&self, issued: u64) -> Result<(), LedgerErrorV2> {
        if self.supply.total_issued() != Some(issued)
            || self.supply.grant_slots.checked_mul(BOOTSTRAP_GRANT_NUSA)
                != Some(self.supply.grants_nusa)
            || self.supply.grant_slots > BOOTSTRAP_MEMBER_LIMIT
        {
            return Err(LedgerErrorV2::ExperimentalInvariant);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirror_crypto::Keypair;
    use mirror_personhood::v2::{
        BootstrapDescriptor, CONFIG_VERSION, ConfigParameters, EXPERIMENTAL_PROFILE_VERSION,
        LimitsV2,
    };

    #[test]
    fn the_thousandth_grant_is_credited_and_the_next_is_not() {
        let key = Keypair::from_secret_bytes([1; 32]);
        let operator = Keypair::from_secret_bytes([2; 32]);
        let config = ConfigV2::new_experimental(
            ConfigParameters {
                format_version: CONFIG_VERSION,
                profile_version: EXPERIMENTAL_PROFILE_VERSION,
                network: Hash256::from_bytes([3; 32]),
                pow_bits: 0x2000_ffff,
                genesis_timestamp: 1,
                required_approvals: 1,
                evidence_profile: Hash256::from_bytes([4; 32]),
            },
            LimitsV2::default(),
            &[BootstrapDescriptor {
                public_key: key.public_key(),
                nonce: Hash256::from_bytes([5; 32]),
                evidence: Hash256::from_bytes([6; 32]),
            }],
            operator.public_key(),
        )
        .unwrap();
        let mut accounts = AccountsStateV2::from_config(&config).unwrap();
        let mut state = ExperimentalState::default();
        for index in 1..=1_001u64 {
            let mut bytes = [0; 32];
            bytes[..8].copy_from_slice(&index.to_le_bytes());
            let id = Hash256::from_bytes(bytes);
            let payout = Address::from_bytes(bytes);
            state.confirm(&config, &mut accounts, id, payout).unwrap();
            let expected = if index <= BOOTSTRAP_MEMBER_LIMIT {
                BOOTSTRAP_GRANT_NUSA
            } else {
                0
            };
            assert_eq!(accounts.account(payout).balance(), expected);
        }
        assert_eq!(state.supply().unique_humans, 1_001);
        assert_eq!(state.supply().grant_slots, BOOTSTRAP_MEMBER_LIMIT);
        assert_eq!(
            state.supply().grants_nusa,
            BOOTSTRAP_MEMBER_LIMIT * BOOTSTRAP_GRANT_NUSA
        );
        state.check_invariants(accounts.issued).unwrap();
        accounts.check_invariants(&config).unwrap();
    }
}
