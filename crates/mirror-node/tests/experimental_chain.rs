#![cfg(target_os = "linux")]

use mirror_chain::v2::{ChainV2, ForkChoiceV2, compare_branches_v2};
use mirror_core::{
    Address,
    monetary_policy::BOOTSTRAP_GRANT_NUSA,
    v2::{
        BlockHeaderV2, BlockV2, SignedOperationV2, SignedTransferV2, TransferBodyV2,
        experimental::ExperimentalAction,
    },
};
use mirror_crypto::{Hash256, Keypair};
use mirror_node::experimental::{batch, network};
use mirror_personhood::v2::OperationHeaderV2;

fn fixture() -> (ChainV2, Keypair, Address, Hash256, Keypair) {
    let operator = Keypair::generate().unwrap();
    let seed = Keypair::generate().unwrap();
    let config = network::configure(operator.public_key(), &[seed.public_key()]).unwrap();
    let chain = network::genesis(&config, &[config.sign_seed(0, &seed).unwrap()]).unwrap();
    (
        chain,
        operator,
        Address::from_public_key(&seed.public_key()),
        config.seed_id(0).unwrap(),
        seed,
    )
}

fn next(
    chain: &mut ChainV2,
    operator: &Keypair,
    payout: Address,
    operations: Vec<SignedOperationV2>,
    band: u16,
) {
    let operations = batch::authorize(chain, operations, payout, band, operator).unwrap();
    let parent = chain.blocks().last().unwrap();
    let proposal = chain
        .prepare_candidate(parent.header().timestamp() + 1, &operations)
        .unwrap();
    let (block, _) = batch::work(chain, &proposal, || false).unwrap();
    chain.append(block).unwrap();
}

fn sign(chain: &ChainV2, operator: &Keypair, action: ExperimentalAction) -> SignedOperationV2 {
    batch::sign(
        chain,
        action,
        chain
            .ledger()
            .experimental()
            .unwrap()
            .next_operator_sequence(),
        operator,
    )
    .unwrap()
}

fn digest(byte: u8) -> Hash256 {
    Hash256::from_bytes([byte; 32])
}

#[test]
fn canonical_confirmation_reward_merge_and_pause_preserve_balances() {
    let (mut chain, operator, mining, seed_id, seed) = fixture();
    let second = Address::from_bytes([2; 32]);
    let enrollment = sign(
        &chain,
        &operator,
        ExperimentalAction::Confirm {
            human: digest(2),
            payout: second,
            checkpoint: digest(3),
        },
    );
    next(&mut chain, &operator, mining, vec![enrollment], 11_000);
    assert_eq!(
        chain.ledger().account(second).balance(),
        BOOTSTRAP_GRANT_NUSA
    );

    for _ in 0..20 {
        next(&mut chain, &operator, mining, vec![], 10_000);
    }
    let before = chain.ledger().experimental().unwrap().supply();
    assert_eq!(
        (
            before.unique_humans,
            before.grant_slots,
            before.grants_nusa,
            before.ordinary_nusa
        ),
        (2, 2, 200_000_000, 2_110_000)
    );

    let merge = sign(
        &chain,
        &operator,
        ExperimentalAction::Merge {
            duplicate: digest(2),
            survivor: seed_id,
            checkpoint: digest(4),
        },
    );
    next(&mut chain, &operator, mining, vec![merge], 11_000);
    let after = chain.ledger().experimental().unwrap().supply();
    assert_eq!(after.unique_humans, 1);
    assert_eq!(after.grant_slots, 2);
    assert_eq!(after.grants_nusa, before.grants_nusa);
    assert_eq!(after.ordinary_nusa, before.ordinary_nusa);
    assert!(after.total_issued().unwrap() > after.allowance().unwrap());
    assert_eq!(
        chain.ledger().account(second).balance(),
        BOOTSTRAP_GRANT_NUSA
    );

    let height = chain.height();
    let transfer = SignedTransferV2::sign(
        OperationHeaderV2 {
            config_hash: chain.config().context(),
            anchor_height: height,
            anchor_hash: chain.tip_hash(),
            valid_from: height + 1,
            valid_until: height + 1,
            actor_public_key: seed.public_key(),
            actor_sequence: 0,
        },
        TransferBodyV2 {
            recipient: second,
            amount: 10_000,
            fee: 0,
        },
        &seed,
    )
    .unwrap();
    next(&mut chain, &operator, mining, vec![transfer.into()], 10_000);
    assert_eq!(
        chain.ledger().account(second).balance(),
        BOOTSTRAP_GRANT_NUSA + 10_000
    );
    assert_eq!(
        chain
            .ledger()
            .experimental()
            .unwrap()
            .supply()
            .ordinary_nusa,
        before.ordinary_nusa
    );

    let later = Address::from_bytes([5; 32]);
    let confirm = sign(
        &chain,
        &operator,
        ExperimentalAction::Confirm {
            human: digest(6),
            payout: later,
            checkpoint: digest(5),
        },
    );
    next(&mut chain, &operator, mining, vec![confirm], 9_000);
    let after = chain.ledger().experimental().unwrap().supply();
    assert_eq!(
        (after.unique_humans, after.grant_slots, after.ordinary_nusa),
        (2, 3, 2_200_000)
    );

    let duplicate_grant = sign(
        &chain,
        &operator,
        ExperimentalAction::Confirm {
            human: digest(2),
            payout: Address::from_bytes([7; 32]),
            checkpoint: digest(7),
        },
    );
    assert!(batch::authorize(&chain, vec![duplicate_grant], mining, 10_000, &operator).is_err());
    let reused_wallet = sign(
        &chain,
        &operator,
        ExperimentalAction::Confirm {
            human: digest(7),
            payout: second,
            checkpoint: digest(7),
        },
    );
    assert!(batch::authorize(&chain, vec![reused_wallet], mining, 10_000, &operator).is_err());
}

