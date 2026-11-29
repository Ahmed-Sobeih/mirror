#!/usr/bin/env python3
"""Three-process controlled Mirror V1 chain exercise. All credentials are disposable."""

import argparse
import json
import statistics
import sys
from pathlib import Path
import secrets
import socket
import shutil
import subprocess
import tempfile
import time

sys.dont_write_bytecode = True

from reference_experimental_v1 import check_genesis, check_permit

def local_port():
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        return "127.0.0.1:" + str(listener.getsockname()[1])


def fields(line):
    return dict(field.split("=", 1) for field in line.split())


def run_demo(bin_dir, root):
    password = secrets.token_hex(32) + "\n"
    wallet = bin_dir / "mirror-wallet"
    node = bin_dir / "mirror-v1"

    def command(binary, *arguments, secret=None, check=True):
        return subprocess.run(
            [str(binary), *map(str, arguments)],
            cwd=root,
            input=secret,
            capture_output=True,
            text=True,
            timeout=60,
            check=check,
        )

    operator = fields(command(wallet, "create", "operator.wallet", secret=password).stdout)
    seed = fields(command(wallet, "create", "seed.wallet", secret=password).stdout)
    second_seed = fields(command(wallet, "create", "second-seed.wallet", secret=password).stdout)
    recipient = fields(command(wallet, "create", "recipient.wallet", secret=password).stdout)

    command(wallet, "backup", "seed.wallet", "seed.backup", secret=password)
    assert command(wallet, "restore", "seed.backup", "restored.wallet", secret=password).stdout == (
        command(wallet, "address", "seed.wallet", secret=password).stdout
    )

    seeds = root / "seeds.json"
    seeds.touch(mode=0o600, exist_ok=False)
    seeds.write_text(json.dumps([
        {"seed_index": index, "city": "controlled-city", "capture": capture(index)} for index in range(2)
    ]))
    config = fields(command(node, "configure", "profile.cfg", seeds, operator["public_key"], seed["public_key"], second_seed["public_key"]).stdout)["config"]
    approval = command(node, "approve-seed", "profile.cfg", config, 0, "seed.wallet", secret=password).stdout.strip()
    second_approval = command(node, "approve-seed", "profile.cfg", config, 1, "second-seed.wallet", secret=password).stdout.strip()
    genesis = fields(command(node, "genesis", "network", "profile.cfg", config, approval, second_approval).stdout.splitlines()[-1])["genesis"]
    pins = (config, genesis)
    assert check_genesis(root / "profile.cfg", root / "network") == tuple(map(bytes.fromhex, pins))
    ports = [local_port() for _ in range(3)]
    while len(set(ports)) != 3:
        ports = [local_port() for _ in range(3)]

    for index in range(3):
        command(node, "init", f"node-{index}", "network", *pins)

    processes = {}

    def start(index):
        with (root / f"node-{index}.log").open("a") as log:
            peers = [ports[0]] if index != 0 else []
            processes[index] = subprocess.Popen(
                [str(node), "run", f"node-{index}", *pins, ports[index], *peers],
                cwd=root,
                stdout=log,
                stderr=log,
                text=True,
            )

    def stop(index):
        process = processes.pop(index)
        process.terminate()
        try:
            assert process.wait(timeout=15) == 0
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()

    def query(index, address=None):
        return command(node, "query", ports[index], *pins, *([address] if address else []), check=False)

    def wait_height(height):
        end = time.monotonic() + 75
        while time.monotonic() < end:
            outputs = [query(i, recipient["address"]) for i in range(3)]
            if all(output.returncode == 0 for output in outputs):
                values = [output.stdout.splitlines() for output in outputs]
                if values[0] == values[1] == values[2] and int(fields(values[0][0])["height"]) == height:
                    return fields(values[0][0]), fields(values[0][1])
            time.sleep(0.2)
        raise AssertionError(f"three nodes did not agree at height {height}")

    try:
        for index in range(3):
            start(index)
        initial, _ = wait_height(0)
        assert initial["unique_humans"] == "2" and initial["grants_nusa"] == "200000000"

        transfer = command(
            wallet, "sign-transfer", "restored.wallet", config, 0, genesis, 1, 6, 0,
            recipient["address"], 12000000, secret=password,
        ).stdout
        (root / "transfer.ops").write_text(transfer)

        authorized = command(
            node, "authorize-bootstrap", ports[0], *pins, "operator.wallet", 0,
            "transfer.ops", secret=password,
        ).stdout
        check_permit(authorized, bytes.fromhex(config), bytes.fromhex(genesis), 0)
        (root / "authorized.ops").write_text(authorized)
        command(node, "submit", "node-0", "authorized.ops")
        first, balance = wait_height(1)
        assert balance["balance_nusa"] == "12000000"
        assert first["ordinary_nusa"] == "100000"

        replay = command(
            node, "authorize-bootstrap", ports[0], *pins, "operator.wallet", 0,
            "transfer.ops", secret=password, check=False,
        )
        assert replay.returncode != 0 and "AccountSequenceMismatch" in replay.stderr
        overspend = command(
            wallet, "sign-transfer", "seed.wallet", config, 1, first["tip"], 2, 6, 1,
            recipient["address"], 1000000000, secret=password,
        ).stdout
        (root / "overspend.ops").write_text(overspend)
        refusal = command(
            node, "authorize-bootstrap", ports[0], *pins, "operator.wallet", 0,
            "overspend.ops", secret=password, check=False,
        )
        assert refusal.returncode != 0 and "InsufficientBalance" in refusal.stderr

        for index in range(3):
            stop(index)
            status = command(node, "inspect", f"node-{index}", *pins, recipient["address"]).stdout.splitlines()
            assert fields(status[0]) == first and fields(status[1]) == balance
            start(index)
        reopened, post_balance = wait_height(1)
        assert first == reopened and balance == post_balance
        print(f"Three independent nodes agreed before and after restart at height {first['height']}.")
        print("Verified fresh genesis, grant, wallet backup and restore, confirmed transfer, replay and overspending refusal.")
        identity_height = demonstrate_identity(root, node, wallet, command, password, ports[0], pins, query)
        final, _ = wait_height(identity_height)
        assert final["unique_humans"] == "9" and final["grant_slots"] == "10"
        for index in range(3):
            stop(index)
            start(index)
        assert wait_height(identity_height)[0] == final
        public_logs = "\n".join((root / f"node-{i}.log").read_text() for i in range(3))
        for private in ("controlled-city", "elsewhere", "suspensions", "fingerprint", "ecg", "reputation"):
            assert private not in public_logs
        work = [fields(line.removeprefix("mined ")) for line in public_logs.splitlines() if line.startswith("mined ")]
        times = [int(record["work_us"]) for record in work]
        attempts = [int(record["attempts"]) for record in work]
        if times:
            print(f"Proof generation across {len(times)} blocks: median={statistics.median(times):g} µs, max={max(times)} µs, maximum attempts={max(attempts)}.")
        linux_metrics = Path(f"/proc/{processes[0].pid}/status")
        if linux_metrics.exists():
            print("Restarted node " + next(line.strip() for line in linux_metrics.read_text().splitlines() if line.startswith("VmHWM:")))
        print(f"Three nodes agreed after the private-workflow run and restart at height {identity_height}.")
    finally:
        for index in list(processes):
            stop(index)



