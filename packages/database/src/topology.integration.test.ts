import { afterAll, afterEach, beforeAll, describe, expect, it } from 'vitest';
import { randomUUID } from 'node:crypto';
import { and, eq, inArray } from 'drizzle-orm';
import { Pool } from 'pg';
import {
  createDatabase,
  createLogicalService,
  createServiceDependency,
  createServiceResourceMapping,
  deleteLogicalService,
  deleteServiceDependency,
  deleteServiceResourceMapping,
  getLogicalService,
  getServiceTopology,
  listLogicalServices,
  listServiceResourceMappings,
  updateLogicalService,
  updateServiceDependency,
  updateServiceResourceMapping,
} from './index.js';
import * as schema from './schema.js';

const testDatabaseUrl = process.env.NEXUS_TEST_DATABASE_URL;
if (testDatabaseUrl) {
  const parsed = new URL(testDatabaseUrl);
  if (
    !['localhost', '127.0.0.1', '[::1]'].includes(parsed.hostname) ||
    !['/nexus_m2b_test', '/nexus_m2c_test', '/nexus_m3a_test'].some((prefix) =>
      parsed.pathname.startsWith(prefix),
    )
  ) {
    throw new Error('NEXUS_TEST_DATABASE_URL must use a local Milestone 2 test database');
  }
}

