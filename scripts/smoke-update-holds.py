#!/usr/bin/env python3
"""Exercise real Nexus fleet hold routes against local-only, non-installing fixtures."""

import argparse
import base64
import http.cookiejar
import http.server
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import tempfile
import threading
import time
import urllib.error
import urllib.request


class Fixtures(http.server.BaseHTTPRequestHandler):
    def json(self, body):
        raw = json.dumps(body).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def do_GET(self):
        if self.path == "/latest":
            port = self.server.server_port
            self.json({
                "tag_name": "v1.0.0-alpha.14",
                "html_url": f"http://127.0.0.1:{port}/notes",
                "published_at": "2026-12-20T08:00:00Z",
                "assets": [{
                    "name": "SHA256SUMS",
                    "browser_download_url": f"http://127.0.0.1:{port}/sums",
                    "size": 0,
                }],
            })
        elif self.path in ["/pi/api/v1/info", "/pi-2/api/v1/info"]:
            self.json({"version": "1.0.0-alpha.13", "update": {"arch": "amd64", "can_install": True}})
        elif self.path == "/sums":
            self.server.waiting.set()
            self.server.finish.wait(15)
            self.send_error(404)
        else:
            self.send_error(404)

    def do_POST(self):
        self.server.dispatches.append(self.path)
        self.send_error(500)

    def log_message(self, *_):
        pass


def wait_for(check, reason, seconds=15):
    until = time.monotonic() + seconds
    while time.monotonic() < until:
        result = check()
        if result:
            return result
        time.sleep(0.15)
    raise RuntimeError(f"Timed out: {reason}")


def unauthenticated():
    return urllib.request.build_opener(
        urllib.request.ProxyHandler({}), urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar())
    )


def public_key():
    # Build a local public-key fixture just to enable the real rollout entry point.
    # No release is ever signed or installed in this test.
    private_pem = subprocess.check_output(["openssl", "genpkey", "-algorithm", "Ed25519"])
    public_der = subprocess.check_output(["openssl", "pkey", "-pubout", "-outform", "DER"], input=private_pem)
    return base64.b64encode(b"Ed" + secrets.token_bytes(8) + public_der[-32:]).decode()


