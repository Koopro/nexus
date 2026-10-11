import { afterAll, afterEach, beforeAll, describe, expect, it } from 'vitest';
import { randomUUID } from 'node:crypto';
import { inArray } from 'drizzle-orm';
import { Pool } from 'pg';
import type { NetworkTargetInput } from '@nexus/contracts';
import {
  createDatabase,
  createNetworkTarget,
  deleteNetworkTarget,
  dueNetworkTargets,
  listNetworkObservations,
  networkOverview,
  recordNetworkObservation,
  updateNetworkTarget,
} from './index.js';
import * as schema from './schema.js';

const testDatabaseUrl = process.env.NEXUS_TEST_DATABASE_URL;
if (testDatabaseUrl) {
  const parsed = new URL(testDatabaseUrl);
  if (
    !['localhost', '127.0.0.1', '[::1]'].includes(parsed.hostname) ||
    !['/nexus_m2d_test', '/nexus_m3a_test'].some((prefix) => parsed.pathname.startsWith(prefix))
  )
    throw new Error('NEXUS_TEST_DATABASE_URL must use a local disposable test database');
}

describe.skipIf(!testDatabaseUrl)('network observability PostgreSQL integration', () => {
  const pool = new Pool({ connectionString: testDatabaseUrl });
  const db = createDatabase(pool);
  const suffix = randomUUID();
  const targetIds: number[] = [];

  beforeAll(async () => {
    await pool.query('SELECT 1');
  });

  afterEach(async () => {
    if (targetIds.length) {
      await db
        .delete(schema.networkTargets)
        .where(inArray(schema.networkTargets.id, [...targetIds]));
      targetIds.length = 0;
    }
  });

  afterAll(async () => {
    await pool.end();
  });

  async function addTarget(overrides: Partial<NetworkTargetInput> = {}) {
    const target = await createNetworkTarget(db, {
      name: `Network target ${suffix.slice(0, 8)}`,
      targetType: 'network_device',
      checkType: 'tcp',
      host: '192.168.1.20',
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
      timeoutMs: 500,
      staleAfterSeconds: 180,
      failureThreshold: 2,
      recoveryThreshold: 2,
      ...overrides,
    });
    targetIds.push(target.id);
    return target;
  }

  it('persists bounded observations, opens one incident after threshold, and resolves after recovery threshold', async () => {
    const target = await addTarget();
    const start = new Date();
    const failure = {
      status: 'unreachable' as const,
      latencyMs: 501,
      statusCode: null,
      errorCode: 'CONNECTION_REFUSED',
    };
    expect(await recordNetworkObservation(db, target.id, failure, start)).toMatchObject({
      consecutiveFailures: 1,
    });
    expect(
      await recordNetworkObservation(db, target.id, failure, new Date(start.getTime() + 1000)),
    ).toMatchObject({
      event: 'opened',
      consecutiveFailures: 2,
    });

    const opened = await db.query.incidents.findMany({
      where: (table, { eq }) => eq(table.networkTargetId, target.id),
    });
    expect(opened).toHaveLength(1);
    expect(opened[0]).toMatchObject({ state: 'open', serviceId: null });

    const healthy = {
      status: 'healthy' as const,
      latencyMs: 9,
      statusCode: null,
      errorCode: null,
    };
    expect(
      await recordNetworkObservation(db, target.id, healthy, new Date(start.getTime() + 2000)),
    ).toMatchObject({
      consecutiveSuccesses: 1,
    });
    expect(
      await recordNetworkObservation(db, target.id, healthy, new Date(start.getTime() + 3000)),
    ).toMatchObject({
      event: 'resolved',
      consecutiveSuccesses: 2,
    });
    const resolved = await db.query.incidents.findFirst({
      where: (table, { eq }) => eq(table.networkTargetId, target.id),
    });
    expect(resolved).toMatchObject({ state: 'resolved', resolvedReason: 'recovered' });
    expect(await listNetworkObservations(db, target.id)).toHaveLength(4);

    const notifications = await db.query.backupNotificationOutbox.findMany({
      where: (table, { eq }) => eq(table.networkTargetId, target.id),
    });
    expect(notifications.map((item) => item.eventType).sort()).toEqual([
      'network_failure',
      'network_recovered',
    ]);
  });

  it('schedules enabled targets, reports stale state and preserves history when disabled', async () => {
    const target = await addTarget({ staleAfterSeconds: 60 });
    const observedAt = new Date('2026-10-11T20:00:00.000Z');
    await recordNetworkObservation(
      db,
      target.id,
      { status: 'healthy', latencyMs: 4, statusCode: null, errorCode: null },
      observedAt,
    );
    const current = new Date('2026-10-11T20:02:00.000Z');
    expect(await networkOverview(db, current)).toEqual(
      expect.objectContaining({
        targets: expect.arrayContaining([
          expect.objectContaining({ id: target.id, status: 'stale', stale: true }),
        ]),
      }),
    );
    await updateNetworkTarget(db, target.id, { enabled: false });
    expect(await dueNetworkTargets(db, current)).not.toEqual(
      expect.arrayContaining([expect.objectContaining({ id: target.id })]),
    );
    expect(await networkOverview(db, current)).toEqual(
      expect.objectContaining({
        targets: expect.arrayContaining([
          expect.objectContaining({ id: target.id, status: 'disabled' }),
        ]),
      }),
    );
    expect(await listNetworkObservations(db, target.id)).toHaveLength(1);
  });

  it('atomically claims due targets so concurrent worker cycles cannot overlap probes', async () => {
    const target = await addTarget();
    const startedAt = new Date();
    const firstClaim = await dueNetworkTargets(db, startedAt);
    expect(firstClaim.map(({ id }) => id)).toContain(target.id);
    const overlappingClaim = await dueNetworkTargets(db, startedAt);
    expect(overlappingClaim.map(({ id }) => id)).not.toContain(target.id);

    await recordNetworkObservation(
      db,
      target.id,
      { status: 'healthy', latencyMs: 5, statusCode: null, errorCode: null },
      startedAt,
    );
    const nextIntervalClaim = await dueNetworkTargets(
      db,
      new Date(startedAt.getTime() + target.intervalSeconds * 1000),
    );
    expect(nextIntervalClaim.map(({ id }) => id)).toContain(target.id);
  });

  it('rejects invalid partial updates and cascades only the deleted target history', async () => {
    const target = await addTarget();
    await expect(updateNetworkTarget(db, target.id, { checkType: 'http' })).rejects.toThrow();
    await recordNetworkObservation(db, target.id, {
      status: 'healthy',
      latencyMs: 1,
      statusCode: null,
      errorCode: null,
    });
    await expect(deleteNetworkTarget(db, target.id)).resolves.toMatchObject({ id: target.id });
    targetIds.splice(targetIds.indexOf(target.id), 1);
    expect(
      await db.query.networkObservations.findMany({
        where: (table, { eq }) => eq(table.targetId, target.id),
      }),
    ).toHaveLength(0);
  });

  it('rejects cyclic presentation groupings without implying dependency edges', async () => {
    const dependenciesBefore = await db.query.serviceDependencies.findMany();
    const parent = await addTarget();
    const child = await addTarget({ parentTargetId: parent.id });
    await expect(
      updateNetworkTarget(db, parent.id, { parentTargetId: child.id }),
    ).rejects.toMatchObject({ code: 'GROUP_CYCLE', statusCode: 400 });
    expect(await db.query.serviceDependencies.findMany()).toEqual(dependenciesBefore);
  });

  it('serializes concurrent grouping updates that would form a cycle', async () => {
    const left = await addTarget();
    const right = await addTarget();
    const updates = await Promise.allSettled([
      updateNetworkTarget(db, left.id, { parentTargetId: right.id }),
      updateNetworkTarget(db, right.id, { parentTargetId: left.id }),
    ]);
    expect(updates.filter((result) => result.status === 'fulfilled')).toHaveLength(1);
    expect(updates.filter((result) => result.status === 'rejected')).toHaveLength(1);
  });

  it('resolves an open incident as monitoring disabled without sending a recovery notification', async () => {
    const target = await addTarget({ failureThreshold: 1 });
    await recordNetworkObservation(db, target.id, {
      status: 'unreachable',
      latencyMs: 1000,
      statusCode: null,
      errorCode: 'PROBE_TIMEOUT',
    });
    await updateNetworkTarget(db, target.id, { enabled: false });
    const incident = await db.query.incidents.findFirst({
      where: (table, { eq }) => eq(table.networkTargetId, target.id),
    });
    expect(incident).toMatchObject({
      state: 'resolved',
      resolvedReason: 'monitoring_disabled',
    });
    const notifications = await db.query.backupNotificationOutbox.findMany({
      where: (table, { eq }) => eq(table.networkTargetId, target.id),
    });
    expect(notifications.map((item) => item.eventType)).toEqual(['network_failure']);
  });
});
