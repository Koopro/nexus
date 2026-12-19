#!/usr/bin/env python3
"""Exercise the native Nexus packages on two disposable Ubuntu systemd guests."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import http.cookiejar
import http.server
import json
import os
from pathlib import Path
import re
import secrets
import shlex
import shutil
import socket
import subprocess
import tarfile
import tempfile
import threading
import time
import urllib.error
import urllib.request

ARCHIVE = 'nexus-linux-amd64.tar.gz'
PUBLIC_FILES = {'install.sh', 'SHA256SUMS', 'SHA256SUMS.minisig', ARCHIVE, 'nexus-src.tar.gz'}
CONFIG = '/etc/nexus/nexus.toml'
PENDING = '/var/lib/nexus/update-pending.json'
NEXUS = '/usr/local/bin/nexus'


def digest(data):
    return hashlib.sha256(data).hexdigest()


def until(description, check, seconds=100):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        try:
            if value := check():
                return value
        except (OSError, ValueError, urllib.error.URLError, subprocess.TimeoutExpired):
            pass
        time.sleep(0.5)
    raise RuntimeError(f'timed out: {description}')


def free_port():
    with socket.socket() as sock:
        sock.bind(('127.0.0.1', 0))
        return sock.getsockname()[1]


def fixture_key(public_key):
    value = public_key.read_text().splitlines()[1].strip()
    if not re.fullmatch(r'[A-Za-z0-9+/=]+', value):
        raise ValueError('invalid fixture public key')
    return value


class Bundle:
    def __init__(self, path):
        self.path = path
        self.version = (path / 'version').read_text().strip()
        self.revision = (path / 'revision').read_text().strip()
        assert re.fullmatch(r'[A-Za-z0-9.-]+', self.version)
        assert re.fullmatch(r'[0-9a-f]{40}', self.revision)
        with tarfile.open(path / ARCHIVE, 'r:gz') as archive:
            self.binary = digest(archive.extractfile('nexus/nexus').read())
            self.panel = digest(archive.extractfile('nexus/panel/index.html').read())
            self.installer = digest(archive.extractfile('nexus/install.sh').read())
        with (path / ARCHIVE).open('rb') as binary_archive:
            self.archive = hashlib.file_digest(binary_archive, 'sha256').hexdigest()


class FixtureRelease:
    def __init__(self, baseline, candidate):
        self.bundles = {'baseline': baseline, 'candidate': candidate}
        self.hits = []

        class Handler(http.server.BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass

            def do_GET(handler):
                route = handler.path.split('?')[0]
                self.hits.append(route)
                if route == '/latest':
                    assets = [
                        {'name': name, 'size': (candidate.path / name).stat().st_size,
                         'browser_download_url': f'{self.guest_url}/candidate/{name}'}
                        for name in sorted(PUBLIC_FILES)
                    ]
                    out = json.dumps({
                        'tag_name': f'v{candidate.version}', 'html_url': self.guest_url,
                        'body': 'Isolated release smoke fixture', 'draft': False, 'assets': assets,
                    }).encode()
                    handler.send_response(200)
                    handler.send_header('Content-Type', 'application/json')
                    handler.send_header('Content-Length', str(len(out)))
                    handler.end_headers()
                    handler.wfile.write(out)
                    return
                pieces = route.strip('/').split('/')
                if len(pieces) == 2 and pieces[0] in self.bundles and pieces[1] in PUBLIC_FILES:
                    file = self.bundles[pieces[0]].path / pieces[1]
                    handler.send_response(200)
                    handler.send_header('Content-Type', 'application/octet-stream')
                    handler.send_header('Content-Length', str(file.stat().st_size))
                    handler.end_headers()
                    with file.open('rb') as src:
                        shutil.copyfileobj(src, handler.wfile)
                    return
                handler.send_error(404)

        self.server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler)
        self.guest_url = f'http://10.0.2.2:{self.server.server_port}'
        self.worker = threading.Thread(target=self.server.serve_forever, daemon=True)

    def __enter__(self):
        self.worker.start()
        return self

    def __exit__(self, *_):
        self.server.shutdown()
        self.server.server_close()
        self.worker.join()


class Guest:
    def __init__(self, name, image, scratch, evidence, client_key, reserved):
        self.name = name
        self.evidence = evidence
        self.process = None
        self.serial = scratch / f'{name}.serial'
        self.ssh_port, self.http_port = (self.reserve(reserved) for _ in range(2))
        self.url = f'http://127.0.0.1:{self.http_port}'
        self.guest_url = f'http://10.0.2.2:{self.http_port}'
        host_key = scratch / f'{name}.key'
        subprocess.run(['ssh-keygen', '-q', '-t', 'ed25519', '-N', '', '-f', host_key], check=True)
        host_pub = host_key.with_suffix('.key.pub').read_text().strip()
        known_hosts = scratch / f'{name}.known_hosts'
        known_hosts.write_text(f'[127.0.0.1]:{self.ssh_port} {host_pub}\n')
        self.ssh = ['ssh', '-i', str(client_key), '-p', str(self.ssh_port), '-o', 'IdentitiesOnly=yes',
                    '-o', 'BatchMode=yes', '-o', 'ConnectTimeout=3', '-o', 'StrictHostKeyChecking=yes',
                    '-o', f'UserKnownHostsFile={known_hosts}', '-o', 'GlobalKnownHostsFile=/dev/null',
                    '-o', 'LogLevel=ERROR', 'ubuntu@127.0.0.1']
        user_data = scratch / f'{name}.cloud-config'
        indent = lambda source: ''.join('    ' + line + '\n' for line in source.strip().splitlines())
        user_data.write_text(
            '#cloud-config\nusers: [default]\nssh_pwauth: false\ndisable_root: true\n'
            'ssh_deletekeys: true\nssh_genkeytypes: []\nssh_keys:\n  ed25519_private: |\n'
            + indent(host_key.read_text()) + '  ed25519_public: ' + host_pub + '\n'
            + 'ssh_authorized_keys:\n  - ' + client_key.with_suffix('.pub').read_text().strip() + '\n'
        )
        user_data.chmod(0o600)
        meta = scratch / f'{name}.metadata'
        meta.write_text(f'instance-id: nexus-smoke-{name}\nlocal-hostname: nexus-smoke-{name}\n')
        disk = scratch / f'{name}.qcow2'
        seed = scratch / f'{name}.seed'
        subprocess.run(['cloud-localds', seed, user_data, meta], check=True)
        subprocess.run(['qemu-img', 'create', '-q', '-f', 'qcow2', '-F', 'qcow2', '-b', image, disk, '8G'], check=True)
        accel = ['-accel', 'kvm', '-cpu', 'host'] if os.access('/dev/kvm', os.R_OK | os.W_OK) else [
            '-accel', 'tcg,thread=multi', '-cpu', 'max'
        ]
        args = ['qemu-system-x86_64', '-machine', 'q35', *accel, '-smp', '2',
                '-m', '1536', '-display', 'none', '-monitor', 'none', '-no-reboot',
                '-serial', f'file:{self.serial}',
                '-drive', f'file={disk},format=qcow2,if=virtio',
                '-drive', f'file={seed},format=raw,if=virtio,readonly=on',
                '-nic', f'user,model=virtio-net-pci,hostfwd=tcp:127.0.0.1:{self.ssh_port}-:22,'
                        f'hostfwd=tcp:127.0.0.1:{self.http_port}-:8790']
        self.process = subprocess.Popen(args, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
        jar = http.cookiejar.CookieJar()
        self.client = urllib.request.build_opener(urllib.request.ProxyHandler({}), urllib.request.HTTPCookieProcessor(jar))

    @staticmethod
    def reserve(ports):
        port = free_port()
        while port in ports:
            port = free_port()
        ports.add(port)
        return port

    def boot(self):
        def probe():
            if self.process.poll() is not None:
                raise RuntimeError(f'{self.name}: QEMU exited: {self.process.stderr.read().decode(errors="replace")[:2000]}')
            return self.run('test "$(ps -p 1 -o comm=)" = systemd && test -d /run/systemd/system && '
                            'test ! -e /.dockerenv && test ! -e /run/.containerenv', permit_failure=True, timeout=7)
        until(f'{self.name} SSH and native systemd', probe, 270)
        return self.run('cat /etc/machine-id').strip()

    def run(self, cmd, *, permit_failure=False, timeout=100, data=None, name='guest command'):
        proc = subprocess.run([*self.ssh, cmd], input=data, text=True, capture_output=True, timeout=timeout)
        if permit_failure:
            return proc.returncode == 0
        if proc.returncode:
            # Do not log installer output (it may print the setup code) or arguments (fixture token).
            raise RuntimeError(f'{self.name}: {name} failed with status {proc.returncode}')
        return proc.stdout

    def fetch(self, path, *, method='GET', value=None, token=None, expected=200):
        body = json.dumps(value).encode() if value is not None else None
        headers = {'Origin': self.url, 'Content-Type': 'application/json'}
        if token:
            headers['Authorization'] = f'Bearer {token}'
        req = urllib.request.Request(self.url + path, method=method, data=body, headers=headers)
        try:
            res = self.client.open(req, timeout=6)
        except urllib.error.HTTPError as error:
            if error.code == expected:
                return error.read()
            raise
        with res:
            assert res.status == expected, f'{self.name}: expected HTTP {expected} for {path}'
            return res.read()

    def api(self, path, **kwargs):
        return json.loads(self.fetch(path, **kwargs))

    def configure(self, release_url, key):
        current = self.run(f'sudo -n cat {CONFIG}', name='read installer-written config')
        assert '[update]' not in current and '[discovery]' not in current
        # The stock installer creates the host identity and panel role. Only add the documented
        # test trust and endpoint; no production signing key, external rollout, or trust bypass.
        current += (
            f'\n[update]\ncheck = false\nallow_remote = true\npublic_key = "{key}"\n'
            f'url = "{release_url}/latest"\n[discovery]\nenabled = false\n'
        )
        self.run(f'sudo -n tee {CONFIG} >/dev/null && sudo -n systemctl restart nexus', data=current,
                 name='configure fixture release trust')
        return digest(current.encode())

    def break_probation(self, new_version):
        # Wait for the real startup marker after every systemd restart. Never create or edit it.
        controller = f"""import json, pathlib, subprocess, time
