# Mirror experimental V1 operator guide

This profile uses fresh network pins and disposable keys for controlled
experiments. The original node and V2 synthetic profile retain their historical
rules. The founder's current requirements and permanent design questions are
recorded in the [decisions](DECISIONS.md) and [vision](../MIRROR_VISION.md).

## Install and run the demonstration

On Linux, install Rust 1.98.0 with Cargo. The wallet requires a Linux filesystem
supporting atomic no-replace rename, and the node uses the existing Linux
locking and durable storage profile. Python 3 runs the reproducible demonstration.

```sh
rustup toolchain install 1.98.0 --profile minimal
cargo +1.98.0 build -p mirror-node --release --locked --bins
python3 tools/demo_experimental_v1.py --bin-dir target/release
```

Copy `target/release/mirror-v1` and `target/release/mirror-wallet` to the
appropriate machine's executable directory, or install them with Cargo.

```sh
cargo +1.98.0 install --path crates/mirror-node --locked --bin mirror-v1 --bin mirror-wallet
```

The demo creates independent directories, starts three real processes, makes
fresh test credentials, and deliberately reuses the same random test password
across those disposable credentials. It prints process verification and PoW
measurements. Add `--work-dir NEW_DIRECTORY` to retain controlled test files.
That directory includes private synthetic inputs and disposable encrypted wallet
files. The default run uses temporary storage.

## Initialize a small network

1. Generate an operator wallet and one wallet for each trusted bootstrap participant.
   Each holder generates their own password and runs `mirror-wallet create WALLET`
   with input from their password manager. Record the displayed public key and
   address. Back up the encrypted wallet with `mirror-wallet backup WALLET BACKUP`
   and test recovery into a fresh path with `mirror-wallet restore BACKUP NEW_WALLET`.
   See the [wallet design](WALLET_V1.md).
2. Physically supervise the bootstrap captures and prepare the protected seed
   JSON described below. Run `mirror-v1 configure profile.cfg SEEDS_JSON
   OPERATOR_PUBLIC_KEY SEED_KEY SEED_KEY`. The CLI checks the seed captures
   for ambiguity and duplicate matches before publishing the configuration.
   Choose at least two independently supervised seed humans in the first city
   to permit ordinary enrollment. The ordered seed list is public. Distribute
   the resulting configuration hash through a trusted channel.
3. Each bootstrap participant independently checks that configuration and runs
   `mirror-v1 approve-seed profile.cfg CONFIG_PIN ZERO_BASED_INDEX WALLET`
   with their password on redirected stdin. Collect the public proof output
   in seed order. Seed possession proofs bind the full profile and seed order.
4. Run `mirror-v1 genesis network profile.cfg CONFIG_PIN SEED_PROOF SEED_PROOF`.
   Each verified bootstrap seed gets the same 10 MRY grant at genesis. The
   operator key has a distinct role and receives no funds for that role.
   Distribute `network/manifest.mnm2`, `network/genesis.mrb2`, and both public
   network pins. Send the pins independently of files and TCP peers.
5. Initialize each node with `mirror-v1 init DATA network CONFIG_PIN GENESIS_PIN`.
   Choose a fresh data directory per node. Deploy only public network files to
   follower machines. Keep operator, participant and private registry data on
   their respective authorized hosts.

On the producer host, run:

```sh
mirror-v1 run DATA CONFIG_PIN GENESIS_PIN 192.0.2.10:7441
```

On each follower, use its own local address and configure the producer address:

```sh
mirror-v1 run DATA CONFIG_PIN GENESIS_PIN 192.0.2.20:7441 192.0.2.10:7441
```

The example addresses are documentation addresses. Use addresses reachable on
your controlled LAN or private network. Allow the configured TCP port between
the authorized hosts. Transport serves public chain data over plaintext TCP and
uses independent pins and complete validation to accept results. Peer addresses
are explicit and there is no peer discovery. Up to four peers may be configured.

