import { chmod, rm } from 'node:fs/promises';
import { buildCollectorApp } from './app.js';

const token = process.env.NEXUS_COLLECTOR_TOKEN;
if (!token) throw new Error('NEXUS_COLLECTOR_TOKEN is required');

const app = buildCollectorApp({
  token,
  dockerPath: process.env.NEXUS_DOCKER_SOCKET,
});
const socketPath = process.env.COLLECTOR_SOCKET;
if (socketPath) {
  // A stale socket from an unclean exit would otherwise block the bind.
  await rm(socketPath, { force: true });
  await app.listen({ path: socketPath });
  // Containers connect under another UID. The directory bounds access and the token authenticates.
  await chmod(socketPath, 0o666);
} else {
  const port = Number(process.env.COLLECTOR_PORT ?? 3010);
  await app.listen({ port, host: process.env.COLLECTOR_HOST ?? '127.0.0.1' });
}

let stopping = false;
for (const signal of ['SIGINT', 'SIGTERM'] as const)
  process.on(signal, () => {
    if (stopping) return;
    stopping = true;
    void app.close().then(
      () => process.exit(0),
      () => process.exit(1),
    );
  });
