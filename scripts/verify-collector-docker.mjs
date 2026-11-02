// Checks the collector against a real Docker Engine API. The engine runs inside a disposable
// Docker-in-Docker container, so the host's Docker socket and containers are never exposed to it.
import { execFileSync } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { resolve } from 'node:path';

const id = randomBytes(4).toString('hex');
const engine = `nexus-dind-${id}`;
const collector = `nexus-dind-collector-${id}`;
const volume = `nexus-dind-${id}-run`;
const token = randomBytes(24).toString('hex');
const docker = (...args) =>
  execFileSync('docker', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim();
const inner = (...args) => docker('exec', engine, 'docker', ...args);

async function until(check, label, seconds = 120) {
  for (let elapsed = 0; elapsed < seconds; elapsed += 2) {
    try {
      const result = check();
      if (result) return result;
    } catch {
      // Not ready yet.
    }
    await new Promise((done) => setTimeout(done, 2_000));
  }
  throw new Error(`Timed out waiting for ${label}`);
}

function snapshot() {
  const script = `
    const request = require('node:http').request({
      socketPath: '/tmp/collector.sock',
      path: '/v1/snapshot',
      headers: { authorization: 'Bearer ${token}' },
    }, (response) => response.pipe(process.stdout));
    request.end();`;
  return JSON.parse(docker('exec', collector, 'node', '-e', script));
}

function assert(condition, message) {
  if (!condition) throw new Error(message);
  console.log(`ok - ${message}`);
}

let failed = true;
try {
  docker('volume', 'create', volume);
  docker(
    'run',
    '-d',
    '--privileged',
    '--name',
    engine,
    '-e',
    'DOCKER_TLS_CERTDIR=',
    '-v',
    `${volume}:/var/run`,
    'docker:27-dind',
  );
  await until(() => inner('info', '--format', '{{.ServerVersion}}'), 'the disposable engine');
  console.log(`Disposable Docker Engine ${inner('version', '--format', '{{.Server.Version}}')}`);

  inner(
    'run',
    '-d',
    '--name',
    'labelled',
    '--label',
    'com.docker.compose.project=demo',
    '--label',
    'com.docker.compose.service=app',
    '--health-cmd',
    'true',
    '--health-interval',
    '1s',
    'busybox',
    'sleep',
    '600',
  );
  inner('run', '-d', '--name', 'plain', 'busybox', 'sleep', '600');
  inner('run', '--name', 'finished', 'busybox', 'true');
  inner(
    'run',
    '-d',
    '--name',
    'failing',
    '--health-cmd',
    'false',
    '--health-interval',
    '1s',
    '--health-retries',
    '1',
    'busybox',
    'sleep',
    '600',
  );

  docker(
    'run',
    '-d',
    '--name',
    collector,
    '-v',
    `${resolve('dist/collector')}:/collector:ro`,
    '-v',
    `${volume}:/engine:ro`,
    '-e',
    `NEXUS_COLLECTOR_TOKEN=${token}`,
    '-e',
    'COLLECTOR_SOCKET=/tmp/collector.sock',
    '-e',
    'NEXUS_DOCKER_SOCKET=/engine/docker.sock',
    'node:22-bookworm-slim',
    'node',
    '/collector/nexus-collector.mjs',
  );

  const result = await until(() => {
    const current = snapshot();
    const health = (name) =>
      current.docker.containers.find((container) => container.name === name)?.health;
    return health('labelled') === 'healthy' && health('failing') === 'unhealthy' ? current : null;
  }, 'container health to settle');
  const container = (name) => result.docker.containers.find((item) => item.name === name);

  assert(result.docker.available, 'Docker inventory is available');
  assert(result.docker.containers.length === 4, 'all four containers are listed');
  assert(
    container('labelled').resourceKey === 'docker-compose:demo:app',
    'Compose labels produce a stable resource key',
  );
  assert(
    container('plain').resourceKey === `docker-container:${container('plain').containerId}`,
    'an unlabelled container falls back to its ID',
  );
  assert(container('plain').health === null, 'no healthcheck reports null, not healthy');
  assert(container('failing').health === 'unhealthy', 'a failing healthcheck reports unhealthy');
  assert(container('finished').state === 'exited', 'an exited container reports exited');
  assert(Boolean(container('labelled').startedAt), 'start time parses');
  assert(container('labelled').image === 'busybox', 'image is reported');
  assert(result.host.memoryTotalBytes > 0, 'host metrics come from real procfs');
  failed = false;
} catch (error) {
  console.error(error instanceof Error ? error.message : error);
} finally {
  for (const name of [collector, engine]) {
    try {
      docker('rm', '-f', '-v', name);
    } catch {
      // Already gone.
    }
  }
  try {
    docker('volume', 'rm', volume);
  } catch {
    // Already gone.
  }
}
process.exit(failed ? 1 : 0);
