use std::{
    error::Error,
    io::{self, IsTerminal, Read, Write},
    path::Path,
};

use mirror_core::{Address, v2::SignedTransferV2, v2::TransferBodyV2};
use mirror_crypto::{Hash256, Keypair, wallet::WALLET_FILE_LEN};
use mirror_node::private_files;
use mirror_personhood::v2::{LimitsV2, OperationHeaderV2};
use zeroize::Zeroizing;

const USAGE: &str = "\
mirror-wallet create DEST
mirror-wallet address WALLET
mirror-wallet backup WALLET DEST
mirror-wallet restore BACKUP DEST
mirror-wallet sign-transfer WALLET CONFIG ANCHOR_HEIGHT ANCHOR_HASH VALID_FROM VALID_UNTIL SEQUENCE RECIPIENT NUSA
Each command reads one password from redirected stdin.";

type Result<T> = std::result::Result<T, Box<dyn Error>>;

pub fn run() -> Result<()> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    match arguments.as_slice() {
        [] => return Err(USAGE.into()),
        [command] if command == "--help" || command == "help" => println!("{USAGE}"),
        [command, destination] if command == "create" => {
            let (key, bytes) = Keypair::create_wallet(&password()?)?;
            private_files::create(Path::new(destination), &bytes)?;
            print_address(&key);
        }
        [command, wallet] if command == "address" => {
            let key = open_wallet(wallet)?;
            print_address(&key);
        }
        [command, source, destination] if command == "backup" || command == "restore" => {
            let bytes = private_files::read(Path::new(source), WALLET_FILE_LEN)?;
            let key = Keypair::open_wallet(&bytes, &password()?)?;
            private_files::create(Path::new(destination), &bytes)?;
            print_address(&key);
        }
        [
            command,
            wallet,
            config,
            anchor_height,
            anchor_hash,
            valid_from,
            valid_until,
            sequence,
            recipient,
            amount,
        ] if command == "sign-transfer" => {
            let config_hash = Hash256::from_bytes(hex_32(config)?);
            let anchor_height: u64 = anchor_height.parse()?;
            let anchor_hash = Hash256::from_bytes(hex_32(anchor_hash)?);
            let valid_from: u64 = valid_from.parse()?;
            let valid_until: u64 = valid_until.parse()?;
            let actor_sequence = sequence.parse()?;
            let recipient = Address::from_bytes(hex_32(recipient)?);
            let amount = amount.parse()?;
            let limits = LimitsV2::default();
            if config_hash == Hash256::default()
                || anchor_hash == Hash256::default()
                || anchor_height >= valid_from
                || valid_from - anchor_height > limits.max_anchor_age
                || valid_until < valid_from
                || valid_until - valid_from >= limits.max_validity_blocks
                || amount == 0
            {
                return Err("invalid transfer context, amount or authorization window".into());
            }
            let key = open_wallet(wallet)?;
            let header = OperationHeaderV2 {
                config_hash,
                anchor_height,
                anchor_hash,
                valid_from,
                valid_until,
                actor_public_key: key.public_key(),
                actor_sequence,
            };
            let transfer = SignedTransferV2::sign(
                header,
                TransferBodyV2 {
                    recipient,
                    amount,
                    fee: 0,
                },
                &key,
            )?;
            let mut output = io::stdout().lock();
            for byte in transfer.encode() {
                write!(output, "{byte:02x}")?;
            }
            writeln!(output)?;
        }
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

fn open_wallet(path: &str) -> Result<Keypair> {
    let file = private_files::read(Path::new(path), WALLET_FILE_LEN)?;
    Ok(Keypair::open_wallet(&file, &password()?)?)
}

fn print_address(key: &Keypair) {
    println!(
        "address={} public_key={}",
        Address::from_public_key(&key.public_key()),
        key.public_key()
    );
}

fn password() -> Result<Zeroizing<Vec<u8>>> {
    let stdin = io::stdin();
    if stdin.is_terminal() {
        return Err("redirect a password to stdin from a secure source".into());
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(258));
    stdin.lock().take(258).read_to_end(&mut bytes)?;
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
    }
    if !(8..=256).contains(&bytes.len()) || bytes.contains(&b'\n') {
        return Err("provide one password containing 8 to 256 bytes".into());
    }
    Ok(bytes)
}

fn hex_32(value: &str) -> Result<[u8; 32]> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    {
        return Err("expected 64 lowercase hexadecimal characters".into());
    }
    let mut bytes = [0; 32];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[index * 2..index * 2 + 2], 16)?;
    }
    Ok(bytes)
}
