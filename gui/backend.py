"""Fixed process invocations and validated public projection."""
import hashlib
import ipaddress
import json
import os
from pathlib import Path
import re
import subprocess
import time

from files import Problem, regular

HEX = re.compile(r"[a-f0-9]{64}\Z")
SIGNED_RECORD = re.compile(rb"(?:[a-f0-9]{2}){1,291}\n")
ZERO = "0" * 64


def digest(data):
    return hashlib.sha256(hashlib.sha256(data).digest()).hexdigest()


def hex64(value):
    if not isinstance(value, str) or not HEX.fullmatch(value):
        raise Problem("Enter a complete 64-character lowercase address or pin.")
    return value


def port(value):
    raw = str(value)
    if not raw.isascii() or not raw.isdecimal() or len(raw) > 5 or not 1024 <= int(raw) <= 65535:
        raise Problem("Choose a port between 1024 and 65535.")
    return int(raw)


def peer(value):
    if not isinstance(value, str) or len(value) > 60:
        raise Problem("Use a numeric peer address and port.")
    try:
        host, separator, number = value.rpartition(":")
        if not separator:
            raise ValueError
        parsed = ipaddress.ip_address(host.removeprefix("[").removesuffix("]"))
        if parsed.version == 6 and host != f"[{host.lstrip('[').rstrip(']')}]":
            raise ValueError
    except ValueError:
        raise Problem("Use a numeric peer such as 127.0.0.1:7441.") from None
    address = f"[{parsed}]" if parsed.version == 6 else str(parsed)
    return f"{address}:{port(number)}"


def amount_nusa(value):
    if not isinstance(value, str) or not re.fullmatch(r"[0-9]{1,13}(?:\.[0-9]{1,7})?", value):
        raise Problem("Enter a positive MRY amount with up to 7 decimal places.")
    whole, _, fraction = value.partition(".")
    amount = int(whole) * 10_000_000 + int(fraction.ljust(7, "0"))
    if not 0 < amount < 2**64:
        raise Problem("The amount is outside Mirror’s supported range.")
    return amount


def password_bytes(value):
    if not isinstance(value, str):
        raise Problem("Enter the wallet password.")
    try:
        buffer = value.encode()
    except UnicodeError:
        raise Problem("Enter a valid password.") from None
    if not 8 <= len(buffer) <= 256 or b"\n" in buffer or b"\x00" in buffer:
        raise Problem("Enter a wallet password of 8–256 UTF-8 bytes on one line.")
    return buffer + b"\n"


ERRORS = (
    ("wallet authentication failed", "The wallet password did not unlock this file.", "password"),
    ("not the pinned experimental operator", "This wallet does not hold the network’s operator key.", "operator"),
    ("different network or registry checkpoint", "This request is stale. Ask the participant to sign again.", "stale"),
    ("signed mining request is required", "This mining request is stale or belongs to another parent block.", "stale"),
    ("AccountSequenceMismatch", "The transaction sequence has changed. Review and sign a fresh transfer.", "stale"),
    ("InsufficientBalance", "The sending wallet has insufficient confirmed funds.", "funds"),
    ("InvalidSignature", "Mirror rejected the signature.", "signature"),
    ("mining requires an eligible", "This participant is ineligible for mining at the selected checkpoint.", "ineligible"),
    ("unknown private credential", "This wallet has no identity in the selected registry.", "unknown_identity"),
    ("no accepted private registry checkpoint", "The private registry is awaiting activation.", "registry_inactive"),
    ("assignment is unavailable", "This assignment is stale, closed, or assigned to another verifier.", "stale"),
    ("verifier is not eligible", "The selected wallet is ineligible to submit a review.", "ineligible"),
    ("bootstrap capture needs independent review", "One or more bootstrap captures need independent review.", "bootstrap"),
    ("node requires explicit recover", "The node needs explicit CLI recovery before use.", "recover"),
    ("private registry snapshot is missing", "The selected network’s private snapshot is missing.", "snapshot"),
    ("keys", "Mirror rejected the supplied keys or configuration.", "backend"),
    ("File exists", "The destination or pending slot is already in use.", "exists"),
    ("Connection refused", "The selected node is offline.", "offline"),
    ("store is already owned", "Another process owns this node’s storage.", "node_busy"),
)


