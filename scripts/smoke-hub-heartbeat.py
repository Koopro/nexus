#!/usr/bin/env python3
"""Exercise the status transitions of two real, ephemeral Nexus hubs. No real alert destinations."""

import argparse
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


REPO = Path(__file__).resolve().parents[1]
# Use real scheduler delays. Shorten only the interval (to the shortest valid setting).
INTERVAL = 20


def wait_for(check, reason, seconds=35):
    expiry = time.monotonic() + seconds
    while time.monotonic() < expiry:
        try:
            if value := check():
                return value
        except (urllib.error.URLError, TimeoutError, ConnectionError):
            pass
        time.sleep(0.35)
    raise RuntimeError(f"Timed out: {reason}")


def local_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


class Hub:
    def __init__(self, binary, root, name):
        self.binary = binary
        self.name = name
        self.data = root / name
        self.data.mkdir(mode=0o700)
        self.port = local_port()
        self.address = f"http://127.0.0.1:{self.port}"
        self.config = self.data / "nexus.toml"
        self.process = None
        self.client = urllib.request.build_opener(
            urllib.request.ProxyHandler({}), urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar())
        )
        self.config.write_text(f"""
name = "{name}"
listen = "127.0.0.1:{self.port}"
data_dir = {json.dumps(str(self.data))}
agent_token = "{secrets.token_hex(32)}"
[panel]
enabled = true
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
allow_remote = false
""")
        self.config.chmod(0o600)

    def start(self):
        env = dict(os.environ, NO_PROXY="127.0.0.1,localhost", no_proxy="127.0.0.1,localhost")
        self.process = subprocess.Popen(
            [str(self.binary), "--config", str(self.config), "serve"],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=env,
        )

        def ready():
            if self.process.poll() is not None:
                raise RuntimeError(f"{self.name} exited during boot with {self.process.returncode}")
            return "needs_password" in self.api("/api/setup")

        wait_for(ready, f"{self.name} to ready")

    def stop(self):
        if self.process is None or self.process.poll() is not None:
            return
        self.process.terminate()
        try:
            self.process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.process.wait(timeout=5)

    def api(self, path, body=None):
        data = json.dumps(body).encode() if body is not None else None
        req = urllib.request.Request(
            self.address + path, data=data,
            headers={"Origin": self.address, "Content-Type": "application/json"},
        )
        with self.client.open(req, timeout=3) as res:
            return json.load(res)

    def setup(self):
        code = (self.data / "setup-code").read_text().strip()
        self.api("/api/setup/password", {
            "code": code, "username": "smoke-test", "password": secrets.token_urlsafe(32),
        })
        assert self.api("/api/auth/me")["authenticated"]


def run(binary):
    preset = json.loads(subprocess.check_output(
        ["node", "--input-type=module", "-e",
         "import { otherHubMonitor } from './panel/app/utils/hubHeartbeat.ts';"
         "console.log(JSON.stringify(otherHubMonitor('https://primary.nexus.test', 'receiver.nexus.test').check));"],
        cwd=REPO, text=True,
    ))
    assert preset["interval"] == 60 and preset["retries"] == 2

    events = []
    lock = threading.Lock()

    class Webhook(http.server.BaseHTTPRequestHandler):
        def do_POST(self):
            assert self.path == "/fixture"
            incoming = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            with lock:
                events.append(incoming["event"])
            self.send_response(204)
            self.end_headers()

        def log_message(self, *_):
            pass

    def observed():
        with lock:
            return list(events)

    with tempfile.TemporaryDirectory(prefix="nexus-heartbeat-smoke-") as tmp:
        with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Webhook) as hook:
            worker = threading.Thread(target=hook.serve_forever, daemon=True)
            worker.start()
            primary = Hub(binary, Path(tmp), "primary")
            receiver = Hub(binary, Path(tmp), "receiver")
            if receiver.port == primary.port:
                raise RuntimeError("Two fixture ports collided; rerun the smoke test")
            try:
                primary.start()
                primary.setup()
                receiver.start()
                receiver.setup()
                primary_public = urllib.request.build_opener(urllib.request.ProxyHandler({}))
                with primary_public.open(primary.address + "/api/setup", timeout=3) as response:
                    assert json.load(response) == {"needs_password": False}

                webhook = {"name": "local fixture", "type": "webhook",
                           "url": f"http://127.0.0.1:{hook.server_port}/fixture", "default_on": False}
                channel = receiver.api("/api/notifiers", webhook)
                assert receiver.api("/api/notifiers/test", webhook)["ok"]
                assert observed() == ["test"]

                payload = preset | {
                    "name": "Synthetic primary",
                    "url": primary.address + "/api/setup",
                    "interval": INTERVAL,
                    "notifiers": [channel["id"]],
                }
                check = receiver.api("/api/monitors/test", payload)
                assert check["ok"] and not receiver.api("/api/monitors")
                monitor = receiver.api("/api/monitors", payload)
                detail_path = "/api/monitors/" + monitor["id"]

                def detail():
                    return receiver.api(detail_path)

                def sample(count, expected):
                    def arrived():
                        state = detail()
                        beats = state["beats"]
                        if len(beats) < count:
                            return False
                        if state["status"] != expected:
                            raise AssertionError(f'Check {count}: expected {expected}, got {state["status"]}')
                        return len(beats)
                    return wait_for(arrived, f"check {count}: {expected}", INTERVAL + 10)

                count = sample(1, "up")
                print("Independent receiver reached the primary; test notification delivered.", flush=True)
                assert observed() == ["test"]
                primary.stop()
                count = sample(count + 1, "pending")
                assert observed() == ["test"]
                count = sample(count + 1, "pending")
                assert observed() == ["test"]
                count = sample(count + 1, "down")
                wait_for(lambda: observed() == ["test", "down"], "one outage notification", 8)
                count = sample(count + 1, "down")
                assert observed() == ["test", "down"]
                print("Two misses did not notify; the third sent one outage. Further misses did not repeat it.", flush=True)

                primary.start()
                count = sample(count + 1, "up")
                wait_for(lambda: observed() == ["test", "down", "up"], "one recovery notification", 8)
                sample(count + 1, "up")
                assert observed() == ["test", "down", "up"]
                print("Restarting the primary sent exactly one recovery. A further successful check did not repeat it.")
            finally:
                receiver.stop()
                primary.stop()
                hook.shutdown()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=lambda p: Path(p).resolve())
    run(parser.parse_args().binary)
