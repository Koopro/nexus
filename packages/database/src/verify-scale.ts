// Measures the queries behind the dashboard at the top of expected homelab scale. It seeds synthetic
// rows, so it refuses anything but a local disposable database.
import { randomUUID } from 'node:crypto';
import { Pool } from 'pg';
import {
  applyRetention,
  backupOverview,
  claimBackupNotifications,
  createDatabase,
  createPool,
  getServiceTopology,
  listIncidents,
  listNotifications,
  networkOverview,
  operationsOverview,
} from './index.js';
import { testDatabaseUrl } from './test-database-url.js';

const url = testDatabaseUrl();
if (!url) throw new Error('NEXUS_TEST_DATABASE_URL is required');
const pool = createPool(url);
const db = createDatabase(pool);
// Bulk seeding legitimately outlasts the statement timeout that protects application queries.
const seedPool = new Pool({ connectionString: url });
const run = randomUUID().slice(0, 8);

const SERVICES = 200;
const TARGETS = 250;
const JOBS = 100;
const OBSERVATIONS = 2_000_000;
const INCIDENTS = 50_000;
const NOTIFICATIONS = 100_000;
const BUDGET_MS = 500;
// The overview aggregates every module and polls every 15 seconds.
const OVERVIEW_BUDGET_MS = 1_000;

async function seed() {
  await seedPool.query(
    `INSERT INTO logical_services (slug, name)
     SELECT 'scale-${run}-' || i, 'Scale ' || i FROM generate_series(1, $1) i`,
    [SERVICES],
  );
  await seedPool.query(`
    INSERT INTO service_dependencies (source_service_id, target_service_id)
    SELECT a.id, b.id FROM logical_services a
    JOIN logical_services b ON b.slug = 'scale-${run}-' || (split_part(a.slug, '-', 3)::int + 1)
    WHERE a.slug LIKE 'scale-${run}-%'`);
  await seedPool.query(
    `INSERT INTO services (name, url, last_status, last_checked_at)
     SELECT 'scale-${run}-' || i, 'https://example.test/' || i, 'healthy', now()
     FROM generate_series(1, $1) i`,
    [SERVICES],
  );
  await seedPool.query(
    `INSERT INTO network_targets
       (name, target_type, check_type, host, port, last_status, last_checked_at)
     SELECT 'scale-${run}-' || i, 'tcp_service', 'tcp', '192.168.1.' || (i % 250 + 1), 443,
            'healthy', now()
     FROM generate_series(1, $1) i`,
    [TARGETS],
  );
  await seedPool.query(
    `INSERT INTO network_observations (target_id, status, latency_ms, observed_at)
     SELECT t.id, 'healthy', 5, now() - (i * interval '1 minute')
     FROM network_targets t
     CROSS JOIN generate_series(1, $1) i
     WHERE t.name LIKE 'scale-${run}-%'`,
    [Math.floor(OBSERVATIONS / TARGETS)],
  );
  await seedPool.query(
    `INSERT INTO backup_jobs (slug, name)
     SELECT 'scale-${run}-' || i, 'Scale job ' || i FROM generate_series(1, $1) i`,
    [JOBS],
  );
  await seedPool.query(`
    INSERT INTO backup_attempts
      (job_id, attempt_key, status, started_at, completed_at, latest_event_id, observed_at)
    SELECT j.id, 'run-' || i, 'success', now() - (i * interval '1 day'),
           now() - (i * interval '1 day'), 'event-' || j.id || '-' || i, now()
    FROM backup_jobs j CROSS JOIN generate_series(1, 365) i
    WHERE j.slug LIKE 'scale-${run}-%'`);
  await seedPool.query(
    `INSERT INTO incidents (service_id, state, title, resolved_at, resolved_reason, opened_at)
     SELECT s.id, 'resolved', s.name || ' unavailable', now() - interval '1 hour', 'recovered',
            now() - (i * interval '1 minute')
     FROM generate_series(1, $1) i
     JOIN services s ON s.name = 'scale-${run}-' || (i % ${SERVICES} + 1)`,
    [INCIDENTS],
  );
  await seedPool.query(
    `INSERT INTO incidents (service_id, title, severity)
     SELECT id, name || ' unavailable', 'critical' FROM services
     WHERE name LIKE 'scale-${run}-%' LIMIT 50`,
  );
  await seedPool.query(
    `INSERT INTO backup_notification_outbox
       (service_id, condition_kind, transition_count, event_type, title, message, state, sent_at)
     SELECT s.id, 'scale', i, 'service_failure', 'Scale ' || i, 'synthetic', 'sent', now()
     FROM generate_series(1, $1) i
     JOIN services s ON s.name = 'scale-${run}-' || (i % ${SERVICES} + 1)`,
    [NOTIFICATIONS],
  );
  await seedPool.query('ANALYZE');
}

async function measure(name: string, operation: () => Promise<unknown>, budget = BUDGET_MS) {
  const samples: number[] = [];
  for (let attempt = 0; attempt < 5; attempt += 1) {
    const started = performance.now();
    await operation();
    samples.push(performance.now() - started);
  }
  const worst = Math.max(...samples);
  console.log(`${worst <= budget ? 'ok  ' : 'SLOW'} ${name}: ${Math.round(worst)} ms worst of 5`);
  return worst <= budget;
}

try {
  const started = Date.now();
  await seed();
  console.log(`Seeded in ${Math.round((Date.now() - started) / 1000)} s`);
  const results = [
    await measure('operations overview', () => operationsOverview(db, 180), OVERVIEW_BUDGET_MS),
    await measure('topology', () => getServiceTopology(db, 180)),
    await measure('network overview', () => networkOverview(db)),
    await measure('backup overview', () => backupOverview(db)),
    await measure('open incidents', () => listIncidents(db, { state: 'open', limit: 50 })),
    await measure('resolved incidents page', () =>
      listIncidents(db, { state: 'resolved', limit: 50 }),
    ),
    await measure('notification history', () => listNotifications(db, { limit: 100 })),
    await measure('claim notifications', () => claimBackupNotifications(db, new Date(), 20, true)),
  ];
  const retentionStarted = performance.now();
  const deleted = await applyRetention(db, {
    observationDays: 1,
    incidentDays: 0,
    notificationDays: 0,
    backupHistoryDays: 0,
  });
  console.log(
    `Retention pass removed ${deleted.networkObservations} rows in ${Math.round(performance.now() - retentionStarted)} ms`,
  );
  if (results.includes(false)) process.exitCode = 1;
} finally {
  await seedPool.end();
  await pool.end();
}
