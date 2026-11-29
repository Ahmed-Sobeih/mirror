#!/usr/bin/env python3
"""Independent stdlib checks of profile 2 genesis roots and permit body bindings."""

import argparse
import sys
from pathlib import Path

sys.dont_write_bytecode = True

from reference_ledger_v2 import Record, h, snapshot, u16, u32, u64


def check_genesis(config_path, network_dir):
    config = config_path.read_bytes()
    assert config[:8] == b"MCF2" + u16(2) + u16(2)
    n = int.from_bytes(config[142:146], "little")
    assert n > 0 and len(config) == 182 + 96 * n
    descriptors = [config[i:i + 96] for i in range(146, 146 + 96 * n, 96)]
    operator = config[-32:]
    assert config[-36:-32] == u32(0) and all(entry[:32] != operator for entry in descriptors)
    context = h(b"MIRROR_CONFIG_V2" + config)
    identifiers = [h(b"MIRROR_SEED_ID_V2" + context + u32(i) + entry)
                   for i, entry in enumerate(descriptors)]
    addresses = [h(b"MIRROR_ADDRESS_V1" + entry[:32]) for entry in descriptors]

    # Seed grants, membership and economics are constructed independently from
    # the network input; no expected root is taken from the Rust ledger.
    grant = 100_000_000
    accounts = u32(n) + b"".join(addr + u64(grant) + u64(0) for addr in sorted(addresses))
    member_records = [
        Record(member, 0, u32(i) + descriptors[i], 1, 0, i, 0, (0, i + 1))
        for i, member in enumerate(identifiers)
    ]
    memberships = snapshot(context, (0, n, 0, n, n, 0), member_records)
    economics = u64(0) + bytes(32) + u64(n) + u64(n) + u64(grant * n) + u64(0) + u64(n)
    economics += b"".join(member + address + bytes(32) for member, address in sorted(zip(identifiers, addresses)))
    economics += u64(n) + b"".join(address + member for address, member in sorted(zip(addresses, identifiers)))
    expected = h(b"MIRROR_LEDGER_STATE_V2" + context + u64(0)
                 + h(b"MIRROR_ACCOUNTS_V2" + accounts)
                 + h(b"MIRROR_MEMBERSHIP_STATE_V2" + memberships)
                 + h(b"MIRROR_EXPERIMENTAL_ADDITIVE_STATE_1" + economics))

    block = (network_dir / "genesis.mrb2").read_bytes()
    assert len(block) == 168 and block[:4] == b"MRB2"
    header = block[4:164]
    assert header[4:36] == context and header[108:140] == expected
    assert header[76:108] == operation_root([])
    genesis = h(b"MIRROR_BLOCK_V2" + header)
    bits = int.from_bytes(header[148:152], "little")
    target = (bits & 0x7fffff) << (8 * ((bits >> 24) - 3))
    assert int.from_bytes(genesis, "big") <= target
    manifest = (network_dir / "manifest.mnm2").read_bytes()
    assert manifest[:10] == b"MNM2" + u16(2) + u32(len(config))
    assert manifest[10:10 + len(config)] == config and manifest[-32:] == genesis
    return context, genesis


def operation_root(operations):
    leaves = [h(b"MIRROR_OP_LEAF_V2" + u32(len(operation)) + operation) for operation in operations]
    while len(leaves) > 1:
        if len(leaves) % 2:
            leaves.append(leaves[-1])
        leaves = [h(leaves[i] + leaves[i + 1]) for i in range(0, len(leaves), 2)]
    inner = leaves[0] if leaves else h(b"")
    return h(b"MIRROR_OP_ROOT_V2" + u32(len(operations)) + inner)


def check_permit(authorized, context, parent, height):
    operations = [bytes.fromhex(line) for line in authorized.splitlines()]
    permit = operations[-1]
    assert len(permit) == 291 and permit[:3] == u16(2) + b"\x07"
    assert permit[3:35] == context and permit[35:43] == u64(height)
    assert permit[43:75] == parent and permit[75:91] == u64(height + 1) * 2
    assert permit[163:195] == operation_root(operations[:-1]) and permit[203:227] == bytes(24)
    assert int.from_bytes(permit[195:203], "little") <= 110_000


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", required=True, type=Path, metavar="DEMO_DIR")
    directory = parser.parse_args().check
    context, genesis = check_genesis(directory / "profile.cfg", directory / "network")
    check_permit((directory / "authorized.ops").read_text(), context, genesis, 0)
    print("Experimental profile 2 genesis and block permit reference checks passed.")
