import { mkdtemp, mkdir, readFile, rm, copyFile, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Client } from 'pg';
import { drizzle } from 'drizzle-orm/node-postgres';
import { migrate } from 'drizzle-orm/node-postgres/migrator';
import { createDatabase, createPool } from './index.js';
import { eq } from 'drizzle-orm';
import * as schema from './schema.js';

const runId = process.env.NEXUS_M3A1_RUN_ID;
const databaseUrl = process.env.DATABASE_URL;
if (!runId || !/^[a-f0-9]{8}$/.test(runId))
  throw new Error('NEXUS_M3A1_RUN_ID must be an eight-character lowercase hex identifier');
if (!databaseUrl) throw new Error('DATABASE_URL is required');
const mode = process.argv[2];
if (mode !== 'prepare' && mode !== 'verify' && mode !== 'verify-restored')
  throw new Error('Specify exactly one mode: prepare, verify, or verify-restored');
const parsedUrl = new URL(databaseUrl);
if (
  !['localhost', '127.0.0.1', '[::1]'].includes(parsedUrl.hostname) ||
  parsedUrl.pathname !==
    `/${mode === 'verify-restored' ? 'nexus_m3a_restore' : 'nexus_m3a_test'}_${runId}`
)
  throw new Error(
    'DATABASE_URL must target the named local disposable M3A1 test or restore database',
  );

const serviceName = `m3a1-synthetic-service-${runId}`;
const logicalSlug = `m3a1-synthetic-logical-${runId}`;
const dependentSlug = `m3a1-synthetic-dependent-${runId}`;
const backupSlug = `m3a1-synthetic-backup-${runId}`;
const targetName = `m3a1-synthetic-network-${runId}`;
const containerId = `m3a1-synthetic-container-${runId}`;
const migrationDirectory = fileURLToPath(new URL('../drizzle', import.meta.url));

if (mode === 'prepare') await prepare();
else await verify();

