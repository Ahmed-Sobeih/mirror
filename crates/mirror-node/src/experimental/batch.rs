//! Operator-authorized ordered batches and the existing finite pending pool.
use std::{fmt::Write, path::Path};

use mirror_chain::v2::ChainV2;
use mirror_consensus::v2::{MAX_MINING_ATTEMPTS_V2, mine_header_v2_cancellable};
use mirror_core::{
    Address,
    v2::{
        BlockV2, SignedOperationV2,
        experimental::{ExperimentalAction, SignedExperimentalOperation},
        operations_root_v2,
    },
};
use mirror_crypto::Keypair;
use mirror_personhood::v2::OperationHeaderV2;

use crate::v2::pool::{
    MAX_POOL_BATCH_BYTES_V2, MAX_POOL_BATCH_OPERATIONS_V2, MAX_POOL_OPERATION_BYTES_V2,
    MAX_POOL_WORK_UNITS_V2, PendingPoolLimitsV2, PendingPoolV2,
};

use super::{CommandResult, is_lower_hex, read_public};

pub const MAX_BATCH_BYTES: usize =
    MAX_POOL_BATCH_OPERATIONS_V2 * (2 * MAX_POOL_OPERATION_BYTES_V2 + 1);

pub fn read_batch(path: &Path) -> CommandResult<Vec<u8>> {
    read_public(path, MAX_BATCH_BYTES)
}

pub fn records(bytes: &[u8]) -> CommandResult<Vec<Vec<u8>>> {
    let Some(bytes) = bytes.strip_suffix(b"\n") else {
        return Err("a batch must contain LF-terminated lowercase hexadecimal records".into());
    };
    if bytes.len() >= MAX_BATCH_BYTES {
        return Err("batch exceeds byte limit".into());
    }
    let mut records = Vec::new();
    for line in bytes.split(|byte| *byte == b'\n') {
        if line.len() < 2
            || line.len() > 2 * MAX_POOL_OPERATION_BYTES_V2
            || line.len() % 2 != 0
            || !line.iter().copied().all(is_lower_hex)
        {
            return Err("invalid signed operation record".into());
        }
        if records.len() == MAX_POOL_BATCH_OPERATIONS_V2 {
            return Err("batch exceeds operation limit".into());
        }
        let line = std::str::from_utf8(line)?;
        let mut record = Vec::with_capacity(line.len() / 2);
        for index in (0..line.len()).step_by(2) {
            record.push(u8::from_str_radix(&line[index..index + 2], 16)?);
        }
        records.push(record);
    }
    Ok(records)
}

pub fn encode(operations: &[SignedOperationV2]) -> String {
    let mut text = String::new();
    for operation in operations {
        for byte in operation.encode() {
            write!(text, "{byte:02x}").expect("writing to String");
        }
        text.push('\n');
    }
    text
}

pub fn evaluate(chain: &ChainV2, bytes: &[u8]) -> CommandResult<Vec<SignedOperationV2>> {
    let records = records(bytes)?;
    let mut pending = PendingPoolV2::new(
        chain,
        PendingPoolLimitsV2 {
            max_entries: MAX_POOL_BATCH_OPERATIONS_V2,
            max_encoded_bytes: MAX_POOL_BATCH_OPERATIONS_V2 * MAX_POOL_OPERATION_BYTES_V2,
            max_batch_operations: MAX_POOL_BATCH_OPERATIONS_V2,
            max_batch_bytes: MAX_POOL_BATCH_BYTES_V2,
            max_work_units: MAX_POOL_WORK_UNITS_V2,
        },
    )?;
    for record in &records {
        pending.admit(chain, record)?;
    }
    let evaluated = pending.evaluate(chain, records.len())?;
    Ok(evaluated.operations().to_vec())
}

pub fn sign(
    chain: &ChainV2,
    action: ExperimentalAction,
    actor_sequence: u64,
    key: &Keypair,
) -> CommandResult<SignedOperationV2> {
    if chain.config().experimental_operator() != Some(key.public_key()) {
        return Err("wallet is not the pinned experimental operator".into());
    }
    let height = chain.height().checked_add(1).ok_or("height exhausted")?;
    let header = OperationHeaderV2 {
        config_hash: chain.config().context(),
        anchor_height: chain.height(),
        anchor_hash: chain.tip_hash(),
        valid_from: height,
        valid_until: height,
        actor_public_key: key.public_key(),
        actor_sequence,
    };
    Ok(SignedOperationV2::Experimental(
        SignedExperimentalOperation::sign(header, action, key)?,
    ))
}

/// Build the last operation after an authenticated private eligibility decision.
pub fn authorize(
    chain: &ChainV2,
    mut operations: Vec<SignedOperationV2>,
    payout: Address,
    band: u16,
    operator: &Keypair,
) -> CommandResult<Vec<SignedOperationV2>> {
    if operations.len() >= MAX_POOL_BATCH_OPERATIONS_V2 {
        return Err("one batch position is required for the mining permit".into());
    }
    let staged = chain.ledger().stage_operations(chain, &operations)?;
    let state = staged
        .experimental()
        .ok_or("experimental profile required")?;
    let action = ExperimentalAction::Mine {
        payout,
        preceding_operations: operations_root_v2(chain.config(), &operations)?,
        reward_nusa: state
            .supply()
            .reward(band)
            .ok_or("invalid standing reward band")?,
    };
    operations.push(sign(
        chain,
        action,
        state.next_operator_sequence(),
        operator,
    )?);
    // Validate the exact final permit, including payout identity and headroom.
    chain.ledger().stage_operations(chain, &operations)?;
    Ok(operations)
}

pub fn work(
    chain: &ChainV2,
    proposed: &BlockV2,
    stopped: impl FnMut() -> bool,
) -> CommandResult<(BlockV2, u64)> {
    let result = mine_header_v2_cancellable(
        *proposed.header(),
        chain.config().parameters().pow_bits,
        MAX_MINING_ATTEMPTS_V2,
        stopped,
    )?;
    Ok((
        BlockV2::new(chain.config(), result.header, proposed.operations())?,
        result.attempts,
    ))
}
