#!/usr/bin/env python3
"""Drive the real GUI and Mirror processes on disposable Linux paths."""
import argparse
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import sys
import tempfile
import time
from urllib.parse import urlsplit

from playwright.sync_api import expect, sync_playwright

GUI = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(GUI))
from app import sample_capture


def available_port():
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        return listener.getsockname()[1]


class Service:
    def __init__(self, root, binaries):
        self.root = root
        self.binaries = binaries

    def __enter__(self):
        self.process = subprocess.Popen(
            [sys.executable, str(GUI / "serve.py"), "--port", "0", "--bin-dir", str(self.binaries),
             "--allow-root", str(self.root), "--state-dir", str(self.root / "state"),
             "--backup-dir", str(self.root / "backups")],
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env={**os.environ, "PYTHONDONTWRITEBYTECODE":"1"},
        )
        line = self.process.stdout.readline()
        if not line.startswith("Mirror GUI http://127.0.0.1:"):
            raise AssertionError(f"GUI failed to start: {self.process.stderr.read()}")
        self.url = line.strip().removeprefix("Mirror GUI ")
        self.origin = urlsplit(self.url).geturl().split("/#")[0]
        return self

    def __exit__(self, *_):
        if self.process.poll() is None:
            self.process.terminate()
        out, errors = self.process.communicate(timeout=35)
        self.output = out + errors
        assert self.process.returncode == 0, self.output


class Browser:
    def __init__(self, chromium, service):
        self.page = chromium.new_page(viewport={"width": 1380, "height": 920})
        self.service = service
        self.browser_errors = []
        self.traffic = []
        self.page.on("pageerror", lambda error: self.browser_errors.append(str(error)))
        self.page.on("request", lambda req: self.traffic.append(req.url))
        self.page.goto(service.url)
        expect(self.page.get_by_role("heading", name="Home", exact=True)).to_be_visible()
        response = self.page.request.post(service.origin + "/api/session", headers={"Origin":service.origin}, data={})
        assert response.ok, response.text()
        self.headers = {"Origin":service.origin,"X-Mirror-CSRF":response.json()["csrf"]}

    def close(self):
        assert not self.browser_errors, self.browser_errors
        assert all(value.startswith(self.service.origin) for value in self.traffic), self.traffic
        self.page.close()

    def api(self, action, data=None, *, status=200):
        response = self.page.request.post(self.service.origin + "/api/" + action, headers=self.headers, data=data or {})
        payload = response.json()
        assert response.status == status, (action, response.status, payload)
        return payload.get("result", payload)

    def nav(self, name):
        self.page.get_by_role("navigation").get_by_role("link",name=name,exact=True).click()
        expect(self.page.get_by_role("heading",name="Registry operator" if name=="Operator" else name,exact=True)).to_be_visible()

    def click(self, name, index=None):
        modal = self.page.get_by_role("dialog")
        target = modal if modal.count() and modal.is_visible() else self.page
        button = target.get_by_role("button", name=name, exact=True)
        if index is not None:
            button = button.nth(index)
        button.click()

    def fill(self, fields):
        for name,value in fields.items():
            control = self.page.get_by_role("dialog").locator(f"[name={name}]")
            if isinstance(value, bool):
                control.set_checked(value)
            elif isinstance(value, bytes):
                control.set_input_files({"name":"controlled.json","mimeType":"application/json","buffer":value})
            elif control.evaluate("(input) => input.tagName") == "SELECT":
                control.select_option(str(value))
            else:
                control.fill(str(value))

    def submit(self, title, fields=None, expect_close=True):
        self.fill(fields or {})
        self.click(title)
        if expect_close:
            expect(self.page.get_by_role("dialog")).not_to_be_visible(timeout=30_000)

    def selected_wallet(self, wallet):
        self.page.get_by_label("Selected wallet").select_option(wallet["id"])
        expect(self.page.get_by_label("Selected wallet")).to_have_value(wallet["id"])

    def wallets(self):
        return {wallet["label"]:wallet for wallet in self.api("config")["wallets"]}

    def wait_chain(self, network, height, wallet=None, synced=False):
        end = time.monotonic() + 35
        while time.monotonic() < end:
            args = {"network":network["id"], "wallet":wallet["id"] if wallet else ""}
            view = self.api("dashboard", args)
            if (view["chain"] is not None and view["chain"]["height"] >= height
                and (not synced or (len(view["nodes"]) == 2 and all(n["online"] and n["tip"] == view["chain"]["tip"] for n in view["nodes"])))):
                self.click("Refresh")
                return view
            time.sleep(.08)
        raise AssertionError(f"chain did not reach height {height}")


