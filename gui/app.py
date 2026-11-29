"""Mirror V1.1 workspace operations. Rust owns all ledger and verifier decisions."""
from contextlib import contextmanager
import fcntl
import json
import os
from pathlib import Path
import re
import secrets
import subprocess
import tempfile
import time
import zipfile

from backend import ZERO, amount_nusa, digest, hex64, peer, port, timestamp
from files import Problem, backup, name, private_dir, read_json, regular, restore, save_json, under, write_new

CITY = re.compile(r"[a-z0-9-]{1,64}\Z")
VERSION = "1.1.0"


def ident():
    return secrets.token_hex(12)


def sample_capture(index, delta=0):
    return {
        "version": 1, "source": "controlled-synthetic",
        "fingerprint": {"finger": "left_little", "quality": 90,
                        "features": [18 + index * 99 + i + delta for i in range(16)]},
        "ecg": {"quality": 90, "beats": 20, **{
            key: start + index * step + delta for key, start, step in
            (("rr_ms", 280, 160), ("pr_ms", 54, 38), ("qrs_ms", 32, 32),
             ("qtc_ms", 160, 64), ("p_uv", 20, 80), ("r_uv", 100, 250))
        }},
    }


class Workspace:
    def __init__(self, backend, state_dir, roots, backup_dir):
        self.backend = backend
        self.state_dir = private_dir(state_dir)
        self.roots = roots
        if backup_dir is None:
            preferred = Path.home() / "mirror-backups"
            try:
                self.backup_dir = private_dir(preferred)
            except (OSError, Problem):
                self.backup_dir = private_dir(self.state_dir / "backups")
        else:
            self.backup_dir = private_dir(backup_dir)
        self.wallet_dir = private_dir(self.state_dir / "wallets")
        self.outbox = private_dir(self.state_dir / "outbox")
        self.logs = private_dir(self.state_dir / "logs")
        self.temp_dir = private_dir(self.state_dir / "requests")
        self.path = self.state_dir / "workspace.json"
        self.owner = (self.state_dir / "workspace.lock").open("a+b")
        try:
            fcntl.flock(self.owner, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            self.owner.close()
            raise Problem("Mirror GUI is already running for this workspace.") from None
        self.state = read_json(self.path) if self.path.exists() else {"networks": [], "wallets": [], "activity": []}
        self.processes = {}

    def save(self):
        save_json(self.path, self.state)

    def local(self, value, **options):
        return under(value, self.roots, **options)

    def network_root(self, raw, *, new=False):
        root = self.local(raw, directory=True, new=new)
        protected = (self.state_dir, self.backup_dir)
        if root in self.roots or any(root.is_relative_to(path) or path.is_relative_to(root) for path in protected):
            raise Problem("Choose a separate Mirror network folder.")
        for linked in self.state["networks"]:
            existing = Path(linked["root"])
            if (root != existing or new) and (root.is_relative_to(existing) or existing.is_relative_to(root)):
                raise Problem("Choose a folder separate from the already linked networks.")
        return root

    @contextmanager
    def temporary(self):
        with tempfile.TemporaryDirectory(dir=self.temp_dir) as raw:
            yield Path(raw)

    def net(self, value):
        return self.find("networks", value, "Select a network first.")

    def wallet(self, value):
        return self.find("wallets", value, "Select a wallet first.")

    def find(self, group, value, message):
        for item in self.state[group]:
            if item["id"] == value:
                return item
        raise Problem(message)

    def pins(self, network):
        return network["config"], network["genesis"]

    def node(self, network, value=None):
        matching = next((item for item in network["nodes"] if item["id"] == value), None)
        if matching:
            return matching
        if value is None and network["nodes"]:
            return network["nodes"][0]
        raise Problem("Select an initialized node.")

    def listen(self, node):
        return f"127.0.0.1:{node['port']}"

    def peer_json(self, network, node=None, address="-", wanted=()):
        return self.backend.json("observe", self.listen(node or self.node(network)), *self.pins(network), address, *wanted)

    def cfg(self, data, _session):
        return {
            "version": VERSION, "networks": self.state["networks"], "wallets": self.state["wallets"],
            "locations": {"application": str(self.state_dir), "wallets": str(self.wallet_dir),
                          "backups": str(self.backup_dir), "tools": str(self.backend.bin_dir)},
            "suggested_network": "~/mirror-networks/personal-test",
            "archives": sorted(path.name for path in self.backup_dir.glob("*.zip")
                               if path.is_file() and not path.is_symlink()
                               and path.with_suffix(".json").is_file())[-100:],
        }

    def discover(self, data, _session):
        root = self.network_root(data.get("root"))
        children = [path for path in sorted(root.iterdir())[:250] if path.is_dir() and not path.is_symlink()]
        nested = [path for container in children if container.name.lower() in ("nodes", "data", "public", "chain")
                  for path in sorted(container.iterdir())[:30] if path.is_dir() and not path.is_symlink()]
        matches = [root, *children, *nested]
        if data.get("bundle"):
            bundles = [self.local(data["bundle"], directory=True)]
        else:
            bundles = [path for path in matches
                       if (path / "manifest.mnm2").is_file() and (path / "genesis.mrb2").is_file()]
        if len(bundles) != 1 or not bundles[0].is_relative_to(root):
            raise Problem("Choose the public bundle folder containing manifest.mnm2 and genesis.mrb2.")
        public = self.backend.json("bundle", bundles[0])
        nodes = [str(path) for path in matches
                 if all((path / part).is_dir() and not (path / part).is_symlink() for part in ("control", "store"))]
        registry = next((str(path) for path in children if path.name == "registry" and (path / "snapshots").is_dir()), "")
        if not registry:
            registries = [str(path) for path in children if (path / "snapshots").is_dir()]
            registry = registries[0] if len(registries) == 1 else ""
        wallets = []
        scan = [root, *[child for child in children if child.name.lower() in ("keys", "wallets", "credentials")]]
        for folder in scan:
            for path in sorted(folder.iterdir())[:250]:
                if path.is_symlink() or not path.is_file() or path.stat().st_size != 92:
                    continue
                if regular(path, 92).startswith(b"MWL1"):
                    wallets.append(str(path))
        return {"root": str(root), "bundle": str(bundles[0]), "nodes": nodes[:10],
                "registry": registry, "wallet_candidates": wallets[:30], **public}

    def open_network(self, data, session):
        config, genesis = hex64(data.get("config")), hex64(data.get("genesis"))
        scanned = self.discover(data, session)
        if (config, genesis) != (scanned["config"], scanned["genesis"]):
            raise Problem("The local bundle changed after pin review.", "pins", 409)
        existing = next((item for item in self.state["networks"] if item["root"] == scanned["root"]), None)
        if existing:
            if self.pins(existing) != (config, genesis) or existing["bundle"] != scanned["bundle"]:
                raise Problem("This location is already linked with different network pins.", "pins", 409)
            return existing
        registry = data.get("registry") or scanned["registry"]
        root = Path(scanned["root"])
        if registry:
            resolved = self.local(registry, directory=True)
            if not resolved.is_relative_to(root):
                raise Problem("Keep the registry inside the selected network folder for full backup.")
            registry = str(resolved)
        network = {
            "id": ident(), "name": name(data.get("name") or root.name), "root": str(root),
            "bundle": scanned["bundle"], "config": config, "genesis": genesis, "operator": scanned["operator"],
            "seeds": scanned["seeds"], "registry": registry or str(root / "registry"), "nodes": [],
            "wallet_candidates": scanned["wallet_candidates"], "mode": data.get("mode", "existing"),
        }
        for index, raw in enumerate(scanned["nodes"]):
            directory = self.local(raw, directory=True)
            self.backend.json("observe-stopped", directory, config, genesis, "-")
            node_port = 7441 + index
            network["nodes"].append({
                "id": ident(), "path": str(directory), "label": directory.name, "port": node_port,
                "peers": [] if index == 0 else ["127.0.0.1:7441"],
            })
        self.state["networks"].append(network)
        self.save()
        return network

    def create_network(self, data, session):
        raw = data.get("root")
        if not raw:
            base = next((root for root in self.roots if root == Path.home()), self.roots[0])
            container = private_dir(base / "mirror-networks")
            raw = str(container / name(data.get("name")))
        root = self.network_root(raw, new=True)
        city = self.city(data.get("city"))
        operator = self.wallet(data.get("operator"))
        seeds = [self.wallet(data.get(key)) for key in ("seed1", "seed2")]
        if len({item["id"] for item in [operator, *seeds]}) != 3:
            raise Problem("Select separate wallets for the operator and both bootstrap humans.")
        if not data.get("synthetic") and not isinstance(data.get("captures"), list):
            raise Problem("Import two supervised captures or choose the disposable synthetic setup.")
        captures = data.get("captures") if not data.get("synthetic") else [
            {"city": city, "seed_index": index, "capture": sample_capture(index)} for index in range(2)
        ]
        if not isinstance(captures, list) or len(captures) != 2:
            raise Problem("Import exactly two entries in the bootstrap capture file.")
        mode = "synthetic" if data.get("synthetic") else "experimental"
        passwords = [data.get("seed1Password"), data.get("seed2Password")]
        for seed, password in zip(seeds, passwords):
            unlocked = self.backend.wallet("address", self.local(seed["path"]), password)
            if unlocked.get("public_key") != seed["public_key"]:
                raise Problem("A selected wallet changed on disk.")
        # Work in a private sibling and publish only the completed public bundle.
        with tempfile.TemporaryDirectory(dir=root.parent) as temporary:
            stage = Path(temporary)
            capture_file = write_new(stage / "bootstrap.json", captures)
            config_file = stage / "profile.cfg"
            stdout = self.backend.run("mirror-v1", "configure", config_file, capture_file,
                                      operator["public_key"], *(seed["public_key"] for seed in seeds)).decode()
            config = hex64(stdout.strip().removeprefix("config="))
            proofs = [self.backend.run("mirror-v1", "approve-seed", config_file, config, index,
                                       seed["path"], password=password).decode().strip()
                      for index, (seed, password) in enumerate(zip(seeds, passwords))]
            public = stage / "network"
            self.backend.run("mirror-v1", "genesis", public, config_file, config, *proofs)
            accepted = self.backend.json("bundle", public)
            root.mkdir(mode=0o700, exist_ok=False)
            try:
                public.rename(root / "network")
                config_file.rename(root / "profile.cfg")
                capture_file.rename(root / "bootstrap.json")
            except OSError:
                raise Problem("Genesis was generated but the new folder needs inspection.", "publish", 409) from None
        opened = self.open_network({"root": str(root), "name": data.get("name"), "mode": mode, **accepted}, session)
        self.add_node({"network": opened["id"], "label": "Producer", "port": data.get("port", 7441), "peers": []}, session)
        return opened

    def add_node(self, data, _session):
        network = self.net(data.get("network"))
        if len(network["nodes"]) >= 10:
            raise Problem("This workspace supports up to ten local nodes per network.")
        root = Path(network["root"])
        label = name(data.get("label"))
        existing = bool(data.get("path"))
        path = self.local(data["path"], directory=True) if existing else self.local(str(root / label), new=True)
        if not path.is_relative_to(root) or any(item["path"] == str(path) for item in network["nodes"]):
            raise Problem("Select a unique node folder inside the selected network.")
        settings = self.node_settings(data)
        self.check_node_port(network, settings["port"])
        if existing:
            self.backend.json("observe-stopped", path, *self.pins(network), "-")
        else:
            self.backend.run("mirror-v1", "init", path, network["bundle"], *self.pins(network))
        node = {"id": ident(), "path": str(path), "label": label, **settings}
        network["nodes"].append(node)
        self.save()
        return node

    def node_settings(self, data):
        selected_port = port(data.get("port"))
        raw_peers = data.get("peers", [])
        if not isinstance(raw_peers, list) or len(raw_peers) > 4:
            raise Problem("Enter up to four peer addresses.")
        peers = list(dict.fromkeys(peer(value) for value in raw_peers))
        if f"127.0.0.1:{selected_port}" in peers:
            raise Problem("The local listen address cannot be its own peer.")
        return {"port": selected_port, "peers": peers}

    def check_node_port(self, network, value, ignore=None):
        if any(item["port"] == value and item["id"] != ignore for item in network["nodes"]):
            raise Problem("Each configured node needs a different local port.")

    def log_path(self, node):
        return self.logs / (node["id"] + ".log")

    def live(self, node):
        proc = self.processes.get(node["id"])
        return proc is not None and proc.poll() is None

    def change_node(self, data, _session):
        network = self.net(data.get("network"))
        node = self.node(network, data.get("node"))
        if self.live(node):
            raise Problem("Stop the node before changing its configuration.", "node_busy", 409)
        settings = self.node_settings(data)
        self.check_node_port(network, settings["port"], node["id"])
        node.update(settings)
        self.save()
        return node

    def start(self, data, _session):
        network = self.net(data.get("network"))
        node = self.node(network, data.get("node"))
        if self.live(node) or any(
                other["path"] == node["path"] and self.live(other)
                for known in self.state["networks"] for other in known["nodes"]):
            raise Problem("This node is already running in Mirror GUI.", "node_busy", 409)
        path = self.local(node["path"], directory=True)
        self.backend.json("observe-stopped", path, *self.pins(network), "-")
        process = self.backend.spawn(path, self.pins(network), self.listen(node), node["peers"], self.log_path(node))
        self.processes[node["id"]] = process
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline and process.poll() is None:
            if "Node started and is serving the pinned chain." in self.backend.safe_log(self.log_path(node)):
                return self.peer_json(network, node)
            time.sleep(.07)
        if process.poll() is None:
            self.stop_process(process)
        raise Problem("The node could not start. Check its listen port and storage.", "node_start", 409)

    def stop_process(self, process):
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(25)
            except subprocess.TimeoutExpired:
                raise Problem("The node is still shutting down. Refresh before backing up.", "busy", 409) from None
        if process.returncode != 0:
            raise Problem("The node exited with an error. Inspect its stopped state before backup.", "node_exit", 409)

    def stop(self, data, _session):
        network = self.net(data.get("network"))
        node = self.node(network, data.get("node"))
        if self.live(node):
            self.stop_process(self.processes[node["id"]])
        return self.backend.json("observe-stopped", self.local(node["path"], directory=True), *self.pins(network), "-")

    def stop_all(self):
        live = [proc for proc in self.processes.values() if proc.poll() is None]
        for proc in live:
            proc.terminate()
        for proc in live:
            self.stop_process(proc)

    def registry_path(self, network, fresh=False):
        raw = network["registry"]
        path = Path(raw)
        if not path.is_relative_to(network["root"]):
            raise Problem("Choose a private registry inside the selected network.")
        if fresh and not path.exists():
            return self.local(raw, new=True)
        return self.local(raw, directory=True)

    def change_registry(self, data, _session):
        network = self.net(data.get("network"))
        self.operator_key(network["operator"], data)
        path = self.local(data.get("path"), directory=True)
        if not path.is_relative_to(network["root"]) or not (path / "snapshots").is_dir():
            raise Problem("Select a registry snapshots directory’s parent inside this network.")
        network["registry"] = str(path)
        self.save()
        return network

    def link_wallet(self, action, data):
        raw = data.get("path")
        if not raw and action == "create":
            raw = str(self.wallet_dir / (name(data.get("label")) + ".wallet"))
        src = self.local(raw, new=action == "create")
        result = self.backend.wallet(action, src, data.get("password"))
        return self.remember_wallet(src, data.get("label"), result)

    def open_wallet(self, action, data, session):
        record = self.link_wallet(action, data)
        session.setdefault("wallets", set()).add(record["id"])
        return record

    def unlock_wallet(self, data, session):
        wallet = self.wallet(data.get("wallet"))
        current = self.backend.wallet("address", self.local(wallet["path"]), data.get("password"))
        if current["public_key"] != wallet["public_key"]:
            raise Problem("The linked wallet changed on disk.", "wallet_changed", 409)
        session.setdefault("wallets", set()).add(wallet["id"])
        return wallet

    def remember_wallet(self, path, label, result):
        existing = next((wallet for wallet in self.state["wallets"] if wallet["path"] == str(path)), None)
        if existing:
            if existing["public_key"] != result["public_key"]:
                raise Problem("The linked wallet path now contains a different key.", "wallet_changed", 409)
            return existing
        wallet = {"id": ident(), "label": name(label or path.stem), "path": str(path), **result}
        self.state["wallets"].append(wallet)
        self.save()
        return wallet

    def wallet_backup(self, data, _session):
        wallet = self.wallet(data.get("wallet"))
        path = data.get("destination") or str(self.backup_dir / (name(wallet["label"]) + ".wallet"))
        target = self.local(path, new=True)
        self.backend.wallet("backup", self.local(wallet["path"]), data.get("password"), target)
        return {"path": str(target)}

    def wallet_restore(self, data, _session):
        target = self.local(data.get("destination") or str(self.wallet_dir / (name(data.get("label")) + ".wallet")), new=True)
        source = self.local(data.get("path"))
        result = self.backend.wallet("restore", source, data.get("password"), target)
        wallet = self.remember_wallet(target, data.get("label"), result)
        _session.setdefault("wallets", set()).add(wallet["id"])
        return wallet

    def city(self, value):
        if not isinstance(value, str) or not CITY.fullmatch(value):
            raise Problem("Use a city code with lowercase letters, digits and hyphens.")
        return value

    def verify_args(self, name, network, *args):
        return ("verify", name, self.listen(self.node(network)), *self.pins(network), *args)

    def ensure_operator(self, network, data):
        wallet = self.wallet(data.get("operator"))
        if wallet["public_key"] != network["operator"]:
            raise Problem("Choose the pinned operator wallet for this network.", "operator", 403)
        return self.local(wallet["path"])

    def operator_key(self, expected, data):
        wallet = self.wallet(data.get("operator"))
        if wallet["public_key"] != expected:
            raise Problem("Choose the pinned operator wallet for this network.", "operator", 403)
        path = self.local(wallet["path"])
        key = self.backend.wallet("address", path, data.get("password"))
        if key["public_key"] != expected:
            raise Problem("This file does not hold the pinned operator key.", "operator", 403)
        return path

    def sign_private(self, network, wallet, request, password, tmp):
        source = write_new(tmp / "request.json", request)
        output = tmp / "signed.json"
        self.backend.run("mirror-v1", *self.verify_args("sign", network, self.local(wallet["path"]), source, output),
                         password=password)
        signed = read_json(output)
        if bytes(signed["statement"]["signer"]).hex() != wallet["public_key"]:
            raise Problem("The linked wallet changed on disk.", "wallet_changed", 409)
        return output

    def inbox(self, data, session):
        network, wallet = self.net(data.get("network")), self.wallet(data.get("wallet"))
        with self.temporary() as tmp:
            initial = self.peer_json(network)
            signed = self.sign_private(network, wallet, {"action": "inbox"}, data.get("password"), tmp)
            output = tmp / "inbox.json"
            self.backend.run("mirror-v1", *self.verify_args("inbox", network, self.registry_path(network), signed, output))
            if self.peer_json(network)["checkpoint"] != initial["checkpoint"]:
                raise Problem("The registry changed during refresh. Reopen the inbox.", "stale", 409)
            session.setdefault("wallets", set()).add(wallet["id"])
            return {"checkpoint": initial["checkpoint"], "data": read_json(output)}

    def overview(self, data, _session):
        network = self.net(data.get("network"))
        path = self.operator_key(network["operator"], data)
        chain = self.peer_json(network)
        items = self.activity(network)
        wanted = {item["digest"] for item in items[-100:] if "digest" in item}
        if wanted:
            chain = self.peer_json(network, wanted=sorted(wanted))
        self.reconcile(network, chain, items, wanted)
        pending = []
        for entry in items:
            if entry["status"] == "awaiting_operator":
                wallet = self.wallet(entry["wallet"])
                pending.append({**entry, "wallet_label": wallet["label"]})
        cases = []
        if chain["checkpoint"] != ZERO:
            with self.temporary() as tmp:
                output = tmp / "operator-overview.json"
                self.backend.run("mirror-v1", *self.verify_args("overview", network, self.registry_path(network), path, output),
                                 password=data.get("password"))
                cases = read_json(output)["pending"]
        batches = [
            {key: item[key] for key in ("kind", "status", "time", "height") if key in item}
            for item in items if "batch_hash" in item
        ]
        return {"queue": pending, "cases": cases, "batches": batches[-20:],
                "tip": chain["tip"], "checkpoint": chain["checkpoint"]}

    def activity(self, network):
        return [entry for entry in self.state["activity"] if entry["network"] == network["id"]]

    def record(self, network, values, data=None):
        if len(self.state["activity"]) >= 4_000:
            raise Problem("The local activity log has reached its V1.1 capacity.")
        entry = {"id": ident(), "network": network["id"], "time": timestamp(), **values}
        if data is not None:
            write_new(self.outbox / entry["id"], data)
        self.state["activity"].append(entry)
        self.save()
        return entry

    def pending_item(self, network, record_id, kinds):
        record = next((item for item in self.activity(network) if item["id"] == record_id), None)
        if not record or record["status"] != "awaiting_operator" or record["kind"] not in kinds:
            raise Problem("Select a current request awaiting operator authorization.", "stale", 409)
        return record

    def participant(self, data, session):
        network, wallet = self.net(data.get("network")), self.wallet(data.get("wallet"))
        action = data.get("action")
        current = self.peer_json(network, address=wallet["address"])
        if current["checkpoint"] == ZERO:
            raise Problem("Activate the private registry before issuing participant requests.", "registry_inactive", 409)
        request = {"action": action}
        if action in ("apply", "move_city"):
            request["city"] = self.city(data.get("city"))
            if action == "apply":
                accommodation = data.get("accommodation") or None
                if accommodation not in (None, "designated_finger_unavailable", "standard_ecg_unavailable", "other_capture_limitation"):
                    raise Problem("Choose a supported accommodation.")
                request["accommodation"] = accommodation
        elif action == "review":
            assignment = data.get("assignment")
            if not isinstance(assignment, list) or len(assignment) != 32 or any(type(value) is not int or not 0 <= value <= 255 for value in assignment):
                raise Problem("Select an assignment from your private inbox.")
            answer = data.get("answer")
            if answer not in ("supports", "contradicts", "inconclusive"):
                raise Problem("Choose a verification outcome.")
            capture = data.get("capture")
            if capture is not None and not isinstance(capture, dict):
                raise Problem("Import a standardized capture JSON object.")
            request.update(assignment=assignment, answer=answer, capture=capture)
        elif action not in ("recheck", "mine"):
            raise Problem("Choose a supported participant action.")
        discriminator = bytes(request["assignment"]).hex() if action == "review" else ""
        active = self.activity(network)
        self.reconcile(network, current, active, set())
        if any(item.get("wallet") == wallet["id"] and item["kind"] == action and item["status"] in ("awaiting_operator", "submitted")
               and item.get("assignment", "") == discriminator for item in active):
            raise Problem("A request for this action is already pending.", "duplicate", 409)
        with self.temporary() as tmp:
            signed = self.sign_private(network, wallet, request, data.get("password"), tmp)
            envelope = read_json(signed)
            statement = envelope["statement"]
            anchor = bytes(statement["parent"]).hex()
            checkpoint = bytes(statement["checkpoint"]).hex()
            if anchor != current["tip"] or checkpoint != current["checkpoint"]:
                raise Problem("The node advanced during signing. Review and sign again.", "stale", 409)
            session.setdefault("wallets", set()).add(wallet["id"])
            return self.record(network, {
                "kind": action, "wallet": wallet["id"], "status": "awaiting_operator",
                "anchor": anchor, "checkpoint": checkpoint, "assignment": discriminator,
            }, regular(signed, 1024 * 1024))

    def preview_transfer(self, data, session):
        network, wallet = self.net(data.get("network")), self.wallet(data.get("wallet"))
        recipient, amount = hex64(data.get("recipient")), amount_nusa(data.get("amount"))
        current = self.peer_json(network, address=wallet["address"])
        if amount > int(current["account"]["nusa"]):
            raise Problem("The amount exceeds your confirmed balance.", "funds", 409)
        if any(item.get("address") == wallet["address"] and item["kind"] == "transfer"
               and item.get("sequence") == current["account"]["sequence"] and item["status"] in ("awaiting_operator", "submitted")
               for item in self.activity(network)):
            raise Problem("Finish or discard the pending transfer before sending again.", "duplicate", 409)
        review = {
            "network": network["id"], "wallet": wallet["id"], "recipient": recipient,
            "amount": str(amount), "tip": current["tip"], "height": current["height"],
            "sequence": current["account"]["sequence"], "expires": timestamp() + 120,
        }
        token = ident()
        session["draft"] = (token, review)
        return {"token": token, "from": wallet["address"], "recipient": recipient, "nusa": str(amount)}

    def confirm_transfer(self, data, session):
        prepared = session.get("draft")
        if not prepared or data.get("token") != prepared[0] or timestamp() > prepared[1]["expires"]:
            raise Problem("Review the transfer again before signing.", "stale", 409)
        review = prepared[1]
        network, wallet = self.net(review["network"]), self.wallet(review["wallet"])
        current = self.peer_json(network, address=wallet["address"])
        if current["tip"] != review["tip"] or current["account"]["sequence"] != review["sequence"]:
            session.pop("draft", None)
            raise Problem("The network advanced. Review the transfer again.", "stale", 409)
        if int(review["amount"]) > int(current["account"]["nusa"]):
            raise Problem("The amount exceeds your confirmed balance.", "funds", 409)
        if any(item.get("address") == wallet["address"] and item["kind"] == "transfer"
               and item.get("sequence") == review["sequence"] and item["status"] in ("awaiting_operator", "submitted")
               for item in self.activity(network)):
            raise Problem("This wallet already has a transfer with that sequence.", "duplicate", 409)
        height = review["height"]
        self.unlock_wallet({"wallet": wallet["id"], "password": data.get("password")}, session)
        signed = self.backend.run("mirror-wallet", "sign-transfer", self.local(wallet["path"]), network["config"],
                                  height, review["tip"], height + 1, height + 24, review["sequence"],
                                  review["recipient"], review["amount"], password=data.get("password"))
        if not re.fullmatch(rb"(?:[a-f0-9]{2}){1,291}\n", signed):
            raise Problem("The wallet did not produce a supported transfer.")
        session.pop("draft", None)
        return self.record(network, {
            "kind": "transfer", "wallet": wallet["id"], "address": wallet["address"], "status": "awaiting_operator", "recipient": review["recipient"],
            "nusa": review["amount"], "sequence": review["sequence"], "anchor": review["tip"],
            "until": height + 24, "digest": digest(bytes.fromhex(signed.decode())),
        }, signed)

    def authorize(self, data, _session):
        network = self.net(data.get("network"))
        operator = self.ensure_operator(network, data)
        producer = self.node(network)
        current = self.peer_json(network)
        mode = data.get("mode")
        active = self.activity(network)
        wanted = {item.get("digest") for item in active[-100:] if item.get("digest")}
        if wanted:
            current = self.peer_json(network, wanted=sorted(wanted))
        self.reconcile(network, current, active, wanted)
        selected = data.get("items", [])
        if not isinstance(selected, list) or len(selected) > 32 or len(set(selected)) != len(selected):
            raise Problem("Choose up to 32 distinct pending operations.")
        linked = []
        allowed = {"apply", "move_city", "review", "recheck"} if mode == "apply" else {"transfer"}
        for item in selected:
            linked.append(self.pending_item(network, item, allowed))
        with self.temporary() as tmp:
            output = tmp / "batch"
            inputs = [self.outbox / entry["id"] for entry in linked]
            password = data.get("password")
            if mode == "initialize":
                if current["checkpoint"] != ZERO or selected:
                    raise Problem("Initialize the registry only on a fresh experimental network.")
                captures = data.get("captures")
                if captures is None:
                    path = self.local(str(Path(network["root"]) / "bootstrap.json"))
                    captures = read_json(path)
                seed_input = write_new(tmp / "seeds.json", captures)
                period = str(data.get("period", "180"))
                if not re.fullmatch(r"[0-9]{1,4}", period) or not 1 <= int(period) <= 3650:
                    raise Problem("Enter a review interval between 1 and 3,650 days.")
                self.backend.run("mirror-v1", *self.verify_args("init", network, self.registry_path(network, True),
                                 operator, "realtime", "now", seed_input, output, period), password=password)
            elif current["checkpoint"] == ZERO and mode == "bootstrap":
                index = data.get("seedIndex", 0)
                if type(index) is not int or not 0 <= index < len(network["seeds"]):
                    raise Problem("Choose one of the verified bootstrap humans.")
                merged = [write_new(tmp / "transfers", b"".join(regular(path, 583) for path in inputs))] if inputs else []
                content = self.backend.run("mirror-v1", "authorize-bootstrap", self.listen(producer), *self.pins(network),
                                           operator, index, *merged, password=password)
                write_new(output, content)
            elif mode in ("apply", "authorize"):
                mining = self.pending_item(network, data.get("miner"), {"mine"})
                if mining["anchor"] != current["tip"]:
                    raise Problem("The miner needs to sign again for the current parent.", "stale", 409)
                linked.append(mining)
                if mode == "authorize" and inputs:
                    inputs = [write_new(tmp / "transfers", b"".join(regular(path, 583) for path in inputs))]
                self.backend.run("mirror-v1", *self.verify_args(mode, network, self.registry_path(network), operator,
                                 "now", self.outbox / mining["id"], output, *inputs), password=password)
            else:
                raise Problem("Choose a supported operator action.")
            content, permit = self.backend.operations(output)
            bundle_hash = digest(content)
            # Record publication intent first. An uncertain response is reconciled
            # against the pending slot, rejection file, or accepted chain.
            batch = self.record(network, {
                "kind": mode, "status": "submitted", "digest": permit, "batch_hash": bundle_hash,
                "anchor": current["tip"], "until": current["height"] + 1,
                "linked": [item["id"] for item in linked], "attempt": "publishing",
            })
            for item in linked:
                item.update(status="submitted", batch=batch["id"])
            self.save()
            try:
                self.backend.run("mirror-v1", "submit", self.local(producer["path"], directory=True), output)
            except Problem as error:
                if error.code != "timeout":
                    batch.update(status="failed", attempt="failed", reason=error.code)
                    for item in linked:
                        item.update(status="awaiting_operator")
                        item.pop("batch", None)
                    self.save()
                raise
            batch["attempt"] = "published"
            self.save()
            return batch

    def discard(self, data, session):
        network = self.net(data.get("network"))
        entry = self.pending_item(network, data.get("id"), {"transfer", "apply", "move_city", "review", "recheck", "mine"})
        wallet = self.wallet(entry.get("wallet"))
        compatible = {item["id"] for item in self.state["wallets"] if item["public_key"] == wallet["public_key"]}
        if not compatible.intersection(session.get("wallets", set())):
            raise Problem("Unlock the wallet before changing a pending request.", "wallet_locked", 403)
        entry.update(status="stale", reason="locally_discarded")
        self.save()
        return entry

    def reconcile(self, network, observed, items, requested):
        before = [(item["status"], item.get("height")) for item in items]
        rejected = Path(self.node(network)["path"]) / "rejected"
        batch_by_id = {item["id"]: item for item in items if "batch_hash" in item}
        for item in batch_by_id.values():
            state = item["status"]
            if state == "failed" and item.get("attempt") == "failed":
                continue
            key = item["digest"]
            if key in observed["confirmed"]:
                item.update(status="confirmed", height=observed["confirmed"][key])
            elif key in requested and state == "confirmed":
                item.update(status="reorged")
            elif state == "submitted":
                if (rejected / (item["batch_hash"] + ".batch")).is_file():
                    item.update(status="failed", reason="node_rejected")
                elif observed["height"] >= item["until"] and observed["tip"] != item["anchor"]:
                    item.update(status="stale", reason="parent_changed")
        for item in items:
            if item.get("batch") in batch_by_id:
                batch = batch_by_id[item["batch"]]
                item["status"] = batch["status"]
                if "height" in batch and batch["status"] == "confirmed":
                    item["height"] = batch["height"]
            elif item["kind"] == "transfer" and item.get("digest") in observed["confirmed"]:
                item.update(status="confirmed", height=observed["confirmed"][item["digest"]])
            elif item["kind"] == "transfer" and item["status"] == "confirmed" and item.get("digest") in requested:
                item.update(status="reorged")
            elif item["status"] == "awaiting_operator":
                account = observed.get("account")
                if ((item["kind"] == "mine" and observed["tip"] != item["anchor"])
                        or ("checkpoint" in item and observed["checkpoint"] != item["checkpoint"])
                        or (item["kind"] == "transfer" and (
                            observed["height"] >= item["until"]
                            or (account and account["address"] == item["address"]
                                and int(account["sequence"]) > int(item["sequence"]))))):
                    item.update(status="stale", reason="authorization_expired")
        if before != [(item["status"], item.get("height")) for item in items]:
            self.save()

    def dashboard(self, data, session):
        network = self.net(data.get("network"))
        wallet = self.wallet(data["wallet"]) if data.get("wallet") else None
        address = wallet["address"] if wallet else "-"
        entries = self.activity(network)
        wanted = {item["digest"] for item in entries[-100:] if "digest" in item}
        chosen, source, nodes = None, None, []
        for index, node in enumerate(network["nodes"]):
            status = {"id": node["id"], "online": False, "owned": self.live(node), "state": "offline"}
            try:
                view = self.peer_json(network, node, address if chosen is None else "-",
                                      sorted(wanted) if index == 0 else ())
                status.update(online=True, height=view["height"], tip=view["tip"], state="online")
                if chosen is None:
                    chosen, source = view, "producer" if index == 0 else "peer"
                if index == 0:
                    self.reconcile(network, view, entries, wanted)
            except Problem:
                if index == 0:
                    try:
                        snapshot = self.backend.json("observe-stopped", self.local(node["path"], directory=True),
                                                     *self.pins(network), address)
                        status.update(height=snapshot["height"], tip=snapshot["tip"], state="stopped")
                        chosen, source = snapshot, "stopped"
                    except Problem as error:
                        status["state"] = "recovery required" if error.code == "recover" else "offline"
            if status["online"] and source == "stopped":
                try:
                    chosen, source = self.peer_json(network, node, address), "peer"
                except Problem:
                    pass
            nodes.append(status)
        log = self.backend.safe_log(self.log_path(network["nodes"][0])) if network["nodes"] else []
        work = next((line.rsplit("=", 1)[1] for line in reversed(log) if line.startswith("mined ")), None)
        unlocked = wallet and wallet["id"] in session.get("wallets", set())
        aliases = {item["id"] for item in self.state["wallets"]
                   if unlocked and item["public_key"] == wallet["public_key"]}
        personal = [item for item in entries if item.get("wallet") in aliases]
        return {"chain": chosen, "source": source, "nodes": nodes, "observed": timestamp(),
                "work_us": work, "activity": personal[-100:], "wallet_unlocked": bool(unlocked)}

    def backup_network(self, data, _session):
        network = self.net(data.get("network"))
        self.operator_key(network["operator"], data)
        root = self.local(network["root"], directory=True)
        candidate = self.backup_dir / (name(data.get("name")) + ".zip")
        if candidate.with_suffix(".json").exists():
            raise Problem("Choose a new archive name.")
        directories = [self.local(node["path"], directory=True) for node in network["nodes"]]
        if not directories:
            raise Problem("Initialize a node before backing up the network.")
        # A CLI-started node can live below a subfolder the GUI hasn't linked.
        extra, seen = [], 0
        for current, folders, files in os.walk(root, followlinks=False):
            seen += len(folders) + len(files)
            if seen > 20_000:
                raise Problem("The network exceeds the GUI archive file limit.")
            if {"control", "store"}.issubset(folders):
                extra.append(self.local(current, directory=True))
        for node in network["nodes"]:
            if self.live(node):
                self.stop_process(self.processes[node["id"]])
        for path in set(directories + extra):
            self.backend.json("observe-stopped", path, *self.pins(network), "-")
        check = backup(root, candidate, directories + extra)
        write_new(candidate.with_suffix(".json"), {"operator": network["operator"], "sha256": check})
        return {"path": str(candidate), "sha256": check}

    def restore_network(self, data, session):
        archive = self.backup_dir / (name(data.get("archive", "").removesuffix(".zip")) + ".zip")
        source = self.local(str(archive))
        metadata = read_json(self.local(str(archive.with_suffix(".json"))), 1024)
        self.operator_key(hex64(metadata["operator"]), data)
        if regular(archive.with_suffix(".sha256"), 256).decode().strip() != hex64(metadata["sha256"]):
            raise Problem("The archive checksum sidecar differs from the workspace record.", "checksum", 409)
        destination = self.network_root(data.get("destination"), new=True)
        try:
            check = restore(source, destination)
        except (zipfile.BadZipFile, UnicodeError):
            raise Problem("The archive could not be verified.") from None
        return {"path": str(destination), "sha256": check, "preview": self.discover({"root": str(destination)}, session)}

    def lock_views(self, _data, session):
        session.pop("wallets", None)
        session.pop("draft", None)
        return {"locked": True}

    def node_log(self, data, _session):
        node = self.node(self.net(data.get("network")), data.get("node"))
        return self.backend.safe_log(self.log_path(node))

    def rpc(self, operation, data, session):
        routes = {
            "config": self.cfg, "lock-views": self.lock_views, "network-preview": self.discover, "network-open": self.open_network,
            "network-create": self.create_network, "node-add": self.add_node, "node-configure": self.change_node,
            "node-start": self.start, "node-stop": self.stop, "node-log": self.node_log,
            "registry-link": self.change_registry, "wallet-create": lambda d, s: self.open_wallet("create", d, s),
            "wallet-open": lambda d, s: self.open_wallet("address", d, s), "wallet-unlock": self.unlock_wallet, "wallet-backup": self.wallet_backup,
            "wallet-restore": self.wallet_restore, "wallet-review": self.preview_transfer,
            "wallet-send": self.confirm_transfer, "inbox": self.inbox, "participant": self.participant,
            "operator-overview": self.overview, "operator-authorize": self.authorize, "discard": self.discard,
            "dashboard": self.dashboard, "network-backup": self.backup_network, "network-restore": self.restore_network,
        }
        handler = routes.get(operation)
        if not handler:
            raise Problem("That action is unavailable.", "unknown", 404)
        return handler(data, session)
