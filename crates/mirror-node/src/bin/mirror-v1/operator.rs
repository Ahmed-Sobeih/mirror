use std::{
    collections::BTreeSet,
    fs::{self, DirBuilder, File},
    io,
    net::{SocketAddr, TcpListener},
    os::unix::fs::DirBuilderExt,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use mirror_chain::v2::{ChainV2, ManifestIdentityV2};
use mirror_core::{Address, v2::SignedOperationV2};
use mirror_crypto::{Hash256, PublicKey, SignatureBytes, sha256d};
use mirror_node::{
    experimental::{
        CommandResult, batch, hex, network, open_wallet, read_public,
        registry::{BootstrapCapture, Registry, check_bootstrap},
        unix_time,
    },
    private_files,
    signals::Signals,
    v2::{NodeControlV2, NodeStatusV2},
};
use mirror_personhood::v2::{ConfigV2, MAX_CONFIG_BYTES};
use mirror_storage::v2::{ReplacementRecoveryActionV2, ReplacementStoreV2};

const USAGE: &str = "\
mirror-v1 configure CONFIG_FILE PROTECTED_SEEDS_JSON OPERATOR_PUBLIC_KEY SEED_PUBLIC_KEY [SEED_PUBLIC_KEY...]
mirror-v1 approve-seed CONFIG_FILE CONFIG_PIN SEED_INDEX SEED_WALLET < password
mirror-v1 genesis NETWORK_DIR CONFIG_FILE CONFIG_PIN SEED_PROOF [SEED_PROOF...]
mirror-v1 init DATA NETWORK_DIR CONFIG_PIN GENESIS_PIN
mirror-v1 run DATA CONFIG_PIN GENESIS_PIN LISTEN [PEER...]
mirror-v1 query PEER CONFIG_PIN GENESIS_PIN [ADDRESS]
mirror-v1 bundle NETWORK_DIR
mirror-v1 observe PEER CONFIG_PIN GENESIS_PIN ADDRESS_OR_DASH [SIGNED_BYTE_HASH...]
mirror-v1 observe-stopped DATA CONFIG_PIN GENESIS_PIN ADDRESS_OR_DASH [SIGNED_BYTE_HASH...]
mirror-v1 inspect DATA CONFIG_PIN GENESIS_PIN [ADDRESS]
mirror-v1 submit DATA SIGNED_BATCH
mirror-v1 recover DATA CONFIG_PIN GENESIS_PIN complete|retain-old
mirror-v1 verify --help
mirror-v1 authorize-bootstrap PEER CONFIG_PIN GENESIS_PIN OPERATOR_WALLET SEED_INDEX [TRANSFER_BATCH] < password";

const PENDING: &str = "pending.batch";
const POLL_INTERVAL: Duration = Duration::from_secs(1);

pub fn run() -> CommandResult<()> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    match arguments.as_slice() {
        [command, rest @ ..] if command == "verify" => super::verification::run(rest)?,
        [command] if command == "--help" || command == "help" => println!("{USAGE}"),
        [command, destination, captures, operator, keys @ ..]
            if command == "configure" && !keys.is_empty() =>
        {
            let operator = PublicKey::from_bytes(hex(operator)?);
            let seed_keys = keys
                .iter()
                .map(|value| Ok(PublicKey::from_bytes(hex(value)?)))
                .collect::<CommandResult<Vec<_>>>()?;
            let captures: Vec<BootstrapCapture> = Registry::read_input(Path::new(captures))?;
            check_bootstrap(&captures, seed_keys.len())?;
            let config = network::configure(operator, &seed_keys)?;
            private_files::create(Path::new(destination), &config.encode())?;
            println!("config={}", config.context());
        }
        [command, config_file, pin, index, wallet] if command == "approve-seed" => {
            let config = selected_config(config_file, pin)?;
            let index = index.parse()?;
            let key = open_wallet(Path::new(wallet), &private_files::password()?)?;
            println!("{}", config.sign_seed(index, &key)?);
        }
        [command, directory, config_file, pin, proof_strings @ ..]
            if command == "genesis" && !proof_strings.is_empty() =>
        {
            let config = selected_config(config_file, pin)?;
            let proofs = proof_strings
                .iter()
                .map(|value| Ok(SignatureBytes::from_bytes(hex(value)?)))
                .collect::<CommandResult<Vec<_>>>()?;
            let chain = network::genesis(&config, &proofs)?;
            let directory = Path::new(directory);
            new_directory(directory)?;
            private_files::create(
                &directory.join("manifest.mnm2"),
                &chain.manifest().encode()?,
            )?;
            private_files::create(
                &directory.join("genesis.mrb2"),
                &chain.genesis().encode(chain.config())?,
            )?;
            for index in 0..config.bootstrap().len() {
                println!("seed_index={index} human={}", config.seed_id(index as u32)?);
            }
            show(&chain, None)?;
        }
        [command, data, directory, config, genesis] if command == "init" => {
            let data = Path::new(data);
            let pin = identity(config, genesis)?;
            let chain = network::load_genesis(Path::new(directory), pin)?;
            new_directory(data)?;
            new_directory(&data.join("rejected"))?;
            let store = ReplacementStoreV2::initialize(data.join("store"), &chain)?;
            let checkpoint = store.checkpoint()?;
            drop(store);
            NodeControlV2::initialize(data.join("control"), data.join("store"), pin, checkpoint)?;
            show(&chain, None)?;
        }
        [command, data, config, genesis, listen, peers @ ..] if command == "run" => {
            let listen: SocketAddr = listen.parse()?;
            let peers = peers
                .iter()
                .map(|peer| peer.parse())
                .collect::<Result<BTreeSet<SocketAddr>, _>>()?;
            if peers.len() > 4 || peers.contains(&listen) {
                return Err("configure up to four distinct other peers".into());
            }
            daemon(Path::new(data), identity(config, genesis)?, listen, peers)?;
        }
        [command, peer, config, genesis, address @ ..]
            if command == "query" && address.len() <= 1 =>
        {
            let received = network::receive(peer.parse()?, identity(config, genesis)?)?;
            show(received.chain(), address.first().map(|text| text.as_str()))?;
        }
        [command, directory] if command == "bundle" => {
            super::observation::bundle(Path::new(directory))?;
        }
        [command, peer, config, genesis, address, hashes @ ..] if command == "observe" => {
            super::observation::peer(peer, config, genesis, address, hashes)?;
        }
        [command, data, config, genesis, address, hashes @ ..] if command == "observe-stopped" => {
            inspect(Path::new(data), identity(config, genesis)?, |chain| {
                super::observation::show(chain, address, hashes)
            })?;
        }
        [command, data, config, genesis, address @ ..]
            if command == "inspect" && address.len() <= 1 =>
        {
            inspect(Path::new(data), identity(config, genesis)?, |chain| {
                show(chain, address.first().map(|text| text.as_str()))
            })?;
        }
        [command, data, source] if command == "submit" => {
            let data = Path::new(data);
            if !data.join("control").is_dir() {
                return Err("node data is not initialized".into());
            }
            let bytes = batch::read_batch(Path::new(source))?;
            batch::records(&bytes)?;
            private_files::create(&data.join(PENDING), &bytes)?;
            println!("pending={}", sha256d(&bytes));
        }
        [command, data, config, genesis, action] if command == "recover" => {
            let action = match action.as_str() {
                "complete" => ReplacementRecoveryActionV2::Complete,
                "retain-old" => ReplacementRecoveryActionV2::RetainOld,
                _ => return Err(USAGE.into()),
            };
            let data = Path::new(data);
            let control = NodeControlV2::recover(
                data.join("control"),
                data.join("store"),
                identity(config, genesis)?,
                action,
            )?;
            show(control.chain(), None)?;
        }
        [command, peer, config, genesis, wallet, seed, input @ ..]
            if command == "authorize-bootstrap" && input.len() <= 1 =>
        {
            let received = network::receive(peer.parse()?, identity(config, genesis)?)?;
            let chain = received.chain();
            let state = chain
                .ledger()
                .experimental()
                .ok_or("experimental profile required")?;
            if state.checkpoint() != Hash256::default() {
                return Err("bootstrap permits stop once private verification is active".into());
            }
            let payout = state
                .payout(chain.config().seed_id(seed.parse()?)?)
                .ok_or("unknown or inactive bootstrap human")?;
            let operations = if let Some(input) = input.first() {
                let operations = batch::evaluate(chain, &batch::read_batch(Path::new(input))?)?;
                if operations
                    .iter()
                    .any(|operation| !matches!(operation, SignedOperationV2::Transfer(_)))
                {
                    return Err("bootstrap permits accept only transfers".into());
                }
                operations
            } else {
                Vec::new()
            };
            let key = open_wallet(Path::new(wallet), &private_files::password()?)?;
            let authorized = batch::authorize(chain, operations, payout, 10_000, &key)?;
            print!("{}", batch::encode(&authorized));
        }
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

fn inspect(
    data: &Path,
    pin: ManifestIdentityV2,
    show: impl FnOnce(&ChainV2) -> CommandResult<()>,
) -> CommandResult<()> {
    let (control, store) = (data.join("control"), data.join("store"));
    match NodeControlV2::status(control, &store, pin)? {
        NodeStatusV2::Missing => Err("node has no initialized control".into()),
        NodeStatusV2::RecoveryRequired { .. } => Err("node requires explicit recover".into()),
        NodeStatusV2::Clean { checkpoint } => {
            show(ReplacementStoreV2::inspect(store, pin, checkpoint)?.chain()?)
        }
    }
}

fn selected_config(source: &str, expected: &str) -> CommandResult<ConfigV2> {
    let expected = Hash256::from_bytes(hex(expected)?);
    let config = ConfigV2::decode(&read_public(Path::new(source), MAX_CONFIG_BYTES)?)?;
    if config.context() != expected || config.experimental_operator().is_none() {
        return Err("configuration does not match the pinned experimental network".into());
    }
    Ok(config)
}

pub fn identity(config: &str, genesis: &str) -> CommandResult<ManifestIdentityV2> {
    Ok(ManifestIdentityV2 {
        config_hash: Hash256::from_bytes(hex(config)?),
        genesis_hash: Hash256::from_bytes(hex(genesis)?),
    })
}

fn new_directory(path: &Path) -> io::Result<()> {
    DirBuilder::new().mode(0o700).create(path)?;
    let parent = path
        .parent()
        .filter(|value| !value.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    File::open(parent)?.sync_all()
}

fn show(chain: &ChainV2, address: Option<&str>) -> CommandResult<()> {
    let state = chain
        .ledger()
        .experimental()
        .ok_or("experimental profile required")?;
    let supply = state.supply();
    println!(
        "profile=experimental-additive-v1 config={} genesis={} height={} tip={} unique_humans={} grant_slots={} grants_nusa={} ordinary_nusa={} ordinary_allowance_nusa={} total_issued_nusa={} allowance_nusa={}",
        chain.config().context(),
        chain.manifest().genesis_hash(),
        chain.height(),
        chain.tip_hash(),
        supply.unique_humans,
        supply.grant_slots,
        supply.grants_nusa,
        supply.ordinary_nusa,
        supply
            .ordinary_allowance()
            .ok_or("ordinary allowance overflow")?,
        supply.total_issued().ok_or("issued supply overflow")?,
        supply.allowance().ok_or("combined allowance overflow")?,
    );
    if let Some(address) = address {
        let address = Address::from_bytes(hex(address)?);
        let account = chain.ledger().account(address);
        println!(
            "address={address} balance_nusa={} next_sequence={}",
            account.balance(),
            account.next_sequence()
        );
    }
    Ok(())
}

fn daemon(
    data: &Path,
    pin: ManifestIdentityV2,
    listen: SocketAddr,
    peers: BTreeSet<SocketAddr>,
) -> CommandResult<()> {
    let signals = Signals::install()?;
    let control = NodeControlV2::open_writer(data.join("control"), data.join("store"), pin)?;
    if control.chain().config().experimental_operator().is_none() {
        return Err("experimental profile required".into());
    }
    let listener = TcpListener::bind(listen)?;
    listener.set_nonblocking(true)?;
    let shared = Mutex::new(Arc::new(control.chain().clone()));
    let stopped = AtomicBool::new(false);
    println!(
        "ready listen={} peers={} height={}",
        listener.local_addr()?,
        peers.len(),
        control.chain().height()
    );
    thread::scope(|scope| {
        let server = scope.spawn(|| {
            while !stopped.load(Ordering::Relaxed) && !signals.requested() {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let chain = Arc::clone(&shared.lock().expect("history mutex"));
                        if let Err(error) =
                            network::sessions().serve_connection(stream, pin, &chain)
                        {
                            eprintln!("history provider refused session: {error}");
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(25))
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => return Err(error),
                }
            }
            Ok(())
        });
        let result = node_loop(data, &peers, &signals, &shared, control, || {
            server.is_finished()
        });
        stopped.store(true, Ordering::Relaxed);
        let server_result = server
            .join()
            .map_err(|_| "history provider stopped unexpectedly")?;
        server_result?;
        result
    })?;
    println!("stopped");
    Ok(())
}

fn node_loop(
    data: &Path,
    peers: &BTreeSet<SocketAddr>,
    signals: &Signals,
    shared: &Mutex<Arc<ChainV2>>,
    mut control: NodeControlV2,
    server_stopped: impl Fn() -> bool,
) -> CommandResult<()> {
    let mut next_poll = Instant::now();
    while !signals.requested() && !server_stopped() {
        if Instant::now() >= next_poll {
            for &peer in peers {
                if signals.requested() {
                    return Ok(());
                }
                match network::receive(peer, control.identity()) {
                    Ok(received) if received.chain().height() > control.chain().height() => {
                        if signals.requested() {
                            return Ok(());
                        }
                        let outcome = control.adopt(received)?;
                        control = outcome.into_control();
                        *shared.lock().expect("history mutex") = Arc::new(control.chain().clone());
                        println!(
                            "synced peer={peer} height={} tip={}",
                            control.chain().height(),
                            control.chain().tip_hash()
                        );
                    }
                    Ok(_) => {}
                    Err(error) => eprintln!("peer={peer} sync failed: {error}"),
                }
            }
            next_poll = Instant::now() + POLL_INTERVAL;
        }
        if signals.requested() {
            break;
        }
        let pending = data.join(PENDING);
        match private_files::read(&pending, batch::MAX_BATCH_BYTES) {
            Ok(bytes) => {
                let chain = control.chain();
                let prepared = batch::evaluate(chain, &bytes).and_then(|operations| {
                    let tip_time = chain
                        .blocks()
                        .last()
                        .expect("validated genesis")
                        .header()
                        .timestamp();
                    let timestamp =
                        unix_time()?.max(tip_time.checked_add(1).ok_or("block clock exhausted")?);
                    Ok(chain.prepare_candidate(timestamp, &operations)?)
                });
                match prepared {
                    Ok(proposed) => {
                        let started = Instant::now();
                        let result = batch::work(chain, &proposed, || signals.requested());
                        let elapsed = started.elapsed();
                        if signals.requested() {
                            break;
                        }
                        let (block, attempts) = result?;
                        control = control.publish_local(block)?.into_control();
                        *shared.lock().expect("history mutex") = Arc::new(control.chain().clone());
                        println!(
                            "mined height={} tip={} attempts={attempts} work_us={}",
                            control.chain().height(),
                            control.chain().tip_hash(),
                            elapsed.as_micros()
                        );
                    }
                    Err(error) => {
                        let rejected = data
                            .join("rejected")
                            .join(format!("{}.batch", sha256d(&bytes)));
                        match private_files::create(&rejected, &bytes) {
                            Ok(()) => {}
                            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                            Err(error) => return Err(error.into()),
                        }
                        eprintln!("pending batch declined: {error}");
                    }
                }
                fs::remove_file(&pending)?;
                File::open(data)?.sync_all()?;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}
