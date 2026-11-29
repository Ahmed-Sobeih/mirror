# Experimental V1 consensus profile

MCF2 profile version 2 adds the pinned 32-byte registry operator Ed25519 key
after the allocation count. The allocation count must be zero. Seed descriptors,
proofs and network pins use their existing encodings and domain hashes. Legacy
profile 1 uses its existing layout and rules. Each genesis seed has a verified
key proof and receives one grant during genesis state construction.

MRB2 blocks and kind 0 transfers retain their V2 format. The experimental
profile accepts kind 0 and kinds 4–8. The legacy membership kinds 1–3 cannot
change membership for this profile. Each experimental operation uses the
131-byte V2 prefix, three 32-byte fields, and a 64-byte signature. All integer
fields use little-endian encoding. Each operation signs the double SHA-256 of
`MIRROR_EXPERIMENTAL_OPERATION_1` followed by the bytes before the signature.
The operation ID hashes `MIRROR_EXPERIMENTAL_OPERATION_ID_1` and the full bytes.

| Kind | Transition | Field 1 | Field 2 | Field 3 |
|---|---|---|---|---|
| 4 | Confirm | Human ID | Payout address | Private checkpoint |
| 5 | Merge | Duplicate ID | Survivor ID | Private checkpoint |
| 6 | Checkpoint | Zero | Zero | Private checkpoint |
| 7 | Mine | Payout address | Root of preceding operations | Reward in first 8 bytes, remaining 24 zero |
| 8 | Rotate | Human ID | New payout address | Private checkpoint |

Experimental operations use the configured operator key and exact parent anchor.
Both authorization heights equal the next block height. The ledger consumes a
single strict operator sequence per operation. A non-genesis block requires
exactly one mining permit at the final position. It binds the count-bound
ordered V2 root of all earlier operations. The operator may authorize a payout
only to the active address of a confirmed human. The ledger accepts one of
the five fixed adjusted rewards clipped to ordinary issuance headroom. The
nominal base is 100,000 Nusa and fees are zero.

The experimental economics root is SHA256d of the following concatenation:

- ASCII `MIRROR_EXPERIMENTAL_ADDITIVE_STATE_1`
- Next operator sequence as u64 and current opaque private checkpoint as 32 bytes
- Current unique count, consumed grant slots, cumulative grant issue, cumulative
  ordinary issue and human record count, each as u64
- For each ascending human ID, 32-byte ID, 32-byte payout address, and 32-byte
  merge target or zero for an active identity
- Reserved payout address count as u64
- For each ascending reserved payout address, the address and associated 32-byte
  human ID

The existing ledger root uses this economics root alongside the account and
membership commitments with its unchanged outer format. The historical seed
membership state remains the context and ancestry carrier. During profile 2
validation, the experimental economics state is the canonical public identity
and issuance view. Earlier operations in a block may affect the reward cap of
its final permit. All full-history and local-candidate validation uses the same
atomic ledger executor, and the branch choice selects the resulting state together.

The [additive accounting formula](../MIRROR_V1_PLAN.md) uses current qualifying
population and irreversible consumed slots on the selected branch. The two issue
counters are cumulative. Reorganization rolls back all transitions outside the
selected branch. No balance write occurs if a block fails validation.

The operator's private snapshot checkpoint is SHA256d of
`MIRROR_PRIVATE_REGISTRY_SNAPSHOT_1` followed by the exact serialized private
snapshot. The snapshot includes a random 32-byte salt, network pins, previous
checkpoint, private state and the accepted signed request receipts. It is stored
before its public attestation is issued. Its private format is version 1. The
private record and salt are never supplied to public validators. The
[Python reference](../tools/reference_experimental_v1.py) independently derives
the profile's genesis roots and exact permit binding from disposable demo output.
