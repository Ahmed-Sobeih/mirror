use std::path::Path;

use mirror_core::v2::SignedOperationV2;
use mirror_node::{
    experimental::{
        CommandResult, batch, network, open_wallet,
        registry::{
            BootstrapCapture, ClockMode, DEFAULT_PERIOD_DAYS, Registry, Request, SignedRequest,
        },
    },
    private_files,
};

use super::operator::identity;

const USAGE: &str = "\
mirror-v1 verify sign PEER CONFIG_PIN GENESIS_PIN WALLET REQUEST_JSON OUT < password
mirror-v1 verify init PEER CONFIG_PIN GENESIS_PIN REGISTRY OPERATOR_WALLET realtime|controlled TIME SEEDS_JSON OUT [PERIODIC_DAYS] < password
mirror-v1 verify apply PEER CONFIG_PIN GENESIS_PIN REGISTRY OPERATOR_WALLET TIME SIGNED_MINE OUT [SIGNED_REQUEST...] < password
mirror-v1 verify overview PEER CONFIG_PIN GENESIS_PIN REGISTRY OPERATOR_WALLET OUT < password
mirror-v1 verify inbox PEER CONFIG_PIN GENESIS_PIN REGISTRY SIGNED_INBOX OUT
mirror-v1 verify authorize PEER CONFIG_PIN GENESIS_PIN REGISTRY OPERATOR_WALLET TIME SIGNED_MINE OUT [TRANSFERS] < password
Use 'now' for real time. Numeric seconds require a controlled registry.";

pub fn run(arguments: &[String]) -> CommandResult<()> {
    if arguments.len() == 1 && (arguments[0] == "--help" || arguments[0] == "help") {
        println!("{USAGE}");
        return Ok(());
    }
    let [command, peer, config, genesis, operands @ ..] = arguments else {
        return Err(USAGE.into());
    };
    let received = network::receive(peer.parse()?, identity(config, genesis)?)?;
    let chain = received.chain();
    match (command.as_str(), operands) {
        ("sign", [wallet, input, output]) => {
            let request: Request = Registry::read_input(Path::new(input))?;
            let signer = open_wallet(Path::new(wallet), &private_files::password()?)?;
            let signed = SignedRequest::sign(chain, request, &signer)?;
            private_files::create(Path::new(output), &serde_json::to_vec(&signed)?)?;
        }
        ("init", [directory, wallet, mode, time, input, output, period @ ..])
            if period.len() <= 1 =>
        {
            let clock = match mode.as_str() {
                "realtime" => ClockMode::Realtime,
                "controlled" => ClockMode::Controlled,
                _ => return Err(USAGE.into()),
            };
            let period = match period.first() {
                Some(days) => days.parse()?,
                None => DEFAULT_PERIOD_DAYS,
            };
            let captures: Vec<BootstrapCapture> = Registry::read_input(Path::new(input))?;
            let key = open_wallet(Path::new(wallet), &private_files::password()?)?;
            let directory = Path::new(directory);
            let registry = if directory.try_exists()? {
                Registry::open(directory)?
            } else {
                Registry::create(directory)?
            };
            write_batch(
                output,
                &registry.initialize(chain, &key, clock, time, captures, period)?,
            )?;
        }
        ("apply", [directory, wallet, time, mining_request, output, paths @ ..])
            if paths.len() <= 64 =>
        {
            let registry = Registry::open(Path::new(directory))?;
            let miner = Registry::read_input(Path::new(mining_request))?;
            let requests = paths
                .iter()
                .map(|value| Registry::read_input(Path::new(value)))
                .collect::<CommandResult<Vec<_>>>()?;
            let key = open_wallet(Path::new(wallet), &private_files::password()?)?;
            write_batch(
                output,
                &registry.apply(chain, &key, time, &requests, &miner)?,
            )?;
        }
        ("overview", [directory, wallet, output]) => {
            let registry = Registry::open(Path::new(directory))?;
            let key = open_wallet(Path::new(wallet), &private_files::password()?)?;
            let overview = registry.overview(chain, &key)?;
            private_files::create(Path::new(output), &serde_json::to_vec(&overview)?)?;
        }
        ("inbox", [directory, request, output]) => {
            let registry = Registry::open(Path::new(directory))?;
            let packet = registry.inbox(chain, &Registry::read_input(Path::new(request))?)?;
            private_files::create(Path::new(output), &serde_json::to_vec_pretty(&packet)?)?;
        }
        ("authorize", [directory, wallet, time, mining_request, output, input @ ..])
            if input.len() <= 1 =>
        {
            let registry = Registry::open(Path::new(directory))?;
            let miner = Registry::read_input(Path::new(mining_request))?;
            let operations = if let Some(input) = input.first() {
                let operations = batch::evaluate(chain, &batch::read_batch(Path::new(input))?)?;
                if operations
                    .iter()
                    .any(|operation| !matches!(operation, SignedOperationV2::Transfer(_)))
                {
                    return Err("authorize accepts only transfers".into());
                }
                operations
            } else {
                Vec::new()
            };
            let key = open_wallet(Path::new(wallet), &private_files::password()?)?;
            write_batch(
                output,
                &registry.authorize(chain, &key, time, &miner, operations)?,
            )?;
        }
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

fn write_batch(output: &str, operations: &[SignedOperationV2]) -> CommandResult<()> {
    private_files::create(Path::new(output), batch::encode(operations).as_bytes())?;
    Ok(())
}
