import { createDatabase, createPool } from '@nexus/database';
import { buildApp } from './app.js';
import { loadApiConfig } from './config.js';

const config = loadApiConfig();
const pool = createPool();
const app = buildApp(createDatabase(pool), async () => {
  await pool.query('SELECT 1');
});
pool.on('error', (error) => app.log.warn({ err: error }, 'idle database connection failed'));
await app.listen({ port: config.port, host: process.env.API_HOST ?? '0.0.0.0' });

let stopping = false;
for (const signal of ['SIGINT', 'SIGTERM'])
  process.on(signal, () => {
    if (stopping) return;
    stopping = true;
    void app
      .close()
      .then(() => pool.end())
      .then(
        () => process.exit(0),
        () => process.exit(1),
      );
  });