def run(root, binaries, chromium_path, screenshot):
    password = secrets.token_hex(16)
    with sync_playwright() as browser:
        chromium = browser.chromium.launch(executable_path=chromium_path, headless=True, args=["--no-sandbox"])
        try:
            with Service(root, binaries) as service:
                gui = Browser(chromium, service)
                security_guards(browser, gui, service)
                exercise(gui, root, password, screenshot)
                gui.close()
            assert password not in service.output
            for file in (root / "state/logs").glob("*"):
                assert password not in file.read_text() and "controlled-synthetic" not in file.read_text()
            with Service(root, binaries) as service:
                gui = Browser(chromium, service)
                last = gui.api("config")
                reopened = next(item for item in last["networks"] if item["name"] == "Controlled Mirror")
                alice = next(wallet for wallet in last["wallets"] if wallet["label"] == "First human")
                stopped = gui.api("dashboard",{"network":reopened["id"],"wallet":alice["id"]})
                assert stopped["source"] == "stopped" and stopped["chain"]["height"] == 5
                assert not stopped["wallet_unlocked"] and stopped["activity"] == []
                gui.nav("Network")
                gui.click("Start node",0)
                gui.wait_chain(reopened,5)
                gui.nav("Settings")
                gui.click("Shut down Mirror")
                gui.submit("Stop nodes and exit")
                expect(gui.page.get_by_text("Mirror stopped. Reopen it from the launcher.")).to_be_visible()
                gui.close()
        finally:
            chromium.close()


def security_guards(browser, gui, service):
    context = browser.request.new_context()
    origin = {"Origin": service.origin}
    assert context.post(service.origin + "/api/config", headers=origin, data={}).status == 401
    assert context.post(service.origin + "/api/session", headers=origin, data={"token":service.url.split("open=")[1]}).status == 401
    assert gui.page.request.post(service.origin + "/api/config", headers={"Origin":"https://unauthorized.example"}, data={}).status == 403
    assert gui.page.request.post(service.origin + "/api/config", headers=origin, data={}).status == 403
    assert context.get(service.origin + "/",headers={"Host":"rebinding.invalid"}).status == 403
    assert context.get(service.origin + "/state/workspace.json").status == 404
    assert context.get(service.origin + "/").headers["content-security-policy"].startswith("default-src 'none'")
    context.dispose()


