import { describe, expect, it, vi } from 'vitest';
import { createServiceDependency, createsDependencyCycle, getServiceTopology } from './topology.js';

describe('service dependency topology', () => {
  it('checks dependency direction and finds transitive cycles', () => {
    const dependencies = [
      { sourceServiceId: 1, targetServiceId: 2 },
      { sourceServiceId: 2, targetServiceId: 3 },
    ];
    expect(createsDependencyCycle(3, 1, dependencies)).toBe(true);
    expect(createsDependencyCycle(1, 3, dependencies)).toBe(false);
    expect(createsDependencyCycle(2, 2, dependencies)).toBe(true);
  });

  it('rejects self-dependencies and cycles before inserting an edge', async () => {
    const insert = vi.fn(() => ({
      values: () => ({ returning: async () => [] }),
    }));
    const transaction = {
      execute: async () => ({ rows: [] }),
      query: {
        logicalServices: { findMany: async () => [{ id: 1 }, { id: 2 }] },
        serviceDependencies: {
          findMany: async () => [{ sourceServiceId: 2, targetServiceId: 1 }],
        },
      },
      insert,
    };
    const db = {
      transaction: (run: (tx: typeof transaction) => Promise<unknown>) => run(transaction),
    };

    await expect(
      createServiceDependency(db as never, 1, {
        dependsOnServiceId: 1,
        type: 'depends_on',
        description: '',
      }),
    ).rejects.toMatchObject({ code: 'SELF_DEPENDENCY', statusCode: 400 });
    await expect(
      createServiceDependency(db as never, 1, {
        dependsOnServiceId: 2,
        type: 'depends_on',
        description: '',
      }),
    ).rejects.toMatchObject({ code: 'DEPENDENCY_CYCLE', statusCode: 409 });
    expect(insert).not.toHaveBeenCalled();
  });

  it('keeps resource status unknown when there is no mapping and stale when observations age', async () => {
    const now = new Date();
    const host = {
      dockerAvailable: true,
      observedAt: now,
    };
    const service = {
      id: 1,
      slug: 'logical-app',
      name: 'Logical app',
      description: '',
      category: null,
      tags: [],
      environment: null,
      endpoint: null,
      enabled: true,
      createdAt: now,
      updatedAt: now,
    };
    const mapping = {
      id: 1,
      logicalServiceId: 1,
      resourceType: 'docker_container',
      resourceKey: 'docker-compose:project:web',
      description: '',
      createdAt: now,
      updatedAt: now,
    };
    const container = {
      containerId: 'a'.repeat(64),
      resourceKey: mapping.resourceKey,
      name: 'web',
      image: 'example/web:stable',
      state: 'running',
      health: 'healthy',
      restartCount: 0,
      startedAt: now,
      status: 'Up',
      firstSeenAt: now,
      observedAt: now,
    };
    const database = (sampleTime: Date, dockerAvailable = true, observedContainers = [container]) =>
      ({
        query: {
          hostMetrics: {
            findFirst: async () => ({ ...host, dockerAvailable, observedAt: sampleTime }),
          },
          logicalServices: { findMany: async () => [service] },
          serviceResourceMappings: { findMany: async () => [mapping] },
          serviceDependencies: { findMany: async () => [] },
          dockerContainers: { findMany: async () => observedContainers },
        },
      }) as never;

    const fresh = await getServiceTopology(database(now), 180);
    expect(fresh.services[0]).toMatchObject({
      status: 'healthy',
      resources: [{ observationStatus: 'observed', containers: [{ state: 'running' }] }],
    });
    const stale = await getServiceTopology(database(new Date(now.getTime() - 600_000)), 180);
    expect(stale.services[0]).toMatchObject({
      status: 'stale',
      resources: [{ observationStatus: 'stale', containers: [{ state: 'running' }] }],
    });
    const unavailable = await getServiceTopology(database(now, false), 180);
    expect(unavailable.services[0]).toMatchObject({
      status: 'unavailable',
      resources: [{ observationStatus: 'unavailable' }],
    });
    const missingResource = await getServiceTopology(database(now, true, []), 180);
    expect(missingResource.services[0]).toMatchObject({
      status: 'degraded',
      resources: [{ observationStatus: 'missing', containers: [] }],
    });
  });

  it('marks unmapped services unknown and does not imply inferred dependencies', async () => {
    const now = new Date();
    const service = {
      id: 1,
      slug: 'no-resources',
      name: 'No resources',
      description: '',
      category: null,
      tags: [],
      environment: null,
      endpoint: null,
      enabled: true,
      createdAt: now,
      updatedAt: now,
    };
    const db = {
      query: {
        hostMetrics: { findFirst: async () => undefined },
        logicalServices: { findMany: async () => [service] },
        serviceResourceMappings: { findMany: async () => [] },
        serviceDependencies: { findMany: async () => [] },
        dockerContainers: { findMany: async () => [] },
      },
    } as never;
    await expect(getServiceTopology(db, 180)).resolves.toMatchObject({
      inventory: { status: 'missing' },
      services: [{ status: 'unknown', resources: [], dependencies: [] }],
      dependencies: [],
    });
  });
});
