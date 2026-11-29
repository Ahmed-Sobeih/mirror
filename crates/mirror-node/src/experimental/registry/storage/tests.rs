use super::*;
use crate::experimental::network;
use crate::experimental::registry::Capture;
use mirror_chain::v2::{ForkChoiceV2, compare_branches_v2};

fn mine(chain: &mut ChainV2, operations: &[SignedOperationV2]) {
    let timestamp = chain.blocks().last().unwrap().header().timestamp() + 1;
    let proposal = chain.prepare_candidate(timestamp, operations).unwrap();
    let (mined, _) = batch::work(chain, &proposal, || false).unwrap();
    chain.append(mined).unwrap();
}

#[test]
fn private_snapshot_returns_to_the_selected_branch_after_reopen_and_reorg() {
    let key = Keypair::generate().unwrap();
    let operator = Keypair::generate().unwrap();
    let config = network::configure(operator.public_key(), &[key.public_key()]).unwrap();
    let mut chain = network::genesis(&config, &[config.sign_seed(0, &key).unwrap()]).unwrap();
    let temporary = std::env::temp_dir().join(format!(
        "mirror-registry-test-{}",
        hash(random_id().unwrap())
    ));
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(temporary.clone());
    let registry = Registry::create(&temporary).unwrap();
    let capture: Capture = serde_json::from_value(serde_json::json!({
        "version": 1, "source": "controlled",
        "fingerprint": {"finger": "left_little", "quality": 80, "features": [25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40]},
        "ecg": {"quality": 90, "beats": 20, "rr_ms": 700, "pr_ms": 150, "qrs_ms": 90, "qtc_ms": 400, "p_uv": 100, "r_uv": 1000},
    })).unwrap();
    let first = registry
        .initialize(
            &chain,
            &operator,
            ClockMode::Controlled,
            "1",
            vec![BootstrapCapture {
                seed_index: 0,
                city: "origin".into(),
                capture,
            }],
            super::super::DEFAULT_PERIOD_DAYS,
        )
        .unwrap();
    mine(&mut chain, &first);
    let mut alternate = chain.clone();
    let mining = SignedRequest::sign(&chain, Request::Mine, &key).unwrap();

    let move_city = SignedRequest::sign(
        &chain,
        Request::MoveCity {
            city: "first".into(),
        },
        &key,
    )
    .unwrap();
    let primary = registry
        .apply(&chain, &operator, "2", &[move_city], &mining)
        .unwrap();
    mine(&mut chain, &primary);
    let left_inbox = SignedRequest::sign(&chain, Request::Inbox, &key).unwrap();
    assert_eq!(
        registry.inbox(&chain, &left_inbox).unwrap()["city"],
        "first"
    );

    let move_city = SignedRequest::sign(
        &alternate,
        Request::MoveCity {
            city: "alternate".into(),
        },
        &key,
    )
    .unwrap();
    let competing = registry
        .apply(&alternate, &operator, "2", &[move_city], &mining)
        .unwrap();
    mine(&mut alternate, &competing);
    let alternate_miner = SignedRequest::sign(&alternate, Request::Mine, &key).unwrap();
    let extension = registry
        .authorize(&alternate, &operator, "3", &alternate_miner, vec![])
        .unwrap();
    mine(&mut alternate, &extension);
    assert_eq!(
        compare_branches_v2(chain.manifest().identity(), &chain, &alternate)
            .unwrap()
            .choice(),
        ForkChoiceV2::PreferCandidate
    );

    drop(registry);
    let restored = Registry::open(&temporary).unwrap();
    let replayed = ChainV2::replay(
        alternate.manifest(),
        alternate.blocks(),
        alternate.checkpoint(),
    )
    .unwrap();
    let request = SignedRequest::sign(&replayed, Request::Inbox, &key).unwrap();
    assert_eq!(
        restored.inbox(&replayed, &request).unwrap()["city"],
        "alternate"
    );
    assert!(restored.inbox(&replayed, &left_inbox).is_err());
    assert_eq!(
        restored.inbox(&chain, &left_inbox).unwrap()["city"],
        "first"
    );
    assert!(
        restored
            .authorize(&replayed, &operator, "3", &mining, vec![])
            .is_err()
    );
}
