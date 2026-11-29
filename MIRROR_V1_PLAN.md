# Mirror experimental V1 plan

The [project vision](MIRROR_VISION.md) and [current decisions](docs/DECISIONS.md)
govern this build. The [master plan](MASTER_PLAN.md) retains the engineering
history. Development starts from PR #1 at
`6d6fd0b0f37996f51450e365c2b53d57b912d19a`. Follow newer live work if present.

## 1. Wallet to three-node chain

Use the existing Rust 1.98.0 workspace, Ed25519 transfers, accepted-chain
validation, PoW, storage, peer receiver, and fork choice. Add protected wallet
creation, backup, restore, and exact-intent signing. Then wire explicit network
initialization, pending intake, validated block production, peer synchronization,
graceful shutdown, and recovery into an operator workflow. Use fresh experimental
network pins and fresh keys. Retain the historical profiles and their fixtures.

Acceptance requires three independent processes and directories, confirmed
transfers and equal state after synchronization and restart, and rejection of
bad signatures, replay, overspending, unauthorized minting, and malformed or
invalid blocks. Record cancellable PoW timings and resource use on the available
hardware. Separate-machine instructions, wallet recovery, and chain recovery must
be reproducible.

## 2. Protected enrollment and verifier operations

Add a versioned file-import format and tolerant fingerprint/ECG matching across
one private registry. Bind authorized public outcomes to the selected network,
canonical predecessor, and identity continuity. Add private current city,
random directional local assignments, signed claims for a specific observation,
periodic and triggered re-verification, and pending handling for insufficient
reviewers or ambiguous evidence. Preserve an accessibility review route with
minimal private data and a three-person proposal.

Acceptance uses approximately ten controlled identities and changed repeat
captures under new keys. Exercise distinct, conflicting, and missing evidence,
private city updates, signed outcomes, privacy of public records and logs, and
both resolved and unresolved disputes. Follow-up reviewers D, E, and F must be
distinct from each other, the subject, and the earlier verifiers. Scores change
once after independent support. Exercise progressive suspensions and recovery
with controlled time. Measure actual matching performance separately in a
future authorized device trial.

## 3. Canonical monetary and standing accounting

For the provisional additive profile, let `P` be the current confirmed unique
human count, `S` the cumulative consumed grant slots on the selected chain, `G`
the cumulative grant Nusa issued, and `O` the cumulative ordinary Nusa issued.
The ordinary ceiling is `2_000_000 × P`. Authorized grant capacity is
`100_000_000 × S`, with `S ≤ 1_000`. Applicable total allowance is the sum of
these two ceilings. Actual issue is `G + O`. A grant is consumed and credited
atomically at confirmation in canonical block and operation order, so ordinarily
`G = 100_000_000 × S`. Any future deferred issue can only credit its original
entitlement, and cannot increase ordinary headroom. Capacity for people who
have yet to qualify is excluded from both budgets.

Duplicate correction decreases `P`. It preserves balances, `G`, `O`, consumed
slots and claim history; a returning or corrected identity must retain its
claim continuity. At or above the ordinary ceiling, ordinary minting stops.
A lower `P` cannot prevent transfers or invalidate past issuance. Suspension of
a confirmed unique person leaves `P` unchanged. Apply standing adjustments
to the ordinary base mining reward with checked integer arithmetic and floor
rounding. Limit the payout to remaining ordinary headroom. No fee is required
for this first profile. Canonical reorganization restores balances, both
issuance counters, identity, verification outcomes and grant history together.

Acceptance covers the 1,000th and 1,001st confirmations, grant continuity and
replay, duplicate correction, suspended population, current allowance pause and
resume, private standing rewards, and supported canonical reorganization. The
first ten eligible grants total 100 MRY.

## 4. Acceptance and handoff

Run the repository's locked and release regression gates, independent reference
vectors, and synthetic examples. Tie evidence to the exact tested source,
include the three-process demonstration and publish a resumable handoff with the
remaining checks. Track synthetic software acceptance separately from hardware,
biometric reliability, external audit, and rollout readiness. The next version
should prioritize device trial design, operator trust reduction, and privacy
against payout and network metadata.
