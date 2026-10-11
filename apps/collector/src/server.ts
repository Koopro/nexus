import { buildCollectorApp } from './app.js';

const token = process.env.NEXUS_COLLECTOR_TOKEN;
if (!token) throw new Error('NEXUS_COLLECTOR_TOKEN is required');

const app = buildCollectorApp({
  token,
  dockerPath: process.env.NEXUS_DOCKER_SOCKET,
});
const port = Number(process.env.COLLECTOR_PORT ?? 3010);
await app.listen({ port, host: process.env.COLLECTOR_HOST ?? '127.0.0.1' });