`mirror-v1 query PEER CONFIG_PIN GENESIS_PIN [ADDRESS]` verifies the served
history and reports height, tip, aggregate population and monetary totals. Pass
an address for balance and next account sequence. `mirror-v1 inspect DATA
CONFIG_PIN GENESIS_PIN [ADDRESS]` checks stopped-node data directly. The run
log reports peer errors, accepted history, and proof time/attempts. SIGINT and
SIGTERM stop new rounds, cancel work, and allow bounded in-flight sessions
and publication to finish. A higher validated branch replaces the selected
chain. Tied branches retain the local selection until one extends.

## Sign and submit a transfer

1. Query a trusted node for the current accepted tip and the sender's next
   sequence. Choose the amount in Nusa and obtain the recipient's address
   from the recipient. One MRY is 10,000,000 Nusa.
2. Run `mirror-wallet sign-transfer WALLET CONFIG_PIN ANCHOR_HEIGHT ANCHOR_HASH
   VALID_FROM VALID_UNTIL NEXT_SEQUENCE RECIPIENT NUSA` with the wallet
   password on redirected stdin. Save stdout as a transfer record. For a recent
   tip use its height and hash, and set `VALID_FROM` to the following height.
   The validity interval is in block heights. The default maximum anchor age is
   32 and the validity span is capped at 256 blocks.
3. Give the signed record to the operator. An online eligible miner prepares
   and signs a private `mine` request as described below. The operator runs
   `mirror-v1 verify authorize ... TRANSFER_BATCH`, in the chosen order, to
   create a public batch with the mining permit. Before registry activation,
   `authorize-bootstrap` has a limited bootstrap-seed path for transfers.
4. On the producer run `mirror-v1 submit DATA BATCH`. The batch is durably
   published to the local pending slot. The run loop admits it to the validated
   pending pool, evaluates the exact order, mines one proof, and durably
   publishes the validated child. The producer and followers report confirmation
   by height and tip. A declined batch is retained in `DATA/rejected/`.
   Keep a copy of inputs for expiration or reorganization. Each submitted
   pending batch includes an exact-parent permit and may require new
   authorization after a concurrent block. The operator can accept at most 63
   transfer records per block with a permit.

No work runs without an explicit authorized batch. The software uses one
CPU thread for nonce search at fixed compact target `0x2000ffff`. Faster devices
may produce the authorized proof faster. A permit binds the payee and order,
and additional devices or keys confer no new human entitlement.

## Operate the private workflow

Run `mirror-v1 verify --help` for exact CLI operands. Private inputs, signed
requests, snapshots and inbox outputs are local files. Keep them mode 0600
under owner-only directories. Use a private authenticated exchange to give
each signed request to the operator and return the corresponding response.
The operator confirms who receives each inbox result. The signature authorizes
the request and its private checkpoint. The response file requires a trusted
private delivery channel.

1. Reuse the protected JSON array of supervised seed captures from network
   configuration. It has one object per seed with `seed_index`, `city`, and
   `capture`. Run `verify init PEER CONFIG_PIN GENESIS_PIN REGISTRY
   OPERATOR_WALLET realtime now SEEDS_JSON BATCH [PERIODIC_DAYS]` and submit the authorized
   batch. Use `controlled SECONDS` on a disposable test network to advance time
   without waiting months. The selected private registry cannot accept numeric
   time in realtime mode.
2. An applicant signs a JSON request with `verify sign PEER CONFIG_PIN
   GENESIS_PIN WALLET REQUEST_JSON SIGNED_REQUEST`. A request such as
   `{"action":"apply","city":"city-code"}` starts a case. City codes use
   lowercase ASCII letters, digits and hyphens. A `move_city` request uses
   the same city field. A pending assignment involving a person who moves
   is cancelled and reconsidered.
