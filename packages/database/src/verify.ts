import { createPool } from './index.js';

const expected = ['services', 'health_observations', 'incidents', 'audit_records'];
const pool = createPool();
try {
  const result = await pool.query<{ table_name: string }>(
    `SELECT table_name FROM information_schema.tables WHERE table_schema = 'public' AND table_name = ANY($1)`,
    [expected],
  );
  const actual = new Set(result.rows.map((row) => row.table_name));
  const missing = expected.filter((table) => !actual.has(table));
  if (missing.length)
    throw new Error(`Migration verification failed; missing tables: ${missing.join(', ')}`);
  const index = await pool.query<{ indexname: string }>(
    `SELECT indexname FROM pg_indexes WHERE schemaname = 'public' AND indexname = 'incidents_one_open_per_service'`,
  );
  if (!index.rowCount)
    throw new Error('Migration verification failed; incident uniqueness index is missing');
  console.log('NEXUS database schema verified');
} finally {
  await pool.end();
}
