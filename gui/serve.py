#!/usr/bin/env python3
"""Serve Mirror only on an authenticated, same-origin loopback session."""
import argparse
from http import HTTPStatus
from http.cookies import SimpleCookie
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import secrets
import signal
import subprocess
import sys
import threading
import time

from app import Workspace
from backend import Backend
from files import Problem

PACKAGE = Path(__file__).resolve().parent
STATIC = PACKAGE / "static"
DOCS = PACKAGE / "docs" if (PACKAGE / "docs").is_dir() else PACKAGE.parent / "docs"
GUIDES = {"/guide": "GUI_USER_GUIDE.md", "/security": "GUI_SECURITY.md"}
ASSETS = {"/": ("index.html", "text/html"), "/app.css": ("app.css", "text/css"),
          "/app.js": ("app.js", "text/javascript")}
BODY_LIMIT = 1024 * 1024
SESSION_SECONDS = 12 * 60 * 60
CSP = ("default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; "
       "connect-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'")


class Server(ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, port, workspace):
        super().__init__(("127.0.0.1", port), Request)
        self.workspace = workspace
        self.host = f"127.0.0.1:{self.server_address[1]}"
        self.origin = f"http://{self.host}"
        self.token = secrets.token_urlsafe(32)
        self.token_expiry = time.monotonic() + 600
        self.session = None
        self.lock = threading.RLock()


