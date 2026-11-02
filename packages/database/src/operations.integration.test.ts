import { afterAll, afterEach, describe, expect, it } from 'vitest';
import { randomUUID } from 'node:crypto';
import { getTableConfig, type PgTable } from 'drizzle-orm/pg-core';
import { eq, inArray, sql } from 'drizzle-orm';
import { Pool } from 'pg';
import type { BackupReportInput, NetworkTargetInput } from '@nexus/contracts';
import {
  acknowledgeIncident,
  applyRetention,
  backupOverview,
  claimBackupNotifications,
  completeBackupNotification,
  COMPONENT_FAILURE_THRESHOLD,
  createBackupJob,
  createDatabase,
  createLogicalService,
  createNetworkTarget,
  createService,
  createServiceDependency,
  createServiceResourceMapping,
  deleteNetworkTarget,
  deleteService,
  evaluateBackupJobs,
  getIncident,
  ingestBackupReport,
  listComponentHealth,
  listIncidents,
  listNotifications,
  notificationSummary,
  operationsOverview,
  reconcileLogicalServiceIncidents,
  recordComponentResult,
  recordNetworkObservation,
  recordObservation,
  resolveIncident,
  saveInfrastructureSnapshot,
  updateService,
} from './index.js';
import * as schema from './schema.js';
import { describeWithDatabase, testDatabaseUrl } from './test-database.js';

const databaseUrl = testDatabaseUrl();