def run(binary: Path, panel: Path | None, preview_driver: Path | None):
    with tempfile.TemporaryDirectory(prefix="nexus-update-holds-") as work, \
            http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixtures) as fixture:
        fixture.waiting = threading.Event()
        fixture.finish = threading.Event()
        fixture.dispatches = []
        threading.Thread(target=fixture.serve_forever, daemon=True).start()
        fixture_origin = f"http://127.0.0.1:{fixture.server_port}"
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            listen = f"127.0.0.1:{s.getsockname()[1]}"
        base = f"http://{listen}"
        data = Path(work)
        token = secrets.token_hex(32)
        password = secrets.token_urlsafe(24)
        config = data / "nexus.toml"
        with config.open("x") as f:
            os.fchmod(f.fileno(), 0o600)
            f.write(f"""
name = "Nexus Lab"
listen = {json.dumps(listen)}
data_dir = {json.dumps(str(data))}
agent_token = {json.dumps(token)}
[panel]
enabled = true
dir = {json.dumps(str(panel or (data / "no-panel")))}
dist_dir = {json.dumps(str(data / "no-dist"))}
[features]
docker = false
docker_manage = false
container_exec = false
database_browser = false
host_shell = false
power = false
homeassistant = false
backup = false
[discovery]
enabled = false
[update]
check = false
url = {json.dumps(f"{fixture_origin}/latest")}
public_key = {json.dumps(public_key())}
""")
        admin = unauthenticated()
        browserless = unauthenticated()
        process = None

        def api(path, body=None, *, method=None, client=None, status=200, **extra):
            req = urllib.request.Request(
                base + path, data=json.dumps(body).encode() if body is not None else None, method=method,
                headers={"Content-Type": "application/json", "Origin": base, **extra},
            )
            try:
                res = (client or admin).open(req, timeout=5)
            except urllib.error.HTTPError as error:
                res = error
            with res:
                value = json.load(res)
                assert res.status == status, (path, status, res.status, value)
                return value

        def start():
            nonlocal process
            process = subprocess.Popen(
                [str(binary), "--config", str(config), "serve"],
                env=dict(os.environ, NO_PROXY="127.0.0.1,localhost", no_proxy="127.0.0.1,localhost"),
            )

            def ready():
                if process.poll() is not None:
                    raise RuntimeError("Nexus stopped during startup")
                try:
                    return api("/api/setup", client=browserless)
                except (urllib.error.URLError, ConnectionError):
                    return False

            return wait_for(ready, "hub startup")

        def stop():
            if process and process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=5)

        def login(client=admin, name="smoke-admin", pw=password):
            assert api("/api/auth/login", {"username": name, "password": pw}, client=client)["ok"]

        def hold(id, value=True, **kwargs):
            return api(f"/api/update/holds/{id}", {"hold": value}, method="PUT", **kwargs)

        try:
            assert start()["needs_password"]
            api("/api/setup/password", {
                "code": (data / "setup-code").read_text().strip(),
                "username": "smoke-admin", "password": password,
            })
            assert api("/api/auth/me")["authenticated"]
            for name, suffix in [("Media-Pi", "pi"), ("Media-Pi-Reserve", "pi-2")]:
                api("/api/nodes", {"name": name, "url": f"{fixture_origin}/{suffix}", "token": token})
            for role in ["viewer", "operator"]:
                pw = secrets.token_urlsafe(24)
                assert api("/api/users", {"username": role, "password": pw, "role": role})["user"]["id"]
                client = unauthenticated()
                login(client, role, pw)
                hold("media-pi", client=client, status=403)
            hold("media-pi", client=browserless, status=401)
            hold("media-pi", client=browserless, Authorization=f"Bearer {token}", status=403)
            hold("media-pi", Origin="https://elsewhere.invalid", status=403)
            hold("bad-id", status=404)
            assert hold("media-pi") == {"id": "media-pi", "on_hold": True}

            # Restart before testing the rollout so it uses persisted, not only in-memory, protection.
            assert (data / "update-holds.json").stat().st_mode & 0o777 == 0o600
            stop()
            assert not start()["needs_password"]
            login()
            status = api("/api/update/check", {})
            assert status["available"]
            assert {m["id"]: m["on_hold"] for m in status["machines"]} == {
                "local": False, "media-pi": True, "media-pi-reserve": False,
            }

            # A request from a review opened earlier cannot include a node that is now held.
            assert "hold" in api("/api/update/apply", {"nodes": ["media-pi"]}, status=400)["error"]
            api("/api/update/apply", {"nodes": ["media-pi-reserve"], "version": "1.0.0-alpha.15"}, status=409)
            assert not fixture.waiting.is_set()

            if preview_driver:
                # The driver gets the password over stdin, never through an argument or file.
                subprocess.run(
                    ["node", str(preview_driver), base], input=password + "\n", text=True, check=True,
                )
            result = api("/api/update/apply", {"nodes": ["media-pi", "media-pi-reserve"]})
            assert result["held"] == [{"id": "media-pi", "name": "Media-Pi"}]
            assert fixture.waiting.wait(5)
            hold("media-pi", False, status=409)
            rollout = api("/api/update")["rollout"]
            assert [n["id"] for n in rollout["nodes"]] == ["media-pi-reserve"]
            fixture.finish.set()
            rollout = wait_for(lambda: (r := api("/api/update")["rollout"])["finished"] and r, "fixture rollout")
            assert rollout["nodes"][0]["step"] == "failed"
            assert rollout["held"] == result["held"]
            assert not fixture.dispatches
            assert hold("media-pi", False) == {"id": "media-pi", "on_hold": False}

            stop()
            (data / "update-holds.json").write_text("not JSON")
            start()
            login()
            assert api("/api/update/check", {})["holds_unavailable"]
            api("/api/update/apply", {"nodes": ["media-pi"]}, status=503)
            hold("media-pi", status=503)
            print("Passed: exact scope, roles/origin, persistence, mixed and held-only selection, rollout lock, and fail-closed storage.")
        finally:
            fixture.finish.set()
            stop()
            fixture.shutdown()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=lambda p: Path(p).resolve())
    parser.add_argument("--panel", type=lambda p: Path(p).resolve())
    parser.add_argument("--preview-driver", type=lambda p: Path(p).resolve())
    args = parser.parse_args()
    run(args.binary, args.panel, args.preview_driver)