def exercise(gui, root, secret, screenshot):
    gui.nav("Wallet")
    for label in ("Registry key", "First human", "Second human", "Applicant"):
        gui.click("Create wallet")
        gui.submit("Create wallet",{"label":label,"password":secret})
    wallets = gui.wallets()
    operator, first, second, applicant = (wallets[key] for key in ("Registry key", "First human", "Second human", "Applicant"))
    gui.nav("Network")
    gui.click("Create network")
    ports = [available_port(),available_port()]
    while ports[0] == ports[1]:
        ports[1] = available_port()
    gui.submit("Generate genesis", {
        "name":"Controlled Mirror","root":str(root / "original"),"port":ports[0],
        "operator":operator["id"],"seed1":first["id"],"seed2":second["id"],
        "seed1Password":secret,"seed2Password":secret,"city":"control-city","synthetic":True,
    })
    network = gui.api("config")["networks"][0]
    gui.click("Start node")
    expect(gui.page.get_by_role("button",name="Stop node",exact=True)).to_be_enabled()
    gui.click("Add local node")
    gui.submit("Add node",{"label":"Follower","port":ports[1],"peers":f"127.0.0.1:{ports[0]}"})
    gui.click("Start node",1)
    gui.wait_chain(network,0,synced=True)
    assert gui.api("node-start",{"network":network["id"]},status=409)["code"] == "node_busy"
    assert gui.api("operator-overview",{"network":network["id"],"operator":first["id"],"password":secret},status=403)["code"] == "operator"

    gui.nav("Operator")
    gui.click("Initialize private registry")
    gui.submit("Authorize and submit",{"password":secret})
    gui.wait_chain(network,1)

    gui.selected_wallet(applicant)
    gui.nav("Ant’s Kiss")
    gui.click("Apply for registration")
    gui.submit("Sign request",{"city":"control-city","password":secret})
    assert gui.api("participant",{"network":network["id"],"wallet":applicant["id"],"action":"apply",
                                  "city":"control-city","password":secret},status=409)["code"] == "duplicate"
    mine(gui, first, secret)
    process(gui, secret, label="Applicant · Enrollment")
    gui.wait_chain(network,2)

    assigned = None
    for candidate in (first,second):
        packet = gui.api("inbox",{"network":network["id"],"wallet":candidate["id"],"password":secret})["data"]
        if any(item["active"] for item in packet["assignments"]):
            assigned = candidate
    assert assigned
    other = second if assigned == first else first
    review(gui, assigned, secret, sample_capture(2))
    mine(gui, first, secret)
    process(gui, secret, label=f"{assigned['label']} · Verification result")
    gui.wait_chain(network,3)
    assert not any(item["active"] for item in gui.api("inbox",{"network":network["id"],"wallet":assigned["id"],"password":secret})["data"]["assignments"])
    review(gui, other, secret)
    mine(gui, first, secret)
    process(gui, secret, label=f"{other['label']} · Verification result")
    view = gui.wait_chain(network,4,applicant,True)
    assert view["chain"]["account"]["nusa"] == "100000000" and view["chain"]["humans"] == 3
    gui.selected_wallet(first)
    gui.nav("Ant’s Kiss")
    gui.click("Open private inbox")
    gui.submit("Open inbox",{"password":secret})
    expect(gui.page.get_by_text("Strong standing",exact=True)).to_be_visible()
    expect(gui.page.get_by_text("+5%",exact=True)).to_be_visible()

    gui.selected_wallet(applicant)
    gui.nav("Wallet")
    addrs = {"network":network["id"],"wallet":applicant["id"],"recipient":first["address"]}
    for amount in ("0","0.00000001","-1","1e2"):
        assert gui.api("wallet-review",{**addrs,"amount":amount},status=400)["code"] == "invalid"
    assert gui.api("wallet-review",{**addrs,"amount":"11"},status=409)["code"] == "funds"
    assert gui.api("wallet-review",{**addrs,"recipient":"bad","amount":"1"},status=400)["code"] == "invalid"
    gui.click("Send MRY")
    gui.submit("Review transfer",{"recipient":first["address"],"amount":"0.1234567"},False)
    expect(gui.page.get_by_role("heading",name="Review transfer",exact=True)).to_be_visible()
    expect(gui.page.get_by_text("1234567",exact=True)).to_be_visible()
    gui.submit("Sign transfer",{"password":secret+"invalid"},False)
    expect(gui.page.get_by_role("alert")).to_have_text("The wallet password did not unlock this file.")
    gui.submit("Sign transfer",{"password":secret})
    assert gui.api("wallet-review",{**addrs,"amount":"0.1234567"},status=409)["code"] == "duplicate"

    mine(gui, first, secret)
    operator_open(gui,secret)
    gui.click("Authorize block")
    gui.page.get_by_role("dialog").get_by_text("Applicant · Transfer 0.1234567 MRY",exact=True).click()
    quote = gui.api("wallet-review",{"network":network["id"],"wallet":second["id"],"recipient":first["address"],"amount":"1"})
    gui.submit("Authorize and submit",{"password":secret})
    view = gui.wait_chain(network,5,applicant,True)
    stale = gui.api("wallet-send",{"token":quote["token"],"password":secret},status=409)
    assert stale["code"] == "stale"
    assert view["chain"]["account"]["nusa"] == "98765433"
    assert any(item["kind"]=="transfer" and item["status"]=="confirmed" for item in view["activity"])
    assert gui.api("dashboard",{"network":network["id"],"wallet":first["id"]})["chain"]["latest_reward"]["nusa"] == "105000"

    gui.selected_wallet(applicant)
    gui.nav("Wallet")
    gui.click("Back up wallet")
    gui.submit("Back up wallet",{"password":secret},False)
    expect(gui.page.get_by_role("heading",name="Wallet backup verified")).to_be_visible()
    gui.click("Done")
    gui.click("Restore wallet")
    gui.submit("Restore wallet",{"label":"Restored applicant","path":str(root / "backups/Applicant.wallet"),"password":secret})
    assert gui.wallets()["Restored applicant"]["address"] == applicant["address"]
    gui.nav("Settings")
    gui.click("Dark theme")
    gui.selected_wallet(applicant)
    gui.nav("Home")
    if screenshot:
        gui.page.screenshot(path=str(screenshot),animations="disabled")
    gui.page.set_viewport_size({"width":390,"height":844})
    assert gui.page.evaluate("document.documentElement.scrollWidth <= innerWidth")
    gui.nav("Settings")
    gui.click("Light theme")
    assert gui.page.locator("html").get_attribute("data-theme") == "light"
    assert gui.api("network-backup",{"network":network["id"],"name":"unauthorized",
                                    "operator":first["id"],"password":secret},status=403)["code"] == "operator"
    gui.click("Back up network")
    gui.submit("Stop nodes and back up",{"name":"Controlled archive","password":secret},False)
    expect(gui.page.get_by_role("heading",name="Archive checksum verified")).to_be_visible(timeout=30_000)
    gui.click("Done")
    archive = root / "backups/Controlled archive.zip"
    assert gui.api("wallet-review",{**addrs,"amount":"1"},status=409)["code"] == "offline"
    assert oct(archive.stat().st_mode & 0o777) == "0o600"
    gui.click("Restore network")
    gui.submit("Verify and restore",{"archive":archive.name,"destination":str(root / "restored"),"password":secret},False)
    expect(gui.page.get_by_role("heading",name="Network archive restored")).to_be_visible(timeout=30_000)
    gui.click("Done")
    gui.nav("Network")
    gui.click("Open existing network")
    gui.submit("Review network",{"root":str(root / "restored"),"name":"Restored network"},False)
    expect(gui.page.get_by_role("heading",name="Confirm trusted network pins")).to_be_visible()
    gui.submit("Open network")
    restored = next(item for item in gui.api("config")["networks"] if item["name"]=="Restored network")
    snapshot = gui.wait_chain(restored,5)
    assert snapshot["source"] == "stopped" and snapshot["chain"]["tip"] == view["chain"]["tip"]
    original = gui.api("dashboard",{"network":network["id"]})
    assert original["source"] == "stopped" and original["chain"]["tip"] == view["chain"]["tip"]


