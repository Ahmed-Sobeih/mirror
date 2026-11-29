#![cfg(target_os = "linux")]

use std::{
    fs,
    io::Write,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
    process::{Command, Output, Stdio},
};

use mirror_core::{Address, v2::SignedTransferV2};
use mirror_crypto::{Hash256, PublicKey};
use mirror_personhood::v2::{BootstrapDescriptor, ConfigParameters, ConfigV2, LimitsV2};

fn wallet(directory: &Path, arguments: &[&str], password: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_mirror-wallet"))
        .current_dir(directory)
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(password).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn creates_backs_up_restores_and_signs_from_a_fresh_encrypted_wallet() {
    let mut random_name = [0; 32];
    getrandom::fill(&mut random_name).unwrap();
    let directory = std::env::temp_dir().join(format!(
        "mirror-wallet-{}",
        Hash256::from_bytes(random_name)
    ));
    fs::create_dir(&directory).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(directory.clone());
    let password = b"controlled-test-password\n";
    let create = wallet(&directory, &["create", "key"], password);
    assert!(create.status.success());
    assert_eq!(
        fs::metadata(directory.join("key"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    let another = wallet(&directory, &["create", "other"], password);
    assert!(another.status.success());
    assert_ne!(create.stdout, another.stdout);
    let original = fs::read(directory.join("key")).unwrap();
    let untouched = wallet(&directory, &["create", "key"], password);
    assert!(!untouched.status.success());
    assert_eq!(fs::read(directory.join("key")).unwrap(), original);

    let backup = wallet(&directory, &["backup", "key", "backup"], password);
    assert!(backup.status.success());
    assert_eq!(backup.stdout, create.stdout);
    assert_eq!(fs::read(directory.join("backup")).unwrap(), original);
    fs::remove_file(directory.join("key")).unwrap();
    assert!(
        !wallet(
            &directory,
            &["restore", "backup", "key"],
            b"wrong-test-password"
        )
        .status
        .success()
    );
    assert!(!directory.join("key").exists());
    let restore = wallet(&directory, &["restore", "backup", "key"], password);
    assert!(restore.status.success());
    assert_eq!(restore.stdout, create.stdout);
    symlink("key", directory.join("link")).unwrap();
    assert!(
        !wallet(&directory, &["address", "link"], password)
            .status
            .success()
    );
    let mut corrupt = original;
    corrupt[46] ^= 1;
    fs::write(directory.join("key"), &corrupt).unwrap();
    assert!(
        !wallet(&directory, &["address", "key"], password)
            .status
            .success()
    );
    fs::write(
        directory.join("key"),
        fs::read(directory.join("backup")).unwrap(),
    )
    .unwrap();

    let config = ConfigV2::new(
        ConfigParameters {
            format_version: 2,
            profile_version: 1,
            network: Hash256::from_bytes([13; 32]),
            pow_bits: 0x207f_ffff,
            genesis_timestamp: 1,
            required_approvals: 1,
            evidence_profile: Hash256::from_bytes([21; 32]),
        },
        LimitsV2::default(),
        &[BootstrapDescriptor {
            public_key: PublicKey::from_bytes([1; 32]),
            nonce: Hash256::from_bytes([2; 32]),
            evidence: Hash256::from_bytes([3; 32]),
        }],
        &[],
    )
    .unwrap();
    let anchor = Hash256::from_bytes([29; 32]);
    let recipient = Address::from_bytes([34; 32]);
    let signed = wallet(
        &directory,
        &[
            "sign-transfer",
            "key",
            &config.context().to_hex(),
            "22",
            &anchor.to_hex(),
            "23",
            "25",
            "4",
            &recipient.to_string(),
            "170",
        ],
        password,
    );
    assert!(
        signed.status.success(),
        "{}",
        String::from_utf8_lossy(&signed.stderr)
    );
    let text = std::str::from_utf8(&signed.stdout)
        .unwrap()
        .strip_suffix('\n')
        .unwrap();
    let bytes: Vec<_> = (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect();
    let operation = SignedTransferV2::decode(&config, &bytes).unwrap();
    operation.verify_signature().unwrap();
    assert_eq!(operation.header().config_hash, config.context());
    assert_eq!(operation.header().anchor_hash, anchor);
    assert_eq!(operation.header().anchor_height, 22);
    assert_eq!(operation.header().valid_from, 23);
    assert_eq!(operation.header().valid_until, 25);
    assert_eq!(operation.header().actor_sequence, 4);
    assert_eq!(operation.body().recipient, recipient);
    assert_eq!(operation.body().amount, 170);
    assert_eq!(operation.body().fee, 0);
    assert!(
        std::str::from_utf8(&create.stdout)
            .unwrap()
            .starts_with(&format!("address={}", operation.sender()))
    );
}
