//! Read-only GUI projections over the existing verified chain.
use std::{collections::BTreeSet, path::Path};

use mirror_chain::v2::{ChainV2, ManifestIdentityV2, manifest::MAX_MANIFEST_BYTES_V2};
use mirror_core::{
    Address,
    v2::{BlockV2, MIN_ENCODED_BLOCK_LEN_V2, SignedOperationV2, experimental::ExperimentalAction},
};
use mirror_crypto::sha256d;
use mirror_node::experimental::{CommandResult, hex, network, read_public};
use mirror_personhood::v2::ConfigV2;

use super::operator::identity;

/// The explicit local bundle supplies suggested pins. Peer connections still
/// use separately confirmed pins and the full existing validators.
pub fn bundle(directory: &Path) -> CommandResult<()> {
    let manifest = read_public(&directory.join("manifest.mnm2"), MAX_MANIFEST_BYTES_V2)?;
    let length = manifest.get(6..10).ok_or("invalid local manifest")?;
    let length = u32::from_le_bytes(length.try_into()?) as usize;
    let config = ConfigV2::decode(
        manifest
            .get(10..10 + length)
            .ok_or("invalid local manifest")?,
    )?;
    let bytes = read_public(&directory.join("genesis.mrb2"), MIN_ENCODED_BLOCK_LEN_V2)?;
    let genesis = BlockV2::decode(&config, &bytes)?.hash();
    let chain = network::load_genesis(
        directory,
        ManifestIdentityV2 {
            config_hash: config.context(),
            genesis_hash: genesis,
        },
    )?;
    let operator = chain
        .config()
        .experimental_operator()
        .ok_or("missing operator key")?;
    let seeds: Vec<_> = chain
        .manifest()
        .bootstrap()
        .seeds()
        .iter()
        .map(|seed| {
            serde_json::json!({
                "public_key": seed.public_key().to_string(),
                "address": Address::from_public_key(&seed.public_key()).to_string(),
            })
        })
        .collect();
    println!(
        "{}",
        serde_json::json!({
            "config": config.context().to_hex(), "genesis": genesis.to_hex(),
            "operator": operator.to_string(), "seeds": seeds,
        })
    );
    Ok(())
}

pub fn peer(
    peer: &str,
    config: &str,
    genesis: &str,
    address: &str,
    wanted: &[String],
) -> CommandResult<()> {
    let received = network::receive(peer.parse()?, identity(config, genesis)?)?;
    show(received.chain(), address, wanted)
}

pub fn show(chain: &ChainV2, address: &str, wanted: &[String]) -> CommandResult<()> {
    if wanted.len() > 128 {
        return Err("too many tracked operations".into());
    }
    let wanted = wanted
        .iter()
        .map(|hash| hex::<32>(hash))
        .collect::<CommandResult<BTreeSet<_>>>()?;
    let address = if address == "-" {
        None
    } else {
        Some(Address::from_bytes(hex(address)?))
    };
    let state = chain
        .ledger()
        .experimental()
        .ok_or("experimental profile required")?;
    let supply = state.supply();
    let mut confirmed = serde_json::Map::new();
    let mut last_reward = None;
    if address.is_some() || !wanted.is_empty() {
        for block in chain.blocks() {
            let height = block.header().height();
            for operation in block.operations() {
                if !wanted.is_empty() {
                    let digest = sha256d(&operation.encode());
                    if wanted.contains(digest.as_bytes()) {
                        confirmed.insert(digest.to_hex(), serde_json::json!(height));
                    }
                }
                if let SignedOperationV2::Experimental(operation) = operation
                    && let ExperimentalAction::Mine {
                        payout,
                        reward_nusa,
                        ..
                    } = operation.action()
                    && Some(payout) == address
                {
                    last_reward = Some(serde_json::json!({
                        "height": height, "nusa": reward_nusa.to_string(),
                    }));
                }
            }
        }
    }
    let account = address.map(|address| {
        let account = chain.ledger().account(address);
        serde_json::json!({
            "address": address.to_string(),
            "nusa": account.balance().to_string(),
            "sequence": account.next_sequence().to_string(),
        })
    });
    let ordinary_allowance = supply
        .ordinary_allowance()
        .ok_or("ordinary allowance overflow")?;
    println!(
        "{}",
        serde_json::json!({
            "height": chain.height(), "tip": chain.tip_hash().to_hex(),
            "checkpoint": state.checkpoint().to_hex(), "humans": supply.unique_humans,
            "grants": supply.grant_slots, "issued": supply.total_issued().ok_or("issued supply overflow")?.to_string(),
            "allowance": supply.allowance().ok_or("combined allowance overflow")?.to_string(),
            "remaining": ordinary_allowance.saturating_sub(supply.ordinary_nusa).to_string(),
            "base_reward": mirror_state::v2::experimental::BASE_REWARD_NUSA.to_string(),
            "account": account, "latest_reward": last_reward, "confirmed": confirmed,
        })
    );
    Ok(())
}