class Backend:
    def __init__(self, bin_dir):
        self.bin_dir = Path(bin_dir).resolve()
        self.env = {"PATH": "/usr/bin:/bin", "LANG": "C.UTF-8", "RUST_BACKTRACE": "0", "HOME": str(Path.home())}
        for binary in ("mirror-v1", "mirror-wallet"):
            if not (self.bin_dir / binary).is_file() or not os.access(self.bin_dir / binary, os.X_OK):
                raise Problem("Install the compatible Linux Mirror tools or use the bundled tools.")

    def argv(self, binary, args):
        if binary not in ("mirror-v1", "mirror-wallet"):
            raise ValueError("unknown Mirror command")
        return [str(self.bin_dir / binary), *map(str, args)]

    def run(self, binary, *args, password=None, timeout=20):
        supplied = password_bytes(password) if password is not None else b""
        try:
            result = subprocess.run(self.argv(binary, args), input=supplied, capture_output=True,
                                    env=self.env, timeout=timeout, check=False)
        except subprocess.TimeoutExpired:
            raise Problem("Mirror did not finish in time. Refresh the current state before retrying.", "timeout", 503) from None
        if result.returncode:
            message = result.stderr.decode("utf-8", "replace")
            for pattern, safe, code in ERRORS:
                if pattern in message:
                    raise Problem(safe, code, 409)
            raise Problem("Mirror refused this operation. Check the selected network, files and inputs.", "backend", 409)
        return result.stdout

    def json(self, *args):
        return json.loads(self.run("mirror-v1", *args))

    def wallet(self, action, source, password, destination=None):
        args = [action, source]
        if destination is not None:
            args.append(destination)
        result = self.run("mirror-wallet", *args, password=password).decode().strip()
        return {k: hex64(v) for k, v in (field.split("=", 1) for field in result.split())}

    def operations(self, path):
        data = regular(path, 64 * 583)
        records = data.splitlines(keepends=True)
        if not records or any(not SIGNED_RECORD.fullmatch(line) for line in records):
            raise Problem("Mirror returned an unsupported signed batch.")
        return data, digest(bytes.fromhex(records[-1].decode()))

    def spawn(self, data, pins, listen, peers, log):
        args = ("run", data, *pins, listen, *peers)
        fd = os.open(log, os.O_CREAT | os.O_TRUNC | os.O_WRONLY | os.O_NOFOLLOW, 0o600)
        with os.fdopen(fd, "wb") as output:
            return subprocess.Popen(self.argv("mirror-v1", args), stdin=subprocess.DEVNULL,
                                    stdout=output, stderr=output, env=self.env, start_new_session=True)

    def safe_log(self, path):
        if not path.exists():
            return []
        fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
        with os.fdopen(fd, "rb") as stream:
            stream.seek(max(0, os.fstat(stream.fileno()).st_size - 65_536))
            lines = stream.read(65_536).decode("utf-8", "replace").splitlines()
        safe = []
        for line in lines:
            if re.fullmatch(r"(?:mined height=[0-9]+ tip=[a-f0-9]{64} attempts=[0-9]+ work_us=[0-9]+|stopped)", line):
                safe.append(line)
            elif line.startswith("ready "):
                safe.append("Node started and is serving the pinned chain.")
            elif re.fullmatch(r"synced peer=[0-9a-fA-F.:\[\]]+ height=[0-9]+ tip=[a-f0-9]{64}", line):
                safe.append(line)
            elif line.startswith("pending batch declined"):
                safe.append("Node declined a pending batch.")
            elif line.startswith("peer=") and "sync failed:" in line:
                safe.append("A configured peer could not synchronize.")
            elif line.startswith("mirror-v1:"):
                safe.append("The node exited with an error. Verify the port and data folder.")
        return safe[-30:]


def timestamp():
    return int(time.time())
