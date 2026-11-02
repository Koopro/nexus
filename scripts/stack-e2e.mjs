// Runs the production images against disposable PostgreSQL and fixture services, then removes
// exactly the Compose project it created. It never touches another project, network, or volume.
import { execFileSync, spawnSync } from 'node:child_process';
import { randomBytes } from 'node:crypto';

const runId = randomBytes(4).toString('hex');
const project = `nexus-e2e-${runId}`;
const secret = () => randomBytes(24).toString('hex');
const env = {
  ...process.env,
  POSTGRES_PASSWORD: secret(),
  NEXUS_ADMIN_PASSWORD: secret(),
  NEXUS_BACKUP_REPORT_TOKEN: secret(),
  NEXUS_COLLECTOR_TOKEN: secret(),
  NEXUS_NETWORK_NAME: `${project}-edge`,
  NEXUS_POSTGRES_VOLUME: `${project}-postgres`,
};
const compose = ['compose', '-p', project, '-f', 'compose.yaml', '-f', 'compose.e2e.yaml'];
const docker = (...args) =>
  execFileSync('docker', [...compose, ...args], { env, encoding: 'utf8' }).trim();
const hostPort = (service, port) => docker('port', service, String(port)).split(':').pop();

/** Proves the running stack matches the deployment boundaries the documentation promises. */
function assertBoundaries() {
  const inspect = (service, format) =>
    execFileSync('docker', ['inspect', '--format', format, docker('ps', '-a', '-q', service)], {
      encoding: 'utf8',
    }).trim();
  for (const service of ['api', 'worker', 'web']) {
    const user = inspect(service, '{{.Config.User}}');
    if (user !== 'node') throw new Error(`${service} runs as "${user}", expected node`);
    if (inspect(service, '{{.HostConfig.ReadonlyRootfs}}') !== 'true')
      throw new Error(`${service} root filesystem is writable`);
    if (inspect(service, '{{.HostConfig.Privileged}}') !== 'false')
      throw new Error(`${service} is privileged`);
    if (inspect(service, '{{json .Mounts}}').includes('docker.sock'))
      throw new Error(`${service} mounts the Docker socket`);
  }
  if (inspect('db', '{{json .HostConfig.PortBindings}}') !== '{}')
    throw new Error('PostgreSQL publishes a host port');
  console.log('Deployment boundaries verified.');
}

/** SIGTERM must reach the process and drain work, which needs a real container to prove. */
function assertGracefulStop() {
  for (const service of ['worker', 'api']) {
    const started = Date.now();
    docker('stop', service);
    const code = execFileSync(
      'docker',
      ['inspect', '--format', '{{.State.ExitCode}}', docker('ps', '-a', '-q', service)],
      { encoding: 'utf8' },
    ).trim();
    if (code !== '0') throw new Error(`${service} exited ${code} on SIGTERM`);
    console.log(`${service} stopped cleanly in ${Date.now() - started} ms.`);
  }
  if (!docker('logs', 'worker').includes('worker stopped'))
    throw new Error('worker did not report a drained shutdown');
}

let failed = true;
try {
  docker('up', '-d', '--build', '--wait', '--wait-timeout', '180');
  assertBoundaries();
  const playwright = spawnSync(
    'pnpm',
    ['exec', 'playwright', 'test', '--config', 'playwright.stack.config.ts'],
    {
      stdio: 'inherit',
      shell: process.platform === 'win32',
      env: {
        ...env,
        NEXUS_STACK_URL: `http://127.0.0.1:${hostPort('web', 3000)}`,
        NEXUS_FIXTURE_URL: `http://127.0.0.1:${hostPort('fixtures', 8082)}`,
      },
    },
  );
  if (playwright.status !== 0) throw new Error('Real-stack browser tests failed');
  assertGracefulStop();
  failed = false;
} catch (error) {
  console.error(error instanceof Error ? error.message : error);
  try {
    console.error(docker('logs', '--tail', '40', 'api', 'worker', 'migrate', 'collector', 'web'));
  } catch {
    // The stack may not have started far enough to produce logs.
  }
} finally {
  spawnSync('docker', [...compose, 'down', '-v', '--remove-orphans'], { env, stdio: 'ignore' });
}
process.exit(failed ? 1 : 0);