def mine(gui,wallet,password):
    gui.selected_wallet(wallet)
    gui.nav("Mining")
    gui.click("Sign mining request")
    gui.submit("Sign request",{"password":password})


def operator_open(gui,password):
    gui.nav("Operator")
    gui.click("Open operator queue")
    gui.submit("Open operator queue",{"password":password})


def process(gui,password,label):
    operator_open(gui,password)
    gui.click("Process registry requests")
    gui.page.get_by_role("dialog").get_by_text(label,exact=True).click()
    gui.submit("Authorize and submit",{"password":password})


def review(gui,wallet,password,capture=None):
    gui.selected_wallet(wallet)
    gui.nav("Ant’s Kiss")
    gui.click("Open private inbox")
    gui.submit("Open inbox",{"password":password})
    gui.click("Submit result")
    fields = {"answer":"supports","password":password}
    if capture:
        fields["capture"] = json.dumps(capture).encode()
    gui.submit("Sign request",fields)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--bin-dir", type=Path, default=GUI.parent / "target/release")
    p.add_argument("--chromium", default="/usr/bin/chromium")
    p.add_argument("--screenshot", type=Path)
    args = p.parse_args()
    with tempfile.TemporaryDirectory(prefix="mirror-gui-browser-") as path:
        run(Path(path), args.bin_dir.resolve(), args.chromium, args.screenshot)
    print("Chromium GUI acceptance passed with real Mirror wallet, verifier and two node processes.")