describeWithDatabase('operations PostgreSQL integration', () => {
  const pool = new Pool({ connectionString: databaseUrl });
  const db = createDatabase(pool);
  const suffix = randomUUID().slice(0, 8);
  const created = {
    services: [] as number[],
    logical: [] as number[],
    jobs: [] as number[],
    targets: [] as number[],
    components: [] as string[],
    containers: [] as string[],
  };

  afterEach(async () => {
    if (created.services.length)
      await db.delete(schema.services).where(inArray(schema.services.id, created.services));
    if (created.jobs.length)
      await db.delete(schema.backupJobs).where(inArray(schema.backupJobs.id, created.jobs));
    if (created.targets.length)
      await db
        .delete(schema.networkTargets)
        .where(inArray(schema.networkTargets.id, created.targets));
    if (created.logical.length)
      await db
        .delete(schema.logicalServices)
        .where(inArray(schema.logicalServices.id, created.logical));
    if (created.components.length) {
      await db
        .delete(schema.incidents)
        .where(inArray(schema.incidents.component, created.components));
      await db
        .delete(schema.componentStatus)
        .where(inArray(schema.componentStatus.component, created.components));
    }
    if (created.containers.length)
      await db
        .delete(schema.dockerContainers)
        .where(inArray(schema.dockerContainers.containerId, created.containers));
    await db.delete(schema.hostMetrics).where(eq(schema.hostMetrics.hostname, 'test-host'));
    for (const list of Object.values(created)) list.length = 0;
    await db
      .delete(schema.backupNotificationOutbox)
      .where(sql`${schema.backupNotificationOutbox.title} LIKE ${`%${suffix}%`}`);
  });

  afterAll(async () => {
    await pool.end();
  });

  async function addService(name: string, failureThreshold = 1) {
    const service = await createService(db, {
      name: `${name}-${suffix}-${randomUUID().slice(0, 4)}`,
      description: '',
      url: 'https://example.test/health',
      intervalSeconds: 60,
      failureThreshold,
      expectedStatus: 200,
      enabled: true,
      logicalServiceId: null,
    });
    created.services.push(service!.id);
    return service!;
  }

  async function addLogical(name: string) {
    const service = await createLogicalService(db, {
      slug: `${name}-${suffix}-${randomUUID().slice(0, 4)}`,
      name: `${name} ${suffix}`,
      description: '',
      category: null,
      tags: [],
      environment: null,
      endpoint: null,
      enabled: true,
    });
    created.logical.push(service!.id);
    return service!;
  }

  async function addJob(name: string) {
    const job = await createBackupJob(db, {
      slug: `${name}-${suffix}-${randomUUID().slice(0, 4)}`,
      name: `${name} ${suffix}`,
      description: '',
      logicalServiceId: null,
      expectedIntervalSeconds: null,
      gracePeriodSeconds: 0,
      runningTimeoutSeconds: null,
      staleAfterSeconds: 86_400,
      enabled: true,
    });
    created.jobs.push(job!.id);
    return job!;
  }

  const report = (
    attempt: string,
    status: BackupReportInput['status'],
    startedAt: string,
    eventAt: string,
  ): BackupReportInput => ({
    eventId: `${suffix}-${attempt}-${status}-${randomUUID().slice(0, 6)}`,
    attemptKey: `${suffix}-${attempt}`,
    status,
    startedAt,
    eventAt,
    ...(status === 'running' ? {} : { completedAt: eventAt }),
  });

  it('matches schema.ts to the migrated database', async () => {
    const tables = Object.values(schema).filter(
      (value) => typeof value === 'object' && value !== null && 'getSQL' in value,
    ) as PgTable[];
    expect(tables.length).toBeGreaterThanOrEqual(18);
    for (const table of tables) {
      const config = getTableConfig(table);
      const columns = await pool.query<{ column_name: string }>(
        `SELECT column_name FROM information_schema.columns
         WHERE table_schema = 'public' AND table_name = $1`,
        [config.name],
      );
      expect(columns.rows.map((row) => row.column_name).sort(), config.name).toEqual(
        config.columns.map((column) => column.name).sort(),
      );
      const indexes = await pool.query<{ indexname: string }>(
        `SELECT indexname FROM pg_indexes WHERE schemaname = 'public' AND tablename = $1`,
        [config.name],
      );
      const present = indexes.rows.map((row) => row.indexname);
      for (const index of config.indexes) expect(present, config.name).toContain(index.config.name);
    }
  });

  it('moves a service incident through acknowledgement, recovery, and history', async () => {
    const service = await addService('lifecycle');
    await recordObservation(db, service.id, {
      status: 'unhealthy',
      errorMessage: 'Request failed',
    });
    const { data } = await listIncidents(db, { state: 'open', limit: 200 });
    const incident = data.find((item) => item.subject.id === service.id)!;
    expect(incident).toMatchObject({
      severity: 'critical',
      title: `${service.name} unavailable`,
      subject: { type: 'service', name: service.name },
    });
    expect(incident.notifications.map((item) => item.eventType)).toEqual(['service_failure']);

    await acknowledgeIncident(db, incident.id, 'operator', 'looking');
    await recordObservation(db, service.id, { status: 'healthy', statusCode: 200 });
    const resolved = await getIncident(db, incident.id);
    expect(resolved).toMatchObject({
      state: 'resolved',
      resolvedReason: 'recovered',
      acknowledgedBy: 'operator',
    });
    expect(resolved!.notifications.map((item) => item.eventType)).toEqual([
      'service_failure',
      'service_recovered',
    ]);
    expect(await acknowledgeIncident(db, incident.id, 'operator')).toBeUndefined();
  });

  it('lets an operator resolve an incident and the monitor reopen a persisting fault', async () => {
    const service = await addService('operator');
    await recordObservation(db, service.id, { status: 'unhealthy' });
    const first = (await listIncidents(db, { state: 'open', limit: 200 })).data.find(
      (item) => item.subject.id === service.id,
    )!;
    await resolveIncident(db, first.id, 'operator', 'known');
    expect(await getIncident(db, first.id)).toMatchObject({
      state: 'resolved',
      resolvedReason: 'operator',
      resolvedBy: 'operator',
    });
    await recordObservation(db, service.id, { status: 'unhealthy' });
    const second = (await listIncidents(db, { state: 'open', limit: 200 })).data.find(
      (item) => item.subject.id === service.id,
    )!;
    expect(second.id).not.toBe(first.id);
  });

  it('resolves as monitoring_disabled, never as recovered, when a service is disabled', async () => {
    const service = await addService('disabled');
    await recordObservation(db, service.id, { status: 'unhealthy' });
    await updateService(db, service.id, { enabled: false });
    const history = await listIncidents(db, { state: 'resolved', limit: 200 });
    expect(history.data.find((item) => item.subject.id === service.id)).toMatchObject({
      resolvedReason: 'monitoring_disabled',
    });
    const late = await recordObservation(db, service.id, { status: 'unhealthy' });
    expect(late.event).toBeUndefined();
  });

  it('ignores results for checks removed while in flight', async () => {
    const service = await addService('removed');
    await deleteService(db, service.id);
    await expect(recordObservation(db, service.id, { status: 'healthy' })).resolves.toMatchObject({
      event: undefined,
    });
    const input: NetworkTargetInput = {
      name: `removed ${suffix}`,
      targetType: 'host',
      checkType: 'tcp',
      host: '192.168.1.10',
      url: null,
      port: 443,
      resolver: null,
      expectedStatus: null,
      description: '',
      tags: [],
      location: null,
      logicalServiceId: null,
      parentTargetId: null,
      enabled: true,
      intervalSeconds: 60,
      timeoutMs: 1000,
      staleAfterSeconds: 180,
      failureThreshold: 1,
      recoveryThreshold: 1,
    };
    const target = await createNetworkTarget(db, input);
    await deleteNetworkTarget(db, target!.id);
    await expect(
      recordNetworkObservation(db, target!.id, {
        status: 'unreachable',
        latencyMs: 1,
        statusCode: null,
        errorCode: 'PROBE_FAILED',
      }),
    ).resolves.toMatchObject({ skipped: true });
  });

  it('raises backup conditions as incidents and keeps failure open through a new run', async () => {
    const job = await addJob('ledger');
    const start = '2026-11-02T08:00:00.000Z';
    await ingestBackupReport(
      db,
      job.slug,
      report('one', 'failure', start, '2026-11-02T08:05:00.000Z'),
    );
    const open = () =>
      listIncidents(db, { state: 'open', limit: 200 }).then(({ data }) =>
        data.filter((item) => item.subject.id === job.id && item.subject.type === 'backup_job'),
      );
    expect(await open()).toMatchObject([
      { severity: 'critical', conditionKind: 'failure', title: `${job.name} backup failed` },
    ]);

    await ingestBackupReport(
      db,
      job.slug,
      report('two', 'running', '2026-11-02T09:00:00.000Z', '2026-11-02T09:00:00.000Z'),
    );
    expect(await open()).toHaveLength(1);
    const notices = await db.query.backupNotificationOutbox.findMany({
      where: eq(schema.backupNotificationOutbox.jobId, job.id),
    });
    expect(notices.map((notice) => notice.eventType)).toEqual(['failure']);

    await ingestBackupReport(
      db,
      job.slug,
      report('two', 'success', '2026-11-02T09:00:00.000Z', '2026-11-02T09:10:00.000Z'),
    );
    expect(await open()).toHaveLength(0);
    const recovered = await db.query.backupNotificationOutbox.findMany({
      where: eq(schema.backupNotificationOutbox.jobId, job.id),
    });
    expect(recovered.map((notice) => notice.eventType).sort()).toEqual(['failure', 'recovered']);
  });

  it('ends a running attempt on a terminal report with an identical timestamp', async () => {
    const job = await addJob('quick');
    const at = '2026-11-02T08:00:00.000Z';
    await ingestBackupReport(db, job.slug, report('fast', 'running', at, at));
    await ingestBackupReport(db, job.slug, report('fast', 'success', at, at));
    const [overview] = (await backupOverview(db, new Date(at))).filter(
      (item) => item.id === job.id,
    );
    expect(overview!.latestAttempt?.status).toBe('success');
  });

  it('evaluates remaining jobs and overview queries for many jobs', async () => {
    const jobs = await Promise.all([addJob('many-a'), addJob('many-b')]);
    await evaluateBackupJobs(db);
    const ids = (await backupOverview(db)).map((job) => job.id);
    for (const job of jobs) expect(ids).toContain(job.id);
  });

  it('fails exhausted notification rows left behind by a crash', async () => {
    const job = await addJob('crash');
    const [row] = await db
      .insert(schema.backupNotificationOutbox)
      .values({
        jobId: job.id,
        conditionKind: 'failure',
        transitionCount: 1,
        eventType: 'failure',
        title: `stranded ${suffix}`,
        message: 'synthetic',
        state: 'retrying',
        attempts: 5,
        nextAttemptAt: new Date('2026-11-02T00:00:00.000Z'),
      })
      .returning();
    await claimBackupNotifications(db, new Date('2026-11-02T01:00:00.000Z'), 1, true);
    const [after] = await db
      .select()
      .from(schema.backupNotificationOutbox)
      .where(eq(schema.backupNotificationOutbox.id, row!.id));
    expect(after!.state).toBe('failed');
  });

  it('reports outbox history across all subjects with paging', async () => {
    const service = await addService('history');
    await recordObservation(db, service.id, { status: 'unhealthy' });
    const [notice] = await db.query.backupNotificationOutbox
      .findMany({ where: eq(schema.backupNotificationOutbox.serviceId, service.id) })
      .then((rows) => rows);
    await completeBackupNotification(db, notice!.id, { state: 'sent' });
    expect((await notificationSummary(db)).sent).toBeGreaterThanOrEqual(1);
    const page = await listNotifications(db, { limit: 1 });
    expect(page.records).toHaveLength(1);
    expect(page.records[0]).not.toHaveProperty('message');
  });

  it('opens one component incident after repeated failures and recovers it', async () => {
    const component = `test-${suffix}`;
    created.components.push(component);
    for (let attempt = 1; attempt < COMPONENT_FAILURE_THRESHOLD; attempt += 1)
      await recordComponentResult(db, component, { status: 'failing', error: 'TIMEOUT' });
    const quiet = await listIncidents(db, { state: 'open', limit: 200 });
    expect(quiet.data.filter((item) => item.subject.name === component)).toHaveLength(0);

    await recordComponentResult(db, component, { status: 'failing', error: 'TIMEOUT' });
    await recordComponentResult(db, component, { status: 'failing', error: 'TIMEOUT' });
    const noisy = await listIncidents(db, { state: 'open', limit: 200 });
    const incidents = noisy.data.filter((item) => item.subject.name === component);
    expect(incidents).toHaveLength(1);
    expect(incidents[0]).toMatchObject({ severity: 'warning', subject: { type: 'component' } });

    await recordComponentResult(db, component, { status: 'ok' });
    expect(await getIncident(db, incidents[0]!.id)).toMatchObject({
      state: 'resolved',
      resolvedReason: 'recovered',
    });
    const health = await listComponentHealth(db);
    expect(health.find((item) => item.component === component)).toMatchObject({
      status: 'ok',
      consecutiveFailures: 0,
    });
  });

  it('flags a worker that stopped reporting as stale', async () => {
    await db.delete(schema.componentStatus).where(eq(schema.componentStatus.component, 'worker'));
    const missing = await listComponentHealth(db);
    expect(missing.find((item) => item.component === 'worker')?.status).toBe('missing');
    const beat = new Date('2026-11-02T10:00:00.000Z');
    await recordComponentResult(db, 'worker', { status: 'ok' }, beat);
    const current = await listComponentHealth(db, new Date(beat.getTime() + 60_000));
    expect(current.find((item) => item.component === 'worker')?.status).toBe('ok');
    const silent = await listComponentHealth(db, new Date(beat.getTime() + 121_000));
    expect(silent.find((item) => item.component === 'worker')?.status).toBe('stale');
    await db.delete(schema.componentStatus).where(eq(schema.componentStatus.component, 'worker'));
  });

  it('opens an incident for an unhealthy mapped service and names configured dependents', async () => {
    const database = await addLogical('database');
    const application = await addLogical('application');
    await createServiceDependency(db, application.id, {
      dependsOnServiceId: database.id,
      type: 'depends_on',
      description: '',
    });
    const containerId = `${suffix}${'b'.repeat(56)}`;
    const resourceKey = `docker-compose:${suffix}:db`;
    created.containers.push(containerId);
    const snapshot = (state: string, health: string | null) => ({
      collectedAt: new Date().toISOString(),
      hostname: 'test-host',
      host: {
        cpuPercent: 1,
        memoryTotalBytes: 100,
        memoryAvailableBytes: 50,
        diskTotalBytes: 100,
        diskAvailableBytes: 50,
        uptimeSeconds: 1,
        networkRxBytes: 1,
        networkTxBytes: 1,
      },
      docker: {
        available: true,
        containers: [
          {
            containerId,
            resourceKey,
            name: `db-${suffix}`,
            image: 'postgres:17-alpine',
            state,
            health,
            restartCount: 0,
            startedAt: null,
            status: state,
          },
        ],
      },
    });
    await saveInfrastructureSnapshot(db, snapshot('running', 'healthy'));
    await createServiceResourceMapping(db, database.id, { resourceKey, description: '' }, 180);
    await reconcileLogicalServiceIncidents(db, 180);
    const quiet = await listIncidents(db, { state: 'open', limit: 200 });
    expect(quiet.data.filter((item) => item.subject.id === database.id)).toHaveLength(0);

    await saveInfrastructureSnapshot(db, snapshot('exited', null));
    await reconcileLogicalServiceIncidents(db, 180);
    const open = await listIncidents(db, { state: 'open', limit: 200 });
    const incident = open.data.find((item) => item.subject.id === database.id)!;
    expect(incident.affectedServices.map((service) => service.id)).toEqual([application.id]);

    // Stale inventory cannot prove recovery.
    await reconcileLogicalServiceIncidents(db, -1);
    expect(await getIncident(db, incident.id)).toMatchObject({ state: 'open' });

    await saveInfrastructureSnapshot(db, snapshot('running', 'healthy'));
    await reconcileLogicalServiceIncidents(db, 180);
    expect(await getIncident(db, incident.id)).toMatchObject({
      state: 'resolved',
      resolvedReason: 'recovered',
    });
  });

  it('builds an overview that never counts stale service results as healthy', async () => {
    const service = await addService('stale-overview');
    await recordObservation(db, service.id, { status: 'healthy', statusCode: 200 });
    const later = new Date(Date.now() + 3_600_000);
    await recordComponentResult(db, 'worker', { status: 'ok' }, later);
    const overview = await operationsOverview(db, 180, later);
    expect(overview.modules.services.stale).toBeGreaterThanOrEqual(1);
    expect(overview.health.state).not.toBe('operational');
    await db.delete(schema.componentStatus).where(eq(schema.componentStatus.component, 'worker'));
  });

  it('prunes aged history while keeping open incidents and the newest attempt', async () => {
    const service = await addService('retention');
    const job = await addJob('retention');
    const old = new Date('2020-01-01T00:00:00.000Z');
    await db
      .insert(schema.healthObservations)
      .values({ serviceId: service.id, status: 'healthy', observedAt: old });
    const [kept] = await db
      .insert(schema.incidents)
      .values({ serviceId: service.id, title: 'old open', openedAt: old })
      .returning();
    await db.insert(schema.backupAttempts).values({
      jobId: job.id,
      attemptKey: 'newest-only',
      status: 'success',
      startedAt: old,
      completedAt: old,
      latestEventId: `event-${suffix}`,
      observedAt: old,
    });

    const deleted = await applyRetention(db, {
      observationDays: 30,
      incidentDays: 365,
      notificationDays: 90,
      backupHistoryDays: 365,
    });
    expect(deleted.healthObservations).toBeGreaterThanOrEqual(1);
    expect(await getIncident(db, kept!.id)).toMatchObject({ state: 'open' });
    const attempts = await db.query.backupAttempts.findMany({
      where: eq(schema.backupAttempts.jobId, job.id),
    });
    expect(attempts).toHaveLength(1);

    const untouched = await applyRetention(db, {
      observationDays: 0,
      incidentDays: 0,
      notificationDays: 0,
      backupHistoryDays: 0,
    });
    expect(untouched).toEqual({});
  });
});