async function prepare() {
  const client = new Client({ connectionString: databaseUrl });
  const baselineDirectory = await mkdtemp(join(tmpdir(), 'nexus-m3a1-baseline-'));
  try {
    await client.connect();
    const existingSchema = await client.query<{ services: string | null }>(
      "SELECT to_regclass('public.services')::text AS services",
    );
    if (existingSchema.rows[0]?.services)
      throw new Error('Disposable database is not empty; refusing to seed a second time');

    const journalPath = join(migrationDirectory, 'meta', '_journal.json');
    const journal = JSON.parse(await readFile(journalPath, 'utf8')) as {
      entries: Array<{ idx: number; tag: string }>;
      [key: string]: unknown;
    };
    const baselineEntries = journal.entries.filter((entry) => entry.idx <= 5);
    if (baselineEntries.length !== 6)
      throw new Error('Expected the six historical migrations 0000 through 0005');
    await mkdir(join(baselineDirectory, 'meta'), { recursive: true });
    for (const entry of baselineEntries)
      await copyFile(
        join(migrationDirectory, `${entry.tag}.sql`),
        join(baselineDirectory, `${entry.tag}.sql`),
      );
    await writeFile(
      join(baselineDirectory, 'meta', '_journal.json'),
      JSON.stringify({ ...journal, entries: baselineEntries }),
    );
    await migrate(drizzle(client), { migrationsFolder: baselineDirectory });

    await client.query('BEGIN');
    try {
      const service = await client.query<{ id: number }>(
        'INSERT INTO services (name, url) VALUES ($1, $2) RETURNING id',
        [serviceName, 'https://m3a1.invalid/health'],
      );
      const serviceId = service.rows[0]!.id;
      await client.query(
        `INSERT INTO health_observations (service_id, status, status_code, latency_ms)
         VALUES ($1, 'healthy', 200, 12)`,
        [serviceId],
      );
      await client.query(
        `INSERT INTO incidents (service_id, state, resolved_at)
         VALUES ($1, 'resolved', now())`,
        [serviceId],
      );
      await client.query(
        `INSERT INTO audit_records (action, actor, resource_type, resource_id)
         VALUES ('synthetic_migration_fixture', 'm3a1-test', 'service', $1)`,
        [String(serviceId)],
      );

      await client.query(
        `INSERT INTO docker_containers
           (container_id, resource_key, name, image, state, status)
         VALUES ($1, $2, 'm3a1-synthetic-container', 'example.invalid/test:fake', 'exited', 'Exited')`,
        [containerId, `docker-container:${containerId}`],
      );
      await client.query(
        `INSERT INTO host_metrics
           (cpu_percent, memory_total_bytes, memory_available_bytes, disk_total_bytes,
            disk_available_bytes, uptime_seconds, network_rx_bytes, network_tx_bytes, observed_at)
         VALUES (10, 4096, 2048, 8192, 4096, 3600, 100, 200, now())`,
      );

      const logical = await client.query<{ id: number }>(
        'INSERT INTO logical_services (slug, name) VALUES ($1, $1) RETURNING id',
        [logicalSlug],
      );
      const logicalId = logical.rows[0]!.id;
      const dependent = await client.query<{ id: number }>(
        'INSERT INTO logical_services (slug, name) VALUES ($1, $1) RETURNING id',
        [dependentSlug],
      );
      await client.query(
        `INSERT INTO service_resource_mappings
           (logical_service_id, resource_type, resource_key)
         VALUES ($1, 'docker_container', $2)`,
        [logicalId, `docker-container:${containerId}`],
      );
      await client.query(
        `INSERT INTO service_dependencies (source_service_id, target_service_id)
         VALUES ($1, $2)`,
        [logicalId, dependent.rows[0]!.id],
      );

      const job = await client.query<{ id: number }>(
        'INSERT INTO backup_jobs (slug, name, logical_service_id) VALUES ($1, $1, $2) RETURNING id',
        [backupSlug, logicalId],
      );
      const jobId = job.rows[0]!.id;
      await client.query(
        `INSERT INTO backup_attempts
           (job_id, attempt_key, status, started_at, completed_at, latest_event_id, observed_at)
         VALUES ($1, 'synthetic-attempt', 'success', now(), now(), $2, now())`,
        [jobId, `synthetic-event-${runId}`],
      );
      await client.query(
        `INSERT INTO backup_report_events (event_id, job_id, attempt_key, fingerprint)
         VALUES ($1, $2, 'synthetic-attempt', 'synthetic-fingerprint')`,
        [`synthetic-event-${runId}`, jobId],
      );
      await client.query(
        `INSERT INTO backup_conditions (job_id, kind, active, transition_count)
         VALUES ($1, 'failure', false, 1)`,
        [jobId],
      );
      await client.query(
        `INSERT INTO backup_condition_events
           (job_id, kind, transition, transition_count, occurred_at)
         VALUES ($1, 'failure', 'resolved', 1, now())`,
        [jobId],
      );
      await client.query(
        `INSERT INTO backup_notification_outbox
           (job_id, condition_kind, transition_count, event_type, title, message)
         VALUES ($1, 'failure', 1, 'failure', 'synthetic', 'synthetic migration fixture')`,
        [jobId],
      );

      const target = await client.query<{ id: number }>(
        `INSERT INTO network_targets
           (name, target_type, check_type, host, port, enabled, logical_service_id)
         VALUES ($1, 'network_device', 'tcp', '192.0.2.1', 443, false, $2)
         RETURNING id`,
        [targetName, logicalId],
      );
      const targetId = target.rows[0]!.id;
      await client.query(
        `INSERT INTO network_observations (target_id, status, latency_ms, observed_at)
         VALUES ($1, 'healthy', 1, now())`,
        [targetId],
      );
      await client.query(
        `INSERT INTO incidents (network_target_id, state, resolved_at, resolved_reason)
         VALUES ($1, 'resolved', now(), 'synthetic migration fixture')`,
        [targetId],
      );
      await client.query(
        `INSERT INTO backup_notification_outbox
           (network_target_id, condition_kind, transition_count, event_type, title, message)
         VALUES ($1, 'connectivity', 1, 'network_failure', 'synthetic', 'synthetic migration fixture')`,
        [targetId],
      );
      const openNetworkIncident = await client.query<{ id: number }>(
        `INSERT INTO incidents (network_target_id, state) VALUES ($1, 'open') RETURNING id`,
        [targetId],
      );
      await client.query(
        `INSERT INTO backup_notification_outbox
           (network_target_id, condition_kind, transition_count, event_type, title, message)
         VALUES ($1, $2, 1, 'network_recovered', 'synthetic', 'linked incident fixture')`,
        [targetId, `incident-${openNetworkIncident.rows[0]!.id}`],
      );
      await client.query(
        `INSERT INTO backup_conditions (job_id, kind, active, transition_count, opened_at)
         VALUES ($1, 'overdue', true, 1, now())`,
        [jobId],
      );
      await client.query('COMMIT');
    } catch (error) {
      await client.query('ROLLBACK');
      throw error;
    }
    console.log(`Prepared synthetic records on migration baseline 0000-0005 for ${runId}`);
  } finally {
    await client.end();
    await rm(baselineDirectory, { recursive: true, force: true });
  }
}