3. The eligible miner also signs `{"action":"mine"}` for the accepted parent.
   The operator uses `verify apply ... now SIGNED_MINE BATCH SIGNED_REQUEST ...`
   to authorize a checkpoint update. Submit the resulting batch to the
   producer. A single update can contain multiple private requests and at most
   one public enrollment, duplicate correction, or key rotation. Await chain
   acceptance before signing another dependent set of requests.
4. Participants sign `{"action":"inbox"}`. The operator runs `verify inbox`
   to produce the requesting participant's protected instructions, own history,
   own eligible assignments, and own state. The participant receives no other
   reviewer's answer before submitting their own. The operator privately arranges
   the meeting. Each reviewer signs `{"action":"review","assignment":[...],
   "answer":"supports","capture":{...}}` for their assignment. The assignment
   array is copied from the private inbox. The supervised primary reviewer
   attaches a capture. Later reviewers submit `capture:null` and adjudicate the
   same observation. The answer can be `supports`, `contradicts`, or
   `inconclusive`. Different measurement data and changed circumstances belong
   in a new `recheck` or an inconclusive result for the older claim.
5. The operator runs `verify apply` with no participant mutations to schedule
   due reviews. An applicant without eligible independent people in their city
   stays pending. The operator can schedule this command on a cadence suitable
   for the controlled network. The initial private checkpoint binds a
   configurable re-verification interval of 1–3,650 days. The default is 180
   days and an unanswered assignment expires after 30 days.
6. A confirmed participant can rotate to a new key with `rotate_key` and the
   new key's signed `accept_key`, both at the same private checkpoint. Use
   `new_key` as the new 32-byte public key array and `human` as the old
   participant's inbox identity array. The registry retains the old identity
   and reserves the previous key. Existing balances belong to their original
   wallet address. Transfer funds deliberately while that key is available.
   A lost signing key requires the encrypted wallet backup and its password.
   A permanent human key-recovery procedure without the previous key is open.

### Capture profile and matching

Import version 1 JSON using UTF-8 and the field names shown in the demonstration.
`source` is a device/adapter and export-version identifier of up to 64 bytes.
A supervisor binds the capture to the latest signed assignment so the operator
can associate it with the applicant and episode. The source identifier and
the private case time are workflow metadata. Sensor authenticity remains a
human and adapter responsibility.

The fingerprint import is the left little finger. The normalized
`features` are 16 ridge-coverage values in row-major order on a 4 × 4 grid
of the aligned 64 × 64 usable crop, scaled to integer per mille. A compatible
adapter centers the crop on the central ridge region, aligns its vertical axis
to the longitudinal finger axis, rescales to the agreed grid, and supplies the
ratio of ridge pixels per cell after segmentation. The adapter records its
approach in its versioned provenance. Segmentation, alignment and inter-device
equivalence require validation. The matcher compares the normalized values
directly. Imported quality is an integer 60–100, and a constant grid is rejected.

Use resting single-lead ECG debiased and normalized by a compatible adapter,
with 8–512 accepted beats and imported quality 60–100. Supply median RR, PR,
QRS, and QTc in milliseconds, and median P and R amplitudes in microvolts.
The supported parsing ranges are recorded in `capture.rs`. They are
software input bounds and have no clinical meaning. Prefer a consistent lead
and posture across captures. A documented file-import path is implemented.
Vendor-specific acquisition and conversion remain future work.

The baseline matches over the entire protected registry. The fingerprint mean
absolute cell difference is close at or below 12 and far at or above 70.
ECG uses mean absolute normalized distance with tolerances 60, 15, 10, 25,
30 and 100 in the stated field units. It is close at or below one tolerance
unit and far at or above 2.5. Both close flag a match candidate. Both far
support a distinct comparison. In-between and conflicting results require
review. Multiple close candidates remain unresolved. Missing evidence cannot
establish distinctness. Approved standard enrollment requires a clear search
and independent human support. These provisional thresholds establish software
behavior with controlled inputs. Device interoperability, sensitivity,
specificity, cross-session performance and mitigation of manipulated samples
require a separate authorized field evaluation.

