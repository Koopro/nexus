import { createPool } from './index.js';

const expected = [
  'services',
  'health_observations',
  'incidents',
  'audit_records',
  'docker_containers',
  'host_metrics',
  'logical_services',
  'service_resource_mappings',
  'service_dependencies',
  'backup_jobs',
  'backup_attempts',
  'backup_report_events',
  'backup_conditions',
  'backup_condition_events',
  'backup_notification_outbox',
  'network_targets',
  'network_observations',
  'component_status',
];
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
  const column = await pool.query<{ column_name: string }>(
    `SELECT column_name FROM information_schema.columns WHERE table_schema = 'public' AND table_name = 'host_metrics' AND column_name = 'docker_available'`,
  );
  if (!column.rowCount)
    throw new Error('Migration verification failed; Docker availability column is missing');
  const resourceKey = await pool.query<{ column_name: string }>(
    `SELECT column_name FROM information_schema.columns WHERE table_schema = 'public' AND table_name = 'docker_containers' AND column_name = 'resource_key'`,
  );
  if (!resourceKey.rowCount)
    throw new Error('Migration verification failed; Docker resource key is missing');
  const reportIndexes = await pool.query<{ indexname: string }>(
    `SELECT indexname FROM pg_indexes WHERE schemaname = 'public' AND indexname IN ('backup_attempts_job_key_unique', 'backup_notification_transition_unique', 'backup_condition_events_transition_unique')`,
  );
  if (reportIndexes.rowCount !== 3)
    throw new Error(
      'Migration verification failed; backup idempotency or notification index is missing',
    );
  const networkIndexes = await pool.query<{ indexname: string }>(
    `SELECT indexname FROM pg_indexes WHERE schemaname = 'public' AND indexname IN ('network_observations_target_time_idx', 'network_targets_due_idx', 'incidents_one_open_per_network_target', 'network_notification_transition_unique')`,
  );
  if (networkIndexes.rowCount !== 4)
    throw new Error('Migration verification failed; network indexes are missing');
  const claimColumn = await pool.query<{ column_name: string }>(
    `SELECT column_name FROM information_schema.columns WHERE table_schema = 'public' AND table_name = 'network_targets' AND column_name = 'check_started_at'`,
  );
  if (!claimColumn.rowCount)
    throw new Error('Migration verification failed; network probe claim column is missing');
  const ledgerIndexes = await pool.query<{ indexname: string }>(
    `SELECT indexname FROM pg_indexes WHERE schemaname = 'public' AND indexname IN ('incidents_one_open_per_backup_condition', 'incidents_one_open_per_logical_service', 'incidents_one_open_per_component', 'incident_notification_transition_unique')`,
  );
  if (ledgerIndexes.rowCount !== 4)
    throw new Error('Migration verification failed; incident ledger indexes are missing');
  console.log('NEXUS database schema verified');
} finally {
  await pool.end();
}
