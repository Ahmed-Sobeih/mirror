#!/usr/bin/env python3
"""Package a selected Mirror GUI revision and its built Linux x86-64 tools."""
import argparse
from datetime import datetime, timezone
import hashlib
from pathlib import Path
import stat
import subprocess
import zipfile

ROOT = Path(__file__).resolve().parents[1]
NAME = "Mirror-GUI-1.1.0-linux-x86_64"
DOCS = ("GUI_USER_GUIDE.md", "GUI_SECURITY.md", "GUI_ACHIEVEMENT.md", "WALLET_V1.md", "EXPERIMENTAL_V1.md")
APP = (
    "Launch Mirror.cmd", "launch-wsl.sh", "serve.py", "app.py", "backend.py", "files.py",
    "static/index.html", "static/app.css", "static/app.js",
)


def git(*args):
    return subprocess.check_output(["git", "-C", str(ROOT), *args], stderr=subprocess.DEVNULL)


def file_at(revision, path):
    return git("show", f"{revision}:{path}")


def archive(output, binaries, revision):
    revision = git("rev-parse", "--verify", revision + "^{commit}").decode().strip()
    time = datetime.fromtimestamp(int(git("show","-s","--format=%ct",revision)), timezone.utc).timetuple()[:6]
    stamp = max((1980, 1, 1, 0, 0, 0), time)
    files = {path:file_at(revision, "gui/"+path) for path in APP}
    files["Launch Mirror.cmd"] = files["Launch Mirror.cmd"].replace(b"\r\n", b"\n").replace(b"\n", b"\r\n")
    files.update({f"docs/{doc}":file_at(revision, f"docs/{doc}") for doc in DOCS})
    files["README.txt"] = files["docs/GUI_USER_GUIDE.md"]
    files["REVISION"] = (revision + "\n").encode()
    for name in ("mirror-v1", "mirror-wallet"):
        artifact = (binaries / name).read_bytes()
        if artifact[:6] != b"\x7fELF\x02\x01" or artifact[18:20] != b"\x3e\x00":
            raise ValueError(f"{name} must be a built Linux x86-64 ELF executable")
        files[f"bin/{name}"] = artifact
    files["SHA256SUMS"] = "".join(
        f"{hashlib.sha256(data).hexdigest()}  {path}\n" for path,data in sorted(files.items())
    ).encode()
    output.mkdir(parents=True, exist_ok=True)
    target = output / (NAME + ".zip")
    with zipfile.ZipFile(target, "x", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as bundle:
        for path, data in sorted(files.items()):
            entry = zipfile.ZipInfo("Mirror GUI/" + path, stamp)
            entry.create_system = 3
            mode = 0o755 if path.startswith("bin/") or path.endswith(".sh") else 0o644
            entry.external_attr = (stat.S_IFREG | mode) << 16
            bundle.writestr(entry, data, compress_type=zipfile.ZIP_DEFLATED, compresslevel=9)
    with target.with_suffix(".zip.sha256").open("x") as checksum:
        checksum.write(f"{hashlib.sha256(target.read_bytes()).hexdigest()}  {target.name}\n")
    print(f"{target} packaged from {revision}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin-dir", type=Path, default=ROOT / "target/release")
    parser.add_argument("--revision", default="HEAD")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    archive(args.out.resolve(), args.bin_dir.resolve(), args.revision)