class Request(BaseHTTPRequestHandler):
    server_version = "Mirror"
    sys_version = ""

    def setup(self):
        self.request.settimeout(10)
        super().setup()

    def log_message(self, _format, *_args):
        pass

    def reply(self, status, payload, content="application/json", cookie=None):
        if not isinstance(payload, bytes):
            payload = json.dumps(payload, ensure_ascii=False).encode()
        self.send_response(status)
        self.send_header("Content-Type", content + "; charset=utf-8")
        self.send_header("Content-Length", str(len(payload)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("Referrer-Policy", "no-referrer")
        self.send_header("Content-Security-Policy", CSP)
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("X-Frame-Options", "DENY")
        self.send_header("Cross-Origin-Resource-Policy", "same-origin")
        if cookie:
            self.send_header("Set-Cookie", cookie)
        self.end_headers()
        try:
            self.wfile.write(payload)
        except (BrokenPipeError, ConnectionResetError, TimeoutError):
            pass

    def problem(self, message, status, code):
        self.reply(status, {"error": message, "code": code})

    def local_host(self):
        if self.headers.get_all("Host") != [self.server.host]:
            self.problem("Use Mirror’s exact loopback address.", HTTPStatus.FORBIDDEN, "host")
            return False
        return True

    def do_GET(self):
        if not self.local_host():
            return
        if self.path in GUIDES and (DOCS / GUIDES[self.path]).is_file():
            self.reply(HTTPStatus.OK, (DOCS / GUIDES[self.path]).read_bytes(), "text/plain")
            return
        if self.path not in ASSETS:
            self.problem("That page is unavailable.", HTTPStatus.NOT_FOUND, "unknown")
            return
        file, content = ASSETS[self.path]
        self.reply(HTTPStatus.OK, (STATIC / file).read_bytes(), content)

    def do_POST(self):
        if not self.local_host():
            return
        if (self.headers.get_all("Origin") != [self.server.origin]
                or self.headers.get("Sec-Fetch-Site") not in (None, "same-origin")):
            self.problem("This request did not come from the local Mirror page.", HTTPStatus.FORBIDDEN, "origin")
            return
        if not self.path.startswith("/api/") or "?" in self.path or "#" in self.path:
            self.problem("That action is unavailable.", HTTPStatus.NOT_FOUND, "unknown")
            return
        try:
            data = self.body()
            with self.server.lock:
                if self.path == "/api/session":
                    self.session(data)
                    return
                session = self.authorized()
                if self.path == "/api/shutdown":
                    self.server.workspace.stop_all()
                    self.reply(HTTPStatus.OK, {"stopped": True},
                               cookie="mirror_session=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0")
                    threading.Thread(target=self.server.shutdown, daemon=True).start()
                    return
                result = self.server.workspace.rpc(self.path.removeprefix("/api/"), data, session)
                self.reply(HTTPStatus.OK, {"result": result})
        except Problem as error:
            self.problem(str(error), error.status, error.code)
        except (OSError, ValueError, KeyError, TypeError, OverflowError):
            # CLI diagnostics and request content can contain private filenames.
            self.problem("Mirror could not finish this operation. Check the selected files and inputs.", 409, "local_operation")
        except Exception:
            self.problem("Mirror could not finish this operation. Refresh before retrying.", 500, "internal")

    def body(self):
        lengths = self.headers.get_all("Content-Length")
        if (self.headers.get_all("Transfer-Encoding") is not None
                or self.headers.get_content_type() != "application/json" or not lengths or len(lengths) != 1
                or not lengths[0].isascii() or not lengths[0].isdecimal()
                or len(lengths[0]) > 7 or not 0 < int(lengths[0]) <= BODY_LIMIT):
            raise Problem("Use a bounded JSON request.", "body", 413)
        try:
            data = json.loads(self.rfile.read(int(lengths[0])))
        except (ValueError, RecursionError, TimeoutError):
            raise Problem("The request is not valid JSON.", "body") from None
        if not isinstance(data, dict):
            raise Problem("The request must be a JSON object.")
        return data

    def active_session(self):
        current = self.server.session
        if current is None or current["expires"] < time.monotonic():
            return None
        parsed = SimpleCookie()
        try:
            parsed.load(self.headers.get("Cookie", ""))
        except Exception:
            return None
        supplied = parsed.get("mirror_session")
        if supplied is not None and secrets.compare_digest(supplied.value.encode(), current["id"].encode()):
            return current
        return None

    def session(self, data):
        current = self.active_session()
        if not current:
            token = data.get("token")
            if (not isinstance(token, str) or not self.server.token or time.monotonic() > self.server.token_expiry
                    or not secrets.compare_digest(token.encode(), self.server.token.encode())):
                raise Problem("Open Mirror from its launcher to begin a local session.", "session", 401)
            self.server.token = None
            current = {"id": secrets.token_urlsafe(32), "csrf": secrets.token_urlsafe(32),
                       "expires": time.monotonic() + SESSION_SECONDS}
            self.server.session = current
        cookie = f"mirror_session={current['id']}; Path=/; HttpOnly; SameSite=Strict"
        self.reply(HTTPStatus.OK, {"csrf": current["csrf"]}, cookie=cookie)

    def authorized(self):
        current = self.active_session()
        if not current:
            raise Problem("Your local session has ended. Reopen Mirror from its launcher.", "session", 401)
        csrf = self.headers.get("X-Mirror-CSRF", "").encode()
        if not secrets.compare_digest(csrf, current["csrf"].encode()):
            raise Problem("The request token is missing or invalid.", "csrf", 403)
        return current


def open_windows(url):
    for program in (Path("/mnt/c/Windows/System32/rundll32.exe"), Path("/mnt/c/Windows/explorer.exe")):
        if program.is_file():
            args = [str(program)]
            if program.name == "rundll32.exe":
                args.append("url.dll,FileProtocolHandler")
            subprocess.Popen([*args, url], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                             stderr=subprocess.DEVNULL, start_new_session=True)
            return
    print("Open the Mirror address above in your Windows browser.", flush=True)


def main():
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=7488)
    parser.add_argument("--bin-dir", type=Path, default=Path.home() / ".cargo/bin")
    parser.add_argument("--state-dir", type=Path, default=Path(os.environ.get("XDG_DATA_HOME", Path.home() / ".local/share")) / "mirror-gui")
    parser.add_argument("--backup-dir", type=Path)
    parser.add_argument("--allow-root", action="append", type=Path, default=[])
    parser.add_argument("--open-windows", action="store_true")
    args = parser.parse_args()
    roots = tuple({Path.home().resolve(), *(path.resolve() for path in args.allow_root)})
    try:
        workspace = Workspace(Backend(args.bin_dir), args.state_dir.resolve(), roots, args.backup_dir.resolve() if args.backup_dir else None)
        server = Server(args.port, workspace)
    except (Problem, OSError) as error:
        print(f"Mirror GUI: {error}", file=sys.stderr)
        return 1

    def stop(_signum, _frame):
        threading.Thread(target=server.shutdown, daemon=True).start()

    for sig in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
        signal.signal(sig, stop)
    try:
        url = server.origin + "/#open=" + server.token
        print("Mirror GUI " + url, flush=True)
        if args.open_windows:
            open_windows(url)
        server.serve_forever()
    finally:
        with server.lock:
            try:
                workspace.stop_all()
            except Problem:
                print("A node could not confirm clean shutdown. Verify its state before backup.", file=sys.stderr)
            server.server_close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