path = pathlib.Path({PENDING!r})
for attempt in (1, 2, 3):
    deadline = time.monotonic() + 38
    while time.monotonic() < deadline:
        try:
            marker = json.loads(path.read_text())
        except (OSError, ValueError):
            marker = {{}}
        if marker.get('to') == {new_version!r} and marker.get('attempts') == attempt:
            break
        time.sleep(.25)
    else:
        raise SystemExit(4)
    subprocess.run(['systemctl', 'kill', '--kill-whom=main', '--signal=SIGKILL', 'nexus.service'], check=True)
"""
        self.run('sudo -n python3 -', data=controller, name='interrupt three candidate starts')

    def check_files(self, expected, config_sha):
        assert self.run(f'sha256sum {NEXUS}').split()[0] == expected.binary, f'{self.name}: installed binary mismatch'
        assert self.run(f'sudo -n sha256sum {CONFIG}').split()[0] == config_sha, f'{self.name}: config changed'
        assert self.run('systemctl is-active nexus').strip() == 'active'
        assert self.run('systemctl is-enabled nexus').strip() == 'enabled'

    def close(self):
        if self.process is None or self.process.poll() is not None:
            return
        try:
            journal = self.run('sudo -n journalctl -u nexus --no-pager -o cat -n 100', timeout=10)
            allowed = ('installed Nexus ', 'did not stay up', 'updated from Nexus', 'Main process exited',
                       'Scheduled restart job', 'Failed with result', 'Nexus server control panel and agent')
            lines = [line for line in journal.splitlines() if any(token in line for token in allowed)]
            (self.evidence / f'{self.name}-lifecycle.log').write_text('\n'.join(lines) + '\n')
        except (subprocess.SubprocessError, OSError, RuntimeError):
            pass
        self.process.terminate()
        try:
            self.process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.process.wait()


def exercise(args, workspace, record):
    base, candidate = Bundle(args.baseline), Bundle(args.candidate)
    note = lambda text: (print(text, flush=True), record.append(text))
    note(f'Baseline {base.version} ({base.revision}); candidate {candidate.version} ({candidate.revision}); amd64.')
    assert candidate.version != base.version and candidate.binary != base.binary
    assert candidate.panel != base.panel, 'panel change cannot be observed'
    client_key = workspace / 'client'
    subprocess.run(['ssh-keygen', '-q', '-t', 'ed25519', '-N', '', '-f', client_key], check=True)
    guests = []
    try:
        ports = set()
        guests.append(Guest('hub', args.image, workspace, args.evidence, client_key, ports))
        guests.append(Guest('agent', args.image, workspace, args.evidence, client_key, ports))
        hub, agent = guests
        with ThreadPoolExecutor() as pool, FixtureRelease(base, candidate) as release:
            hub_id, agent_id = list(pool.map(Guest.boot, guests))
            assert hub_id != agent_id and hub_id and agent_id
            note('Two independent Ubuntu guests booted under native systemd.')
            # The stock release installer fetches the published archive + SHA256SUMS from the
            # fixture release URL. Its initial checksum behavior is distinct from self-update trust.
            initial_url = f'{release.guest_url}/baseline'
            hub.run(f'curl -fsS {initial_url}/install.sh -o /tmp/install.sh && '
                    f'sudo -n env NEXUS_RELEASE_URL={initial_url} sh /tmp/install.sh hub',
                    name='stock hub installer')
            assert '/baseline/SHA256SUMS' in release.hits and f'/baseline/{ARCHIVE}' in release.hits
            config_key = fixture_key(args.public_key)
            hub_config = hub.configure(release.guest_url, config_key)
            raw_config = hub.run(f'sudo -n cat {CONFIG}', name='read guest-only hub token')
            hub_token = json.loads(next(line.split('=', 1)[1] for line in raw_config.splitlines()
                                        if line.startswith('agent_token =')))
            assert len(hub_token) >= 32
            until('fresh hub setup available', lambda: hub.api('/api/setup')['needs_password'])
            code = hub.run('sudo -n cat /var/lib/nexus/setup-code', name='read fixture setup code').strip()
            password = secrets.token_urlsafe(34)
            username = 'fixture-admin'
            assert hub.api('/api/setup/password', method='POST',
                           value={'code': code, 'username': username, 'password': password})['ok']
            # Deliberately sign in again through the normal endpoint.
            assert hub.api('/api/auth/login', method='POST', value={'username': username, 'password': password})['ok']
            assert hub.api('/api/auth/me')['user']['role'] == 'admin'
            assert digest(hub.fetch('/')) == base.panel
            assert digest(hub.fetch(f'/dist/{ARCHIVE}')) == base.archive
            note('Fresh stock hub install, first-run setup, normal sign-in and packaged panel verified.')
            agent_token = secrets.token_hex(32)
            agent.run(f'curl -fsS {hub.guest_url}/install.sh -o /tmp/install.sh && '
                      f'sudo -n env NEXUS_FROM={hub.guest_url} NEXUS_AGENT_TOKEN={shlex.quote(agent_token)} '
                      'sh /tmp/install.sh agent', name='stock agent installer from hub')
            agent_config = agent.configure(release.guest_url, config_key)
            # Type=simple only means that systemd executed the daemon. The new
            # listener may not have bound yet, even if systemctl restart succeeded.
            def agent_ready():
                agent.fetch('/api/v1/info', expected=401)
                return agent.api('/api/v1/info', token=agent_token)['version'] == base.version

            until('restarted agent rejects anonymous requests and reports the baseline with its token', agent_ready, 45)
            node = hub.api('/api/nodes', method='POST',
                           value={'name': 'Smoke agent', 'url': agent.guest_url, 'token': agent_token})['id']
            dashboard = {'title': 'fixture layout retained across package transitions', 'widgets': []}
            assert hub.api('/api/dashboard', method='PUT', value=dashboard)['ok']

            def check_state(expected):
                assert hub.api('/api/auth/me')['user']['username'] == username
                assert hub.api('/api/dashboard') == dashboard
                assert any(item['id'] == node for item in hub.api('/api/nodes'))
                assert hub.api('/api/nodes/local/info')['version'] == expected.version
                assert hub.api(f'/api/nodes/{node}/info')['version'] == expected.version
                assert agent.api('/api/v1/info', token=agent_token)['version'] == expected.version
                hub.check_files(expected, hub_config)
                agent.check_files(expected, agent_config)

            check_state(base)
            note('Stock agent installer from hub and authenticated machine registration/proxy verified.')
            time.sleep(10)  # Keep the initial setup restart outside systemd's rate-limit window.

            def rollout():
                updates = hub.api('/api/update/check', method='POST', value={})
                assert updates['available'] and updates['latest']['version'] == candidate.version
                assert len(updates['machines']) == 2 and all(m['can_install'] for m in updates['machines'])
                assert hub.api('/api/update/apply', method='POST', value={})['version'] == candidate.version
                def both_updated():
                    status = hub.api('/api/update')
                    items = status['rollout'] and status['rollout']['nodes']
                    if items and any(m['step'] == 'failed' for m in items):
                        raise RuntimeError(f'signed rollout failed: {[m["message"] for m in items if m["step"] == "failed"]}')
                    return (status['current'] == candidate.version
                            and all(m['version'] == candidate.version for m in status['machines'])
                            and items and [m['id'] for m in items] == [node, 'local']
                            and all(m['step'] == 'done' for m in items))
                until('signed candidate served by both machines', both_updated, 210)

            rollout()
            note('Fixture-signed update installed on the agent first and hub second, both reported the candidate.')
            futures = [pool.submit(g.break_probation, candidate.version) for g in guests]
            for future in futures:
                future.result()

            def rollback_seen():
                views = [hub.api('/api/v1/info', token=hub_token), agent.api('/api/v1/info', token=agent_token)]
                return all(v['version'] == base.version and v['update']['last']
                           and not v['update']['last']['ok']
                           and v['update']['last']['from'] == base.version
                           and v['update']['last']['to'] == candidate.version for v in views)

            until('automatic binary rollback on both systemd guests', rollback_seen, 90)
            # Sessions live in RAM after the graceful update handover. Forced process failures
            # discard them; verify the existing admin can sign in again without redoing setup.
            assert hub.api('/api/setup')['needs_password'] is False
            assert hub.api('/api/auth/login', method='POST', value={'username': username, 'password': password})['ok']
            check_state(base)
            assert digest(hub.fetch('/')) == base.panel
            assert digest(hub.fetch(f'/dist/{ARCHIVE}')) == base.archive
            assert digest(hub.fetch('/install.sh')) == base.installer
            assert base.archive in hub.fetch('/dist/SHA256SUMS').decode()
            for guest in guests:
                assert guest.run('sha256sum /usr/local/bin/nexusctl').split()[0] == base.installer
            note('Three failed candidate starts on each node triggered genuine rollback; baseline binaries, '
                 'active services, existing account, dashboard, node link and config bytes survived.')
            note('Rollback also restored the panel, served archive/checksums, hub installer and both local installers.')
            time.sleep(10)

            rollout()
            def stable():
                views = [hub.api('/api/nodes/local/info'), agent.api('/api/v1/info', token=agent_token)]
                return all(v['version'] == candidate.version and v['update']['last']
                           and v['update']['last']['ok'] and v['update']['last']['to'] == candidate.version for v in views)
            until('both candidate services confirm the probation period', stable, 100)
            check_state(candidate)
            assert digest(hub.fetch('/')) == candidate.panel
            assert digest(hub.fetch(f'/dist/{ARCHIVE}')) == candidate.archive
            assert digest(hub.fetch('/install.sh')) == candidate.installer
            assert candidate.archive in hub.fetch('/dist/SHA256SUMS').decode()
            for guest in guests:
                assert guest.run('sha256sum /usr/local/bin/nexusctl').split()[0] == candidate.installer
            assert '/candidate/SHA256SUMS' in release.hits and '/candidate/SHA256SUMS.minisig' in release.hits
            note('Repeat signed rollout confirmed healthy on both machines after 60 seconds; '
                 'candidate binary, panel, hub distribution, live session and retained data verified.')
    finally:
        for guest in reversed(guests):
            guest.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('image', 'baseline', 'candidate', 'public-key', 'evidence'):
        parser.add_argument(f'--{name}', type=Path, required=True)
    args = parser.parse_args()
    args.image = args.image.resolve(strict=True)
    args.evidence.mkdir(parents=True, exist_ok=True)
    report = []
    try:
        with tempfile.TemporaryDirectory(prefix='nexus-release-smoke-') as workspace:
            exercise(args, Path(workspace), report)
    finally:
        (args.evidence / 'summary.txt').write_text('\n'.join(report) + '\n')


if __name__ == '__main__':
    main()