async function verify() {
  const pool = createPool();
  const db = createDatabase(pool);
  try {
    const service = await db.query.services.findFirst({
      where: eq(schema.services.name, serviceName),
    });
    if (!service) throw new Error('Application ORM could not read the synthetic service');

    const checks = await pool.query<{ name: string; count: number }>(
      `SELECT 'health_history' AS name, count(*)::int AS count
         FROM health_observations WHERE service_id = $1
       UNION ALL SELECT 'service_incident', count(*)::int
         FROM incidents WHERE service_id = $1
       UNION ALL SELECT 'audit_record', count(*)::int
         FROM audit_records WHERE resource_id = $1::text
       UNION ALL SELECT 'container_backfill', count(*)::int
         FROM docker_containers
         WHERE container_id = $2 AND resource_key = $3
       UNION ALL SELECT 'host_metric', count(*)::int
         FROM host_metrics
       UNION ALL SELECT 'logical_services', count(*)::int
         FROM logical_services WHERE slug IN ($4, $5)
       UNION ALL SELECT 'resource_mapping', count(*)::int
         FROM service_resource_mappings
         WHERE resource_key = $3
       UNION ALL SELECT 'service_dependency', count(*)::int
         FROM service_dependencies d
         JOIN logical_services s ON s.id = d.source_service_id
         WHERE s.slug = $4
       UNION ALL SELECT 'backup_attempt', count(*)::int
         FROM backup_attempts a JOIN backup_jobs j ON j.id = a.job_id
         WHERE j.slug = $6 AND a.attempt_key = 'synthetic-attempt'
       UNION ALL SELECT 'backup_report_event', count(*)::int
         FROM backup_report_events e JOIN backup_jobs j ON j.id = e.job_id
         WHERE j.slug = $6 AND e.event_id = $7
       UNION ALL SELECT 'backup_condition', count(*)::int
         FROM backup_conditions c JOIN backup_jobs j ON j.id = c.job_id
         WHERE j.slug = $6 AND c.kind = 'failure'
       UNION ALL SELECT 'backup_condition_event', count(*)::int
         FROM backup_condition_events e JOIN backup_jobs j ON j.id = e.job_id
         WHERE j.slug = $6 AND e.kind = 'failure'
       UNION ALL SELECT 'backup_outbox', count(*)::int
         FROM backup_notification_outbox o JOIN backup_jobs j ON j.id = o.job_id
         WHERE j.slug = $6 AND o.event_type = 'failure'
       UNION ALL SELECT 'network_observation', count(*)::int
         FROM network_observations o JOIN network_targets t ON t.id = o.target_id
         WHERE t.name = $8
       UNION ALL SELECT 'network_incident', count(*)::int
         FROM incidents i JOIN network_targets t ON t.id = i.network_target_id
         WHERE t.name = $8 AND i.resolved_reason = 'synthetic migration fixture'
       UNION ALL SELECT 'network_outbox', count(*)::int
         FROM backup_notification_outbox o JOIN network_targets t ON t.id = o.network_target_id
         WHERE t.name = $8 AND o.event_type = 'network_failure'
       UNION ALL SELECT 'outbox_incident_link', count(*)::int
         FROM backup_notification_outbox o JOIN incidents i ON i.id = o.incident_id
         JOIN network_targets t ON t.id = i.network_target_id
         WHERE t.name = $8 AND o.event_type = 'network_recovered'
       UNION ALL SELECT 'incident_title_backfill', count(*)::int
         FROM incidents i WHERE i.state = 'open' AND i.title = $8 || ' unreachable'
       UNION ALL SELECT 'resolved_reason_backfill', count(*)::int
         FROM incidents WHERE service_id = $1 AND resolved_reason = 'recovered'
       UNION ALL SELECT 'backup_condition_ledger', count(*)::int
         FROM incidents i JOIN backup_jobs j ON j.id = i.backup_job_id
         WHERE j.slug = $6 AND i.condition_kind = 'overdue' AND i.state = 'open'
           AND i.severity = 'warning'`,
      [
        service.id,
        containerId,
        `docker-container:${containerId}`,
        logicalSlug,
        dependentSlug,
        backupSlug,
        `synthetic-event-${runId}`,
        targetName,
      ],
    );
    const failed = checks.rows.filter(
      (row) => row.count !== (row.name === 'logical_services' ? 2 : 1),
    );
    if (failed.length)
      throw new Error(
        `Migration preservation checks failed: ${failed.map((row) => row.name).join(', ')}`,
      );

    const indexes = await pool.query<{ indexname: string }>(
      `SELECT indexname FROM pg_indexes
       WHERE schemaname = 'public' AND indexname = ANY($1)`,
      [
        [
          'incidents_one_open_per_service',
          'incidents_one_open_per_network_target',
          'docker_containers_resource_key_idx',
          'service_resource_mapping_unique',
          'service_dependencies_pair_unique',
          'backup_attempts_job_key_unique',
          'backup_notification_transition_unique',
          'service_notification_transition_unique',
          'network_observations_target_time_idx',
          'network_notification_transition_unique',
          'incidents_one_open_per_backup_condition',
          'incident_notification_transition_unique',
        ],
      ],
    );
    if (indexes.rowCount !== 12)
      throw new Error(
        'Migration verification failed; an expected uniqueness or lookup index is missing',
      );

    const foreignKeys = await pool.query<{ exists: boolean }>(
      `SELECT
         EXISTS (SELECT 1 FROM pg_constraint WHERE conrelid = 'public.health_observations'::regclass AND contype = 'f')
         AND EXISTS (SELECT 1 FROM pg_constraint WHERE conrelid = 'public.backup_notification_outbox'::regclass AND contype = 'f')
         AND EXISTS (SELECT 1 FROM pg_constraint WHERE conrelid = 'public.network_observations'::regclass AND contype = 'f')
         AS exists`,
    );
    if (!foreignKeys.rows[0]?.exists)
      throw new Error('Migration verification failed; expected foreign keys are missing');

    await pool.query(
      `INSERT INTO backup_notification_outbox
         (service_id, condition_kind, transition_count, event_type, title, message)
       SELECT id, 'failure', 99, 'service_failure', 'synthetic', 'post-migration compatibility'
       FROM services WHERE name = $1
       ON CONFLICT DO NOTHING`,
      [serviceName],
    );
    const serviceNotification = await pool.query<{ count: number }>(
      `SELECT count(*)::int AS count
       FROM backup_notification_outbox o
       JOIN services s ON s.id = o.service_id
       WHERE s.name = $1 AND o.condition_kind = 'failure'
         AND o.transition_count = 99 AND o.event_type = 'service_failure'`,
      [serviceName],
    );
    if (serviceNotification.rows[0]?.count !== 1)
      throw new Error('Could not persist an application service notification after migration');

    console.log(
      `Migration preservation verified: ${checks.rows.length} synthetic record relationships, 12 indexes, foreign keys, and application ORM reads for ${runId}`,
    );
  } finally {
    await pool.end();
  }
}
