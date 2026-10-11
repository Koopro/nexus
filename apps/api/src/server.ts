import { createDatabase, createPool } from '@nexus/database';
import { buildApp } from './app.js';

const pool = createPool();
const app = buildApp(createDatabase(pool), async () => {
  await pool.query('SELECT 1');
});
const port = Number(process.env.API_PORT ?? 3001);
await app.listen({ port, host: process.env.API_HOST ?? '0.0.0.0' });
for (const signal of ['SIGINT', 'SIGTERM'])
  process.on(signal, () => void app.close().then(() => pool.end()));