An accommodation request uses `accommodation` with
`designated_finger_unavailable`, `standard_ecg_unavailable` or
`other_capture_limitation`. The three-reviewer route keeps the applicant
pending. The designated reviewer can submit partial input. Available evidence
is compared across the same registry for possible matches. A panel may record
support, but the experiment does not grant an identity on incomplete evidence.
A qualification standard and a validated alternative procedure remain open.

### Review, reputation and suspension

The first result covers physical presence and whether the subject represents
a distinct human at the recorded observation. An independent second reviewer
addresses that same claim. For a disagreement or suspected duplicate, the
operator obtains three distinct further reviewers. They exclude the subject and
the earlier verifiers. Assignments use OS randomness among eligible people in
the same city, exclude concurrent reciprocal assignments, and prefer new
pairings when independent reviewers are available.
Follow-ups see the relevant observations under operator supervision and do not
see prior answers. A split or inconclusive panel leaves the case unresolved and
schedules an additional independent group when available.

Only supported and adjudicated results receive a score. The first two
reviewers gain one point for an independently supported correct result and
lose one for an established incorrect result. A submitted vote or unresolved
disagreement changes no score. The bands are Excellent at +2 or higher,
Strong at +1, Standard at 0, Reduced at −1, and Low at −2 or lower. Respectively
their reward multipliers are 110%, 105%, 100%, 95%, and 90%.

A settled error at −3 or below triggers the first suspension. An established
error after return triggers the next interval. Each interval is three times the
suspension count in 30-day months. The selected private clock handles expiry
and return. During suspension, verification and new mining authorization stop.
Balances and monetary population remain available. A separate uniqueness case
opens for every suspension. The case may remain pending at the end of the
interval when independent evidence is unavailable. A confirmed duplicate
correction requires a matching candidate and independent adjudication. Public
balances and consumed grant slots survive the correction.

## Backup, recovery and boundaries

Stop the node cleanly before copying its entire data directory to a protected
backup destination. Keep the public pins and network bundle. Preserve the
contracted `control` and `store` structures together. If startup reports a
pending intent, preserve both dirs and inspect the previous and candidate tips
using the [V2 recovery contract](NODE_CONTROL_V2.md). Run `mirror-v1 recover
DATA CONFIG_PIN GENESIS_PIN complete` to finish the authorized publication,
or `retain-old` only when the recovery contract permits that action. Restart
and verify the reported height and tip against another pinned peer. For clean
corrupt or missing local files, retain the affected directory for diagnosis
and initialize a separate clean directory from the exact network bundle and
synchronize from a known peer. Never attach an older historical database.

Back up the operator's private registry separately using an encrypted disk or
backup service under the operator's control. Copy the whole snapshot directory
with its ownership and protection. Preserve earlier snapshots, including
competing branches. The accepted chain selects an opaque snapshot commitment.
A branch replacement changes which snapshot serves the private workflow.
Missing or altered selected snapshots fail closed. Restore a private registry
snapshot and wallet backups into protected locations and test an authorized
inbox request after restart. The blockchain contains no recovery copy of
private records. Public node recovery and private registry backup are both needed.

Individual city, templates, private votes, score and suspension parameters live
under the registry operator's OS account. Private files are plaintext under
owner-only permissions. Use a dedicated account and encrypted storage and
backup to protect the operator host. Whoever controls that OS account can read
and alter files or authorize false attestations using the operator key. Ordinary
validators verify signatures, exact parent/sequence, canonical state, rule
bounds, and economic outcomes. They cannot independently verify physical
observations, matching, private standing, or impartial assignment. Public
addresses, enrollment, merge and rotation events, timing, payee and reward
amounts are linkable. Reward amounts can reveal a standing band when uncapped.

The bounded chain stores complete histories and synchronizes whole histories.
The V2 resource ceilings, whole-history publication cost, single private
operator, and process tested here suit a small experimental network. Plan
versioned capacity and trust changes before growing beyond that envelope.
