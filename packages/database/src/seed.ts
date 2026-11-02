import { createDatabase, createPool, createService, databaseErrorCode } from './index.js';

const pool = createPool();
const db = createDatabase(pool);
await createService(db, {
  name: 'Example HTTP endpoint',
  description: 'Remove or replace this explicitly configured test service.',
  url: 'https://example.com',
  intervalSeconds: 60,
  failureThreshold: 3,
  expectedStatus: 200,
  enabled: true,
  logicalServiceId: null,
}).catch((error: unknown) => {
  if (databaseErrorCode(error) !== '23505') throw error;
});
await pool.end();
