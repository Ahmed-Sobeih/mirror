#!/usr/bin/env python3
"""Open an existing on-disk fixture created by the verified pre-GUI V1 tools."""
import argparse
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import secrets
import subprocess
import tempfile
import time

from playwright.sync_api import expect, sync_playwright

from e2e import Browser, GUI, Service, available_port, sample_capture


def fields(line):
    return dict(item.split("=", 1) for item in line.split())


def checksums(root):
    return {str(path.relative_to(root)): hashlib.sha256(path.read_bytes()).hexdigest()
            for path in root.rglob("*") if path.is_file()}


@contextmanager
def independent_node(binary, data, pins, endpoint):
    process = subprocess.Popen([str(binary), "run", str(data), *pins, endpoint],
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        yield process
    finally:
        if process.poll() is None:
            process.terminate()
        assert process.wait(30) == 0


def fixture(root, binary, endpoint, password):
    root.mkdir(mode=0o700)
    wallets, nodes = root / "wallets", root / "nodes"
    wallets.mkdir(mode=0o700)
    nodes.mkdir(mode=0o700)

    def command(tool, *args, unlock=False):
        return subprocess.check_output([str(binary / tool), *map(str, args)],
                                       input=(password + "\n").encode() if unlock else b"", timeout=15).decode()

    credentials = [wallets / name for name in ("operator.wallet","v1-first.wallet","v1-second.wallet")]
    names = [fields(command("mirror-wallet", "create", path, unlock=True)) for path in credentials]
    seed_file = root / "supervised-seeds.json"
    seed_file.write_text(json.dumps([{"city":"local-test","seed_index":i,"capture":sample_capture(i)} for i in range(2)]))
    seed_file.chmod(0o600)
    config_file = root / "config"
    config = fields(command("mirror-v1", "configure", config_file, seed_file, *(entry["public_key"] for entry in names)).strip())["config"]
    proofs = [command("mirror-v1", "approve-seed", config_file, config, i, credentials[i + 1], unlock=True).strip() for i in range(2)]
    bundle = root / "public"
    genesis = fields(command("mirror-v1", "genesis", bundle, config_file, config, *proofs).splitlines()[-1])["genesis"]
    pins = config, genesis
    data = nodes / "Legacy producer"
    command("mirror-v1","init",data,bundle,*pins)
    with independent_node(binary / "mirror-v1", data, pins, endpoint):
        def await_height(height):
            expiry = time.monotonic() + 15
            while time.monotonic() < expiry:
                result = subprocess.run([str(binary / "mirror-v1"),"query",endpoint,*pins],
                                        capture_output=True, text=True, timeout=5)
                if result.returncode == 0 and int(fields(result.stdout)["height"]) == height:
                    return fields(result.stdout)
                time.sleep(.05)
            raise AssertionError("legacy fixture node did not reach requested height")
        await_height(0)
        operations = root / "activation.batch"
        command("mirror-v1", "verify", "init", endpoint, *pins, root / "private-registry", credentials[0],
                "realtime", "now", seed_file, operations, unlock=True)
        command("mirror-v1","submit",data,operations)
        tip = await_height(1)["tip"]
    return credentials, names, data, pins, tip


def verify(root, old, current, chromium_path):
    port = available_port()
    endpoint = f"127.0.0.1:{port}"
    password = secrets.token_hex(16)
    legacy = root / "personal-test"
    credentials, names, data, pins, tip = fixture(legacy, old, endpoint, password)
    before = checksums(legacy)
    with Service(root, current) as service, sync_playwright() as runtime:
        browser = runtime.chromium.launch(executable_path=chromium_path, headless=True, args=["--no-sandbox"])
        try:
            gui = Browser(browser, service)
            gui.nav("Network")
            gui.click("Open existing network")
            gui.submit("Review network",{"root":str(legacy)},False)
            expect(gui.page.get_by_text("1",exact=True)).to_be_visible()
            gui.submit("Open network")
            network = gui.api("config")["networks"][0]
            assert network["config"] == pins[0] and network["genesis"] == pins[1]
            assert network["nodes"][0]["path"] == str(data)
            gui.nav("Wallet")
            gui.click("Open wallet")
            gui.submit("Open wallet",{"label":"Existing V1 wallet","path":str(credentials[1]),"password":password})
            wallet = gui.wallets()["Existing V1 wallet"]
            assert wallet["address"] == names[1]["address"]
            snapshot = gui.api("dashboard",{"network":network["id"],"wallet":wallet["id"]})
            assert snapshot["source"] == "stopped" and snapshot["chain"]["tip"] == tip
            assert snapshot["chain"]["account"]["nusa"] == "100100000"
            assert checksums(legacy) == before

            gui.click("Open wallet")
            gui.submit("Open wallet",{"label":"Existing operator","path":str(credentials[0]),"password":password})
            operator = gui.wallets()["Existing operator"]
            with independent_node(old / "mirror-v1", data, pins, endpoint) as external:
                expiry = time.monotonic() + 10
                while time.monotonic() < expiry:
                    status = subprocess.run([str(old / "mirror-v1"),"query",endpoint,*pins],
                                            capture_output=True, timeout=5)
                    if status.returncode == 0:
                        break
                    time.sleep(.1)
                else:
                    raise AssertionError("external node failed to start")
                gui.api("network-backup",{"network":network["id"],"name":"busy","operator":operator["id"],
                                          "password":password},status=409)
                assert external.poll() is None and not (root / "backups/busy.zip").exists()

            gui.nav("Network")
            gui.click("Configure")
            gui.submit("Save configuration",{"port":port})
            gui.click("Start node")
            gui.wait_chain(network,1,wallet)
            gui.nav("Ant’s Kiss")
            gui.selected_wallet(wallet)
            gui.click("Open private inbox")
            gui.submit("Open inbox",{"password":password})
            expect(gui.page.get_by_text("local-test",exact=True)).to_be_visible()
            expect(gui.page.get_by_text("confirmed",exact=True)).to_be_visible()
            gui.close()
        finally:
            browser.close()
    print("V1-created network, old encrypted wallet and active private registry opened through the GUI; read-only inspection preserved byte checksums and an external writer blocked backup.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--v1-bin-dir", type=Path, required=True)
    parser.add_argument("--bin-dir", type=Path, default=GUI.parent / "target/release")
    parser.add_argument("--chromium", default="/usr/bin/chromium")
    args = parser.parse_args()
    os.umask(0o077)
    with tempfile.TemporaryDirectory(prefix="mirror-gui-compatibility-") as raw:
        verify(Path(raw), args.v1_bin_dir.resolve(), args.bin_dir.resolve(), args.chromium)
