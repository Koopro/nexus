import { afterAll, afterEach, beforeAll, describe, expect, it } from 'vitest';
import { randomUUID } from 'node:crypto';
import { inArray } from 'drizzle-orm';
import { Pool } from 'pg';
import {
  backupOverview,
  claimBackupNotifications,
  completeBackupNotification,
  createBackupJob,
  createDatabase,
  evaluateBackupJobs,
  ingestBackupReport,
  listBackupAttempts,
  updateBackupJob,
} from './index.js';
import * as schema from './schema.js';
import type { BackupJobInput, BackupReportInput } from '@nexus/contracts';

const testDatabaseUrl = process.env.NEXUS_TEST_DATABASE_URL;
if (testDatabaseUrl) {
  const parsed = new URL(testDatabaseUrl);
  if (
    !['localhost', '127.0.0.1', '[::1]'].includes(parsed.hostname) ||
    !['/nexus_m2c_test', '/nexus_m3a_test'].some((prefix) => parsed.pathname.startsWith(prefix))
  )
    throw new Error('NEXUS_TEST_DATABASE_URL must use a local disposable test database');
}

describe.skipIf(!testDatabaseUrl)('backup reporting PostgreSQL integration', () => {
  const pool = new Pool({ connectionString: testDatabaseUrl });
  const db = createDatabase(pool);
  const otherPool = new Pool({ connectionString: testDatabaseUrl });
  const otherDb = createDatabase(otherPool);
  const suffix = randomUUID();
  const jobs: number[] = [];

  beforeAll(async () => {
    await pool.query('SELECT 1');
  });

  afterEach(async () => {
    if (jobs.length) {
      await db.delete(schema.backupJobs).where(inArray(schema.backupJobs.id, [...jobs]));
      jobs.length = 0;
    }
  });

  afterAll(async () => {
    await otherPool.end();
    await pool.end();
  });

  async function addJob(slug: string, overrides: Partial<BackupJobInput> = {}) {
    const job = await createBackupJob(db, {
      slug: `${slug}-${suffix.slice(0, 8)}`,
      name: `${slug} integration`,
      description: '',
      logicalServiceId: null,
      expectedIntervalSeconds: null,
      gracePeriodSeconds: 0,
      runningTimeoutSeconds: 120,
      staleAfterSeconds: 86_400,
      enabled: true,
      ...overrides,
    });
    jobs.push(job.id);
    return job;
  }

  function report(
    attemptKey: string,
    status: BackupReportInput['status'],
    startedAt: Date,
    completedAt: Date | null,
    eventAt: Date,
    eventId = randomUUID(),
  ): BackupReportInput {
    return {
      eventId,
      attemptKey,
      status,
      startedAt: startedAt.toISOString(),
      completedAt: completedAt?.toISOString() ?? null,
      eventAt: eventAt.toISOString(),
      durationSeconds:
        completedAt === null
          ? null
          : Math.max(0, Math.floor((completedAt.getTime() - startedAt.getTime()) / 1000)),
      sizeBytes: status === 'success' ? 1024 : null,
      summary: status === 'failure' ? 'Failed at /srv/secret-backups/key' : null,
    };
  }

  it('stores idempotent reports across connections and sanitizes sensitive summaries', async () => {
    const job = await addJob('idempotent');
    const started = new Date(Date.now() - 120_000);
    const finished = new Date(started.getTime() + 45_000);
    const reportInput = report('nightly-1', 'success', started, finished, finished);
    expect(await ingestBackupReport(db, job.slug, reportInput)).toMatchObject({ duplicate: false });
    expect(await ingestBackupReport(otherDb, job.slug, reportInput)).toMatchObject({
      duplicate: true,
    });
    const attempts = await listBackupAttempts(otherDb, job.id);
    expect(attempts).toHaveLength(1);
    expect(attempts[0]).toMatchObject({ status: 'success', sizeBytes: 1024 });
    expect(
      await otherDb.query.backupJobs.findFirst({ where: (table, { eq }) => eq(table.id, job.id) }),
    ).toMatchObject({ lastStatus: 'success', lastSuccessAt: finished });
  });

  it('opens and recovers persistent failure conditions once, with deduplicated outbox transitions', async () => {
    const job = await addJob('recovery');
    const failedStart = new Date(Date.now() - 90_000);
    const failedEnd = new Date(failedStart.getTime() + 10_000);
    await ingestBackupReport(
      db,
      job.slug,
      report('attempt-fail', 'failure', failedStart, failedEnd, failedEnd),
    );
    let conditions = await db.query.backupConditions.findMany({
      where: (table, { eq }) => eq(table.jobId, job.id),
    });
    expect(conditions).toEqual(
      expect.arrayContaining([expect.objectContaining({ kind: 'failure', active: true })]),
    );

    const successStart = new Date(failedStart.getTime() + 30_000);
    const successEnd = new Date(successStart.getTime() + 20_000);
    await ingestBackupReport(
      db,
      job.slug,
      report('attempt-recovered', 'success', successStart, successEnd, successEnd),
    );
    await evaluateBackupJobs(db);
    conditions = await db.query.backupConditions.findMany({
      where: (table, { eq }) => eq(table.jobId, job.id),
    });
    expect(conditions.find((condition) => condition.kind === 'failure')).toMatchObject({
      active: false,
      transitionCount: 2,
    });
    const transitions = await db.query.backupConditionEvents.findMany({
      where: (table, { eq }) => eq(table.jobId, job.id),
      orderBy: (table, { asc }) => [asc(table.transitionCount)],
    });
    expect(transitions.map((event) => event.transition)).toEqual(['opened', 'resolved']);
    const outbox = await db.query.backupNotificationOutbox.findMany({
      where: (table, { eq }) => eq(table.jobId, job.id),
    });
    expect(outbox.map((item) => item.eventType).sort()).toEqual(['failure', 'recovered']);
    await evaluateBackupJobs(db);
    expect(
      await db.query.backupNotificationOutbox.findMany({
        where: (table, { eq }) => eq(table.jobId, job.id),
      }),
    ).toHaveLength(2);
  });

  it('does not let delayed old failures overwrite a newer success and reports overdue distinctly', async () => {
    const now = new Date();
    const job = await addJob('ordered', {
      expectedIntervalSeconds: 60,
      gracePeriodSeconds: 0,
      runningTimeoutSeconds: null,
    });
    const newerStart = new Date(now.getTime() - 60_000);
    const newerEnd = new Date(now.getTime() - 30_000);
    await ingestBackupReport(
      db,
      job.slug,
      report('new-success', 'success', newerStart, newerEnd, newerEnd),
    );
    const olderStart = new Date(now.getTime() - 300_000);
    const olderEnd = new Date(now.getTime() - 240_000);
    await ingestBackupReport(
      db,
      job.slug,
      report('old-failure', 'failure', olderStart, olderEnd, now),
    );
    const fresh = await backupOverview(db, now);
    expect(fresh.find((item) => item.id === job.id)).toMatchObject({
      lastStatus: 'success',
      status: 'success',
    });
    await evaluateBackupJobs(db, new Date(newerEnd.getTime() + 61_000));
    const overdue = await backupOverview(db, new Date(newerEnd.getTime() + 61_000));
    expect(overdue.find((item) => item.id === job.id)).toMatchObject({ status: 'overdue' });
    expect(
      await db.query.backupConditions.findFirst({
        where: (table, { and, eq }) => and(eq(table.jobId, job.id), eq(table.kind, 'overdue')),
      }),
    ).toMatchObject({ active: true });
  });

  it('deduplicates notification claiming and records success, retry exhaustion and unconfigured delivery', async () => {
    const job = await addJob('outbox');
    const start = new Date(Date.now() - 60_000);
    const end = new Date(start.getTime() + 10_000);
    await ingestBackupReport(db, job.slug, report('failed', 'failure', start, end, end));
    const claimed = await claimBackupNotifications(db, new Date(), 20, false);
    expect(claimed).toHaveLength(1);
    expect(await claimBackupNotifications(db, new Date(), 20, false)).toHaveLength(0);
    await completeBackupNotification(db, claimed[0]!.id, { state: 'unconfigured' });
    expect(await claimBackupNotifications(db, new Date(), 20, true)).toHaveLength(1);
  });

  it('does not mark unreported backup jobs overdue', async () => {
    const job = await addJob('unknown', { expectedIntervalSeconds: 60 });
    const overview = await backupOverview(db, new Date(Date.now() + 24 * 60 * 60 * 1000));
    expect(overview.find((item) => item.id === job.id)).toMatchObject({
      status: 'unknown',
      lastSuccessAt: null,
      lastAttemptAt: null,
    });
  });

  it('uses server receipt time for report freshness, not a delayed attempt timestamp', async () => {
    const now = new Date();
    const job = await addJob('delayed-freshness', {
      expectedIntervalSeconds: null,
      staleAfterSeconds: 60,
    });
    const started = new Date(now.getTime() - 3 * 60 * 60 * 1000);
    const completed = new Date(started.getTime() + 60_000);
    await ingestBackupReport(
      db,
      job.slug,
      report('delayed-success', 'success', started, completed, completed),
      now,
    );
    await evaluateBackupJobs(db, now);

    expect(await backupOverview(db, now)).toEqual(
      expect.arrayContaining([expect.objectContaining({ id: job.id, status: 'success' })]),
    );
    expect(
      await db.query.backupConditions.findFirst({
        where: (table, { and, eq }) => and(eq(table.jobId, job.id), eq(table.kind, 'stale')),
      }),
    ).toBeUndefined();
  });

  it('retains unique condition transitions when monitoring is disabled and re-enabled', async () => {
    const job = await addJob('toggle');
    const start = new Date(Date.now() - 60_000);
    const end = new Date(start.getTime() + 10_000);
    await ingestBackupReport(db, job.slug, report('failed-toggle', 'failure', start, end, end));
    await updateBackupJob(db, job.id, { enabled: false });
    await evaluateBackupJobs(db);
    await updateBackupJob(db, job.id, { enabled: true });
    await evaluateBackupJobs(db);

    const transitions = await db.query.backupConditionEvents.findMany({
      where: (table, { eq }) => eq(table.jobId, job.id),
      orderBy: (table, { asc }) => [asc(table.transitionCount)],
    });
    expect(transitions.map((event) => [event.transition, event.transitionCount])).toEqual([
      ['opened', 1],
      ['disabled', 2],
      ['opened', 3],
    ]);
    expect(
      await db.query.backupNotificationOutbox.findMany({
        where: (table, { eq }) => eq(table.jobId, job.id),
      }),
    ).toHaveLength(2);
  });
});