#[test]
fn permit_body_signature_context_and_cancellation_are_enforced() {
    let (chain, operator, mining, _, _) = fixture();
    let timestamp = chain.genesis().header().timestamp() + 1;
    assert!(chain.prepare_candidate(timestamp, &[]).is_err());
    let valid = batch::authorize(&chain, vec![], mining, 10_000, &operator).unwrap();
    let proposal = chain.prepare_candidate(timestamp, &valid).unwrap();
    assert!(batch::work(&chain, &proposal, || true).is_err());
    let changed = sign(
        &chain,
        &operator,
        ExperimentalAction::Checkpoint {
            checkpoint: digest(5),
        },
    );
    assert!(
        chain
            .prepare_candidate(timestamp, &[changed, valid[0]])
            .is_err()
    );
    let mut bytes = valid[0].encode();
    *bytes.last_mut().unwrap() ^= 1;
    let corrupt = SignedOperationV2::decode(chain.config(), &bytes).unwrap();
    assert!(chain.prepare_candidate(timestamp, &[corrupt]).is_err());
    let good = proposal.header();
    let false_root = BlockHeaderV2::new(
        good.config_hash(),
        good.height(),
        good.previous_hash(),
        good.operations_root(),
        digest(99),
        good.timestamp(),
        good.pow_bits(),
        0,
    );
    let false_proposal = BlockV2::new(chain.config(), false_root, &valid).unwrap();
    let (invalid, _) = batch::work(&chain, &false_proposal, || false).unwrap();
    let mut unchanged = chain.clone();
    assert!(matches!(
        unchanged.append(invalid),
        Err(mirror_chain::v2::ChainErrorV2::WrongLedgerRoot)
    ));
    assert_eq!(unchanged.checkpoint(), chain.checkpoint());
    let wrong_reward = sign(
        &chain,
        &operator,
        ExperimentalAction::Mine {
            payout: mining,
            preceding_operations: mirror_core::v2::operations_root_v2(chain.config(), &[]).unwrap(),
            reward_nusa: 10_000_000,
        },
    );
    assert!(chain.prepare_candidate(timestamp, &[wrong_reward]).is_err());
    let imposter = Keypair::generate().unwrap();
    assert!(batch::authorize(&chain, vec![], mining, 10_000, &imposter).is_err());
}

#[test]
fn a_grant_and_private_checkpoint_follow_the_selected_replayed_fork() {
    let (genesis, operator, mining, human, _) = fixture();
    let mut left = genesis.clone();
    let mut right = genesis;
    let recipient = Address::from_bytes([12; 32]);
    let confirmation = ExperimentalAction::Confirm {
        human: digest(13),
        payout: recipient,
        checkpoint: digest(14),
    };
    let approved = sign(&left, &operator, confirmation);
    next(&mut left, &operator, mining, vec![approved], 10_000);
    assert_eq!(
        left.ledger().account(recipient).balance(),
        BOOTSTRAP_GRANT_NUSA
    );

    let rotated = Address::from_bytes([11; 32]);
    let rotate = sign(
        &right,
        &operator,
        ExperimentalAction::Rotate {
            human,
            payout: rotated,
            checkpoint: digest(15),
        },
    );
    next(&mut right, &operator, rotated, vec![rotate], 9_500);
    next(&mut right, &operator, rotated, vec![], 9_500);
    let replayed = ChainV2::replay(right.manifest(), right.blocks(), right.checkpoint()).unwrap();
    assert_eq!(
        compare_branches_v2(left.manifest().identity(), &left, &replayed)
            .unwrap()
            .choice(),
        ForkChoiceV2::PreferCandidate
    );
    assert_eq!(replayed.ledger().account(recipient).balance(), 0);
    assert_eq!(
        replayed.ledger().experimental().unwrap().checkpoint(),
        digest(15)
    );
    assert_eq!(
        replayed
            .ledger()
            .experimental()
            .unwrap()
            .supply()
            .grant_slots,
        1
    );
    assert!(batch::authorize(&replayed, vec![approved], rotated, 10_000, &operator).is_err());

    let reauthorized = sign(&right, &operator, confirmation);
    next(&mut right, &operator, rotated, vec![reauthorized], 10_000);
    assert_eq!(
        right.ledger().account(recipient).balance(),
        BOOTSTRAP_GRANT_NUSA
    );
    let double = sign(&right, &operator, confirmation);
    assert!(batch::authorize(&right, vec![double], rotated, 10_000, &operator).is_err());
}