describe.skipIf(!testDatabaseUrl)('service topology PostgreSQL integration', () => {
  const pool = new Pool({ connectionString: testDatabaseUrl });
  const db = createDatabase(pool);
  const suffix = randomUUID();
  const serviceIds: number[] = [];
  const containerIds = [`a${suffix.replaceAll('-', '')}`.padEnd(64, 'a').slice(0, 64)];
  const resourceKeys = [`docker-compose:test-${suffix}:web`, `docker-container:${suffix}`];
  const sampleTime = new Date();

  beforeAll(async () => {
    await pool.query('SELECT 1');
    await db.insert(schema.hostMetrics).values({
      cpuPercent: 1,
      dockerAvailable: true,
      memoryTotalBytes: 1024,
      memoryAvailableBytes: 512,
      diskTotalBytes: 2048,
      diskAvailableBytes: 1024,
      uptimeSeconds: 100,
      networkRxBytes: 1,
      networkTxBytes: 2,
      observedAt: sampleTime,
    });
    await db.insert(schema.dockerContainers).values({
      containerId: containerIds[0]!,
      resourceKey: resourceKeys[0]!,
      name: `test-${suffix}`,
      image: 'integration-test-only',
      state: 'running',
      health: 'healthy',
      restartCount: 0,
      startedAt: sampleTime,
      status: 'Up',
      observedAt: sampleTime,
    });
    await db.insert(schema.dockerContainers).values({
      containerId: containerIds[0]!.replace(/^a/, 'b'),
      resourceKey: resourceKeys[1]!,
      name: `test-replacement-${suffix}`,
      image: 'integration-test-only',
      state: 'running',
      health: 'healthy',
      restartCount: 0,
      startedAt: sampleTime,
      status: 'Up',
      observedAt: sampleTime,
    });
  });

  afterEach(async () => {
    if (serviceIds.length) {
      await db
        .delete(schema.logicalServices)
        .where(inArray(schema.logicalServices.id, [...serviceIds]));
      serviceIds.length = 0;
    }
  });

  afterAll(async () => {
    await db
      .delete(schema.dockerContainers)
      .where(
        inArray(schema.dockerContainers.containerId, [
          containerIds[0]!,
          containerIds[0]!.replace(/^a/, 'b'),
        ]),
      );
    await db.delete(schema.hostMetrics).where(eq(schema.hostMetrics.observedAt, sampleTime));
    await pool.end();
  });

  async function addService(slug: string) {
    const service = await createLogicalService(db, {
      slug: `${slug}-${suffix.slice(0, 8)}`,
      name: `${slug} ${suffix.slice(0, 8)}`,
      description: '',
      category: null,
      tags: [],
      environment: null,
      endpoint: null,
      enabled: true,
    });
    serviceIds.push(service.id);
    return service;
  }

  it('persists service CRUD and rejects duplicate slugs', async () => {
    const service = await addService('registry');
    expect(await getLogicalService(db, service.id)).toMatchObject({ slug: service.slug });
    expect(await listLogicalServices(db)).toEqual(
      expect.arrayContaining([expect.objectContaining({ id: service.id })]),
    );
    await expect(
      createLogicalService(db, {
        slug: service.slug,
        name: 'Duplicate slug',
        description: '',
        category: null,
        tags: [],
        environment: null,
        endpoint: null,
        enabled: true,
      }),
    ).rejects.toMatchObject({ code: '23505' });
    const updated = await updateLogicalService(db, service.id, {
      description: 'Updated through registry',
    });
    expect(updated?.description).toBe('Updated through registry');
    expect(await deleteLogicalService(db, service.id)).toEqual({ id: service.id });
    serviceIds.splice(serviceIds.indexOf(service.id), 1);
  });

  it('creates, rebinds and removes resource mappings against fresh observed inventory', async () => {
    const service = await addService('mapping');
    const mapping = await createServiceResourceMapping(
      db,
      service.id,
      { resourceKey: resourceKeys[0]!, description: 'primary resource' },
      180,
    );
    expect(await listServiceResourceMappings(db, service.id)).toEqual([
      expect.objectContaining({ id: mapping.id }),
    ]);
    await expect(
      createServiceResourceMapping(
        db,
        service.id,
        { resourceKey: resourceKeys[0]!, description: '' },
        180,
      ),
    ).rejects.toMatchObject({ code: '23505' });
    const replaced = await updateServiceResourceMapping(
      db,
      service.id,
      mapping.id,
      { resourceKey: resourceKeys[1]! },
      180,
    );
    expect(replaced?.resourceKey).toBe(resourceKeys[1]);
    await db
      .update(schema.hostMetrics)
      .set({ observedAt: new Date(Date.now() - 600_000) })
      .where(eq(schema.hostMetrics.observedAt, sampleTime));
    await expect(
      createServiceResourceMapping(
        db,
        service.id,
        { resourceKey: resourceKeys[0]!, description: '' },
        180,
      ),
    ).rejects.toMatchObject({ code: 'INVENTORY_STALE' });
    await db
      .update(schema.hostMetrics)
      .set({ observedAt: sampleTime, dockerAvailable: false })
      .where(eq(schema.hostMetrics.id, (await db.query.hostMetrics.findFirst())!.id));
    await expect(
      createServiceResourceMapping(
        db,
        service.id,
        { resourceKey: resourceKeys[0]!, description: '' },
        180,
      ),
    ).rejects.toMatchObject({ code: 'INVENTORY_UNAVAILABLE' });
    await db
      .update(schema.hostMetrics)
      .set({ dockerAvailable: true })
      .where(eq(schema.hostMetrics.observedAt, sampleTime));
    await expect(
      createServiceResourceMapping(
        db,
        service.id,
        { resourceKey: 'not-observed', description: '' },
        180,
      ),
    ).rejects.toMatchObject({ code: 'RESOURCE_NOT_FOUND' });
    await expect(
      createServiceResourceMapping(
        db,
        2_147_483_647,
        { resourceKey: resourceKeys[0]!, description: '' },
        180,
      ),
    ).rejects.toMatchObject({ code: 'NOT_FOUND' });
    expect(await deleteServiceResourceMapping(db, service.id, mapping.id)).toEqual({
      id: mapping.id,
    });
  });

  it('creates, edits, rejects cycles, deletes dependencies and builds observed topology', async () => {
    const application = await addService('application');
    const database = await addService('database');
    const alternate = await addService('alternate');
    await createServiceResourceMapping(
      db,
      application.id,
      { resourceKey: resourceKeys[0]!, description: '' },
      180,
    );
    const edge = await createServiceDependency(db, application.id, {
      dependsOnServiceId: database.id,
      type: 'depends_on',
      description: 'configured test relation',
    });
    await expect(
      createServiceDependency(db, database.id, {
        dependsOnServiceId: application.id,
        type: 'depends_on',
        description: '',
      }),
    ).rejects.toMatchObject({ code: 'DEPENDENCY_CYCLE' });
    await expect(
      createServiceDependency(db, application.id, {
        dependsOnServiceId: 2_147_483_647,
        type: 'depends_on',
        description: '',
      }),
    ).rejects.toMatchObject({ code: 'NOT_FOUND' });
    await expect(
      createServiceDependency(db, application.id, {
        dependsOnServiceId: database.id,
        type: 'depends_on',
        description: '',
      }),
    ).rejects.toMatchObject({ code: '23505' });
    const rebound = await updateServiceDependency(db, application.id, edge.id, {
      dependsOnServiceId: alternate.id,
    });
    expect(rebound?.targetServiceId).toBe(alternate.id);
    const updated = await updateServiceDependency(db, application.id, edge.id, {
      description: 'updated test relation',
    });
    expect(updated?.description).toBe('updated test relation');
    const topology = await getServiceTopology(db, 180);
    expect(topology.services.find((item) => item.id === application.id)).toMatchObject({
      status: 'healthy',
      dependencies: [{ dependsOnServiceId: alternate.id, description: 'updated test relation' }],
      resources: [{ observationStatus: 'observed' }],
    });
    expect(await deleteServiceDependency(db, application.id, edge.id)).toEqual({ id: edge.id });
    const cascadingEdge = await createServiceDependency(db, application.id, {
      dependsOnServiceId: database.id,
      type: 'depends_on',
      description: '',
    });
    expect(cascadingEdge.targetServiceId).toBe(database.id);
    expect(await deleteLogicalService(db, database.id)).toEqual({ id: database.id });
    serviceIds.splice(serviceIds.indexOf(database.id), 1);
    expect(
      await db.query.serviceDependencies.findMany({
        where: eq(schema.serviceDependencies.id, cascadingEdge.id),
      }),
    ).toEqual([]);
  });
});
