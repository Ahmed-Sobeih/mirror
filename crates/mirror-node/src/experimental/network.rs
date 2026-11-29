//! Construct fresh network pins. Reopening, sync and adoption use the V2 validators.
use std::{net::SocketAddr, path::Path, time::Duration};

use mirror_chain::v2::{
    ChainV2, ManifestIdentityV2, NetworkManifestV2, manifest::MAX_MANIFEST_BYTES_V2,
};
use mirror_consensus::v2::{MAX_MINING_ATTEMPTS_V2, mine_header_v2};
use mirror_core::v2::{BlockHeaderV2, BlockV2, MIN_ENCODED_BLOCK_LEN_V2, operations_root_v2};
use mirror_crypto::{Hash256, PublicKey, SignatureBytes, sha256d};
use mirror_network::v2::{
    ReceivedCandidateV2,
    session::{MAX_SESSION_WIRE_BYTES_V2, PeerSessionsV2, SessionLimitsV2},
};
use mirror_personhood::v2::{
    BootstrapDescriptor, CONFIG_VERSION, ConfigParameters, ConfigV2, EXPERIMENTAL_PROFILE_VERSION,
    LimitsV2,
};
use mirror_state::v2::LedgerV2;

use super::{CommandResult, random_hash, read_public, unix_time};

pub fn configure(operator: PublicKey, seed_keys: &[PublicKey]) -> CommandResult<ConfigV2> {
    let mut seeds = Vec::new();
    for &public_key in seed_keys {
        seeds.push(BootstrapDescriptor {
            public_key,
            nonce: random_hash()?,
            evidence: random_hash()?,
        });
    }
    let parameters = ConfigParameters {
        format_version: CONFIG_VERSION,
        profile_version: EXPERIMENTAL_PROFILE_VERSION,
        network: random_hash()?,
        pow_bits: 0x2000_ffff,
        genesis_timestamp: unix_time()?,
        required_approvals: 1,
        evidence_profile: sha256d(b"MIRROR_LEFT_LITTLE_FINGER_ECG_BASELINE_1"),
    };
    Ok(ConfigV2::new_experimental(
        parameters,
        LimitsV2::default(),
        &seeds,
        operator,
    )?)
}

pub fn genesis(config: &ConfigV2, proofs: &[SignatureBytes]) -> CommandResult<ChainV2> {
    if config.experimental_operator().is_none() {
        return Err("experimental profile required".into());
    }
    let bootstrap = config.verify_bootstrap(proofs)?;
    let ledger = LedgerV2::bootstrap(&bootstrap)?;
    let header = BlockHeaderV2::new(
        config.context(),
        0,
        Hash256::default(),
        operations_root_v2(config, &[])?,
        ledger.root()?,
        config.parameters().genesis_timestamp,
        config.parameters().pow_bits,
        0,
    );
    let mined = mine_header_v2(header, config.parameters().pow_bits, MAX_MINING_ATTEMPTS_V2)?;
    let block = BlockV2::new(config, mined.header, &[])?;
    let manifest = NetworkManifestV2::new(config, proofs, mined.hash)?;
    Ok(ChainV2::from_genesis(&manifest, block)?)
}

pub fn load_genesis(directory: &Path, identity: ManifestIdentityV2) -> CommandResult<ChainV2> {
    let manifest = read_public(&directory.join("manifest.mnm2"), MAX_MANIFEST_BYTES_V2)?;
    let manifest = NetworkManifestV2::decode_for(&manifest, identity)?;
    if manifest.config().experimental_operator().is_none() {
        return Err("experimental profile required".into());
    }
    let genesis = read_public(&directory.join("genesis.mrb2"), MIN_ENCODED_BLOCK_LEN_V2)?;
    let genesis = BlockV2::decode(manifest.config(), &genesis)?;
    Ok(ChainV2::from_genesis(&manifest, genesis)?)
}

pub fn sessions() -> PeerSessionsV2 {
    PeerSessionsV2::new(
        SessionLimitsV2::new(1, MAX_SESSION_WIRE_BYTES_V2, Duration::from_secs(3))
            .expect("fixed profile session limits"),
    )
}

pub fn receive(
    address: SocketAddr,
    identity: ManifestIdentityV2,
) -> CommandResult<ReceivedCandidateV2> {
    let received = sessions().request(address, identity)?;
    if received.chain().config().experimental_operator().is_none() {
        return Err("experimental profile required".into());
    }
    Ok(received)
}