def capture(index, delta=0):
    return {
        "version": 1,
        "source": "controlled-synthetic",
        "fingerprint": {
            "finger": "left_little",
            "quality": 90,
            "features": [18 + 99 * index + i + delta for i in range(16)],
        },
        "ecg": {
            "quality": 90,
            "beats": 20,
            **{
                name: start + index * spacing + delta
                for name, start, spacing in [
                    ("rr_ms", 280, 160), ("pr_ms", 54, 38), ("qrs_ms", 32, 32),
                    ("qtc_ms", 160, 64), ("p_uv", 20, 80), ("r_uv", 100, 250),
                ]
            },
        },
    }


def demonstrate_identity(root, node, wallet, command, password, peer, pins, query):
    serial = 0
    timepoint = 1000

    def path(label):
        nonlocal serial
        serial += 1
        return root / f"{serial}-{label}.json"

    def safe_json(label, value):
        target = path(label)
        target.touch(mode=0o600, exist_ok=False)
        target.write_text(json.dumps(value))
        return target

    def verify(subcommand, *args, use_password=True, check=True):
        return command(
            node, "verify", subcommand, peer, *pins, *args,
            secret=password if use_password else None, check=check,
        )

    def wait_tip(height):
        end = time.monotonic() + 40
        while time.monotonic() < end:
            result = query(0)
            if result.returncode == 0:
                status = fields(result.stdout.strip())
                if int(status["height"]) == height:
                    return status
            time.sleep(0.05)
        raise AssertionError(f"producer did not reach height {height}")

    def submit(batch):
        height = int(fields(query(0).stdout.strip())["height"])
        command(node, "submit", "node-0", batch)
        return wait_tip(height + 1)

    seeds = root / "seeds.json"
    authorized = path("batch")
    verify("init", "registry", "operator.wallet", "controlled", timepoint, seeds, authorized, 30)
    submit(authorized)

    participants = ["seed.wallet", "second-seed.wallet"]
    mining_wallet = participants[0]

    def signed(credential, payload):
        document = safe_json("request", payload)
        output = path("signed")
        verify("sign", credential, document, output)
        return output

    def apply(*requests, expect_success=True):
        mine = signed(mining_wallet, {"action": "mine"})
        batch = path("batch")
        result = verify(
            "apply", "registry", "operator.wallet", timepoint, mine, batch, *requests,
            check=expect_success,
        )
        if not expect_success:
            assert result.returncode != 0 and not batch.exists()
            return result
        return submit(batch)

    def inbox(credential):
        request = signed(credential, {"action": "inbox"})
        output = path("inbox")
        verify("inbox", "registry", request, output, use_password=False)
        return json.loads(output.read_text())

    def assignments(subject, exclude=()):
        result = []
        for credential in participants:
            if credential in exclude or credential == subject:
                continue
            for assignment in inbox(credential)["assignments"]:
                if assignment["active"] and assignment["subject"] == subject:
                    result.append((credential, assignment))
        return result

    def for_subject(credential, exclude=()):
        return assignments(inbox(credential)["human"], (*exclude, credential))

    def vote(credential, assignment, answer, data=None):
        assert "previous_answers" not in assignment and assignment["your_answer"] is None
        return signed(credential, {
            "action": "review",
            "assignment": assignment["assignment"],
            "answer": answer,
            "capture": data,
        })

    def new_wallet(index):
        credential = f"participant-{index}.wallet"
        command(wallet, "create", credential, secret=password)
        return credential

    for index in range(2, 10):
        credential = new_wallet(index)
        first_city = "elsewhere" if index == 2 else "controlled-city"
        apply(signed(credential, {"action": "apply", "city": first_city}))
        if index == 2:
            pending = inbox(credential)
            assert pending["city"] == "elsewhere"
            assert pending["cases"][-1]["reason"] == "insufficient_independent_local_reviewers"
            apply(signed(credential, {"action": "move_city", "city": "controlled-city"}))
        [(first, visit)] = for_subject(credential)
        if index == 2:
            wrong = next(member for member in participants if member != first)
            apply(vote(wrong, visit, "supports", capture(index)), expect_success=False)
        primary = vote(first, visit, "supports", capture(index))
        pending = apply(primary)
        assert int(pending["unique_humans"]) == index
        [(second, review)] = for_subject(credential)
        assert first != second and review["case"] == visit["case"]
        confirmed = apply(vote(second, review, "supports"))
        assert int(confirmed["unique_humans"]) == index + 1
        assert int(confirmed["grant_slots"]) == index + 1
        assert inbox(credential)["status"] == "confirmed"
        participants.append(credential)
        if index == 2:
            apply(primary, expect_success=False)
    assert confirmed["grants_nusa"] == "1000000000"
    print("Ten controlled humans enrolled and ten 10-MRY grants were issued. Local assignment and city moves verified.")

    def dispute(credential, data, later_answers):
        [(first, visit)] = for_subject(credential)
        apply(vote(first, visit, "supports", data))
        [(second, comparison)] = for_subject(credential)
        assert second != first and comparison["case"] == visit["case"]
        apply(vote(second, comparison, "contradicts"))
        updates = for_subject(credential)
        assert len(updates) == 3
        assert len({name for name, _ in updates} | {first, second, credential}) == 6
        assert all(assignment["case"] == visit["case"] for _, assignment in updates)
        apply(*(vote(name, assignment, answer) for (name, assignment), answer in zip(updates, later_answers)))
        return first, second, visit["case"]

    repeated = new_wallet(10)
    apply(signed(repeated, {"action": "apply", "city": "controlled-city"}))
    a, c, _ = dispute(repeated, capture(1, delta=2), ["contradicts"] * 3)
    assert inbox(repeated)["status"] == "duplicate"
    points_before = (inbox(a)["points"], inbox(c)["points"])
    assert fields(query(0).stdout.strip())["grant_slots"] == "10"

    # Conflicting modalities are pending, and a split follow-up earns no scores.
    conflicting = new_wallet(11)
    apply(signed(conflicting, {"action": "apply", "city": "controlled-city"}))
    conflict = capture(1, delta=1)
    conflict["ecg"] = capture(8)["ecg"]
    first, second, case = dispute(conflicting, conflict, ["supports", "contradicts", "inconclusive"])
    pending = inbox(conflicting)
    assert pending["status"] == "pending"
    assert next(item for item in pending["cases"] if item["case"] == case)["outcome"] is None
    assert (inbox(a)["points"], inbox(c)["points"]) == points_before
    assert inbox(first)["status"] == inbox(second)["status"] == "confirmed"

    # Exercise a later correction on a known enrolled duplicate. A and C
    # address this observation only. No earlier, different capture is scored.
    subject = participants[-1]
    apply(signed(subject, {"action": "recheck"}))
    dispute(subject, capture(1, delta=3), ["contradicts"] * 3)
    assert inbox(subject)["status"] == "duplicate"
    address = fields(command(wallet, "address", subject, secret=password).stdout)["address"]
    result = query(0, address).stdout.splitlines()
    assert fields(result[0])["unique_humans"] == "9"
    assert fields(result[0])["grant_slots"] == "10"
    assert int(fields(result[1])["balance_nusa"]) >= 100_000_000

    accommodation = new_wallet(12)
    apply(signed(accommodation, {"action": "apply", "city": "controlled-city",
                                "accommodation": "designated_finger_unavailable"}))
    panel = for_subject(accommodation)
    assert len(panel) == 3
    # The first designated reviewer is the only one who can attach partial
    # capture. Repeating an existing ECG must never approve the applicant.
    partial = capture(1)
    partial["fingerprint"] = None
    accepted = False
    for credential, assignment in panel:
        request = vote(credential, assignment, "supports", partial)
        # The packet's case outcome is still blinded. The designated primary
        # capture position is explicit in the CLI projection.
        if assignment["can_attach_capture"]:
            apply(request)
            accepted = True
            break
    assert accepted
    remaining = for_subject(accommodation)
    assert len(remaining) == 2
    apply(*(vote(credential, assignment, "supports") for credential, assignment in remaining))
    assert inbox(accommodation)["enrollment_note"] == "accommodation_possible_duplicate"

    timepoint += 31 * 86_400
    applied = apply()
    saved = inbox(participants[1])
    assert any(case["purpose"] == "periodic" for case in saved["cases"])
    shutil.copytree(root / "registry", root / "registry-backup")
    request = signed(participants[1], {"action": "inbox"})
    restored_result = path("restored-operator-inbox")
    verify("inbox", "registry-backup", request, restored_result, use_password=False)
    assert json.loads(restored_result.read_text()) == saved
    print("Verified changed-capture duplicates, three blinded follow-ups, an unresolved conflict, duplicate correction, accessibility review, periodic scheduling, and private-state backup.")
    return int(applied["height"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin-dir", type=Path, default=Path("target/release"))
    parser.add_argument("--work-dir", type=Path, help="create and retain this new private directory")
    args = parser.parse_args()
    if args.work_dir:
        path = args.work_dir.resolve()
        path.mkdir(mode=0o700)
        run_demo(args.bin_dir.resolve(), path)
    else:
        with tempfile.TemporaryDirectory(prefix="mirror-v1-") as path:
            run_demo(args.bin_dir.resolve(), Path(path))


if __name__ == "__main__":
    main()
