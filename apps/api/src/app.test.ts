import { describe, expect, it } from 'vitest';
import { buildApp } from './app.js';

describe('platform endpoints', () => {
  it('exposes liveness without database access', async () => {
    const app = buildApp({} as never, async () => undefined);
    const response = await app.inject({ method: 'GET', url: '/healthz' });
    expect(response.statusCode).toBe(200);
    expect(response.json()).toEqual({ status: 'ok' });
    await app.close();
  });
  it('reports readiness failures consistently', async () => {
    const app = buildApp({} as never, async () => {
      throw new Error('offline');
    });
    const response = await app.inject({ method: 'GET', url: '/readyz' });
    expect(response.statusCode).toBe(503);
    expect(response.json().error.code).toBe('NOT_READY');
    await app.close();
  });
  it('returns an unavailable infrastructure state before a collector reports data', async () => {
    const app = buildApp(
      {
        query: {
          hostMetrics: { findFirst: async () => undefined },
          dockerContainers: { findMany: async () => [] },
        },
      } as never,
      async () => undefined,
    );
    const response = await app.inject({ method: 'GET', url: '/api/v1/infrastructure/overview' });
    expect(response.statusCode).toBe(200);
    expect(response.json().data).toMatchObject({
      host: null,
      containers: [],
      available: false,
      stale: true,
    });
    await app.close();
  });

  it('serves fresh host and Docker observations using the additive overview contract', async () => {
    const host = {
      id: 1,
      cpuPercent: 20,
      dockerAvailable: true,
      memoryTotalBytes: 1_000,
      memoryAvailableBytes: 500,
      diskTotalBytes: 2_000,
      diskAvailableBytes: 1_000,
      uptimeSeconds: 100,
      networkRxBytes: 50,
      networkTxBytes: 60,
      observedAt: new Date(),
    };
    const container = {
      containerId: 'c'.repeat(64),
      resourceKey: 'docker-container:test',
      name: 'demo',
      image: 'nginx:latest',
      state: 'running',
      health: null,
      restartCount: 2,
      startedAt: new Date(),
      status: 'Up 1 minute',
      firstSeenAt: new Date(),
      observedAt: new Date(),
    };
    const app = buildApp(
      {
        query: {
          hostMetrics: { findFirst: async () => host },
          dockerContainers: { findMany: async () => [container] },
        },
      } as never,
      async () => undefined,
    );
    const response = await app.inject({ method: 'GET', url: '/api/v1/infrastructure/overview' });
    expect(response.statusCode).toBe(200);
    expect(response.json().data).toMatchObject({
      host: { dockerAvailable: true, uptimeSeconds: 100 },
      containers: [{ containerId: container.containerId, restartCount: 2 }],
      dockerAvailable: true,
      available: true,
      stale: false,
    });
    await app.close();
  });

  it('keeps host data available while reporting an unavailable Docker inventory', async () => {
    const host = {
      id: 1,
      cpuPercent: null,
      dockerAvailable: false,
      memoryTotalBytes: 1_000,
      memoryAvailableBytes: 500,
      diskTotalBytes: 2_000,
      diskAvailableBytes: 1_000,
      uptimeSeconds: 100,
      networkRxBytes: 50,
      networkTxBytes: 60,
      observedAt: new Date(),
    };
    const findContainers = async () => {
      throw new Error('stale container rows must not be served');
    };
    const app = buildApp(
      {
        query: {
          hostMetrics: { findFirst: async () => host },
          dockerContainers: { findMany: findContainers },
        },
      } as never,
      async () => undefined,
    );
    const response = await app.inject({ method: 'GET', url: '/api/v1/infrastructure/overview' });
    expect(response.statusCode).toBe(200);
    expect(response.json().data).toMatchObject({
      host: { dockerAvailable: false },
      containers: [],
      dockerAvailable: false,
      available: true,
      stale: false,
    });
    await app.close();
  });

  it('creates logical services with validated contracts and reports duplicate slugs as conflicts', async () => {
    const inserted: { id: number; slug: string; name: string }[] = [];
    const db = {
      insert: () => ({
        values: (input: { slug: string; name: string }) => ({
          returning: async () => {
            if (inserted.some((service) => service.slug === input.slug)) throw { code: '23505' };
            const service = { ...input, id: inserted.length + 1 };
            inserted.push(service);
            return [service];
          },
        }),
      }),
    };
    const app = buildApp(db as never, async () => undefined);
    const body = {
      slug: ' Example-Service ',
      name: 'Example service',
      description: '',
      category: null,
      tags: [],
      environment: null,
      endpoint: null,
      enabled: true,
    };
    const created = await app.inject({
      method: 'POST',
      url: '/api/v1/logical-services',
      payload: body,
    });
    expect(created.statusCode).toBe(201);
    expect(created.json().data.slug).toBe('example-service');

    const duplicate = await app.inject({
      method: 'POST',
      url: '/api/v1/logical-services',
      payload: { ...body, slug: 'example-service', name: 'Duplicate' },
    });
    expect(duplicate.statusCode).toBe(409);
    expect(duplicate.json().error.code).toBe('CONFLICT');

    const invalid = await app.inject({
      method: 'POST',
      url: '/api/v1/logical-services',
      payload: { ...body, slug: 'not a valid slug' },
    });
    expect(invalid.statusCode).toBe(400);
    await app.close();
  });

  it('returns an empty, valid topology when no logical services or inventory exist', async () => {
    const app = buildApp(
      {
        query: {
          hostMetrics: { findFirst: async () => undefined },
          logicalServices: { findMany: async () => [] },
          serviceResourceMappings: { findMany: async () => [] },
          serviceDependencies: { findMany: async () => [] },
          dockerContainers: { findMany: async () => [] },
        },
      } as never,
      async () => undefined,
    );
    const response = await app.inject({ method: 'GET', url: '/api/v1/topology' });
    expect(response.statusCode).toBe(200);
    expect(response.json().data).toEqual({
      inventory: { status: 'missing', observedAt: null },
      services: [],
      dependencies: [],
    });
    await app.close();
  });

  it('returns a conflict for a dependency that would introduce a cycle', async () => {
    const transaction = {
      execute: async () => ({ rows: [] }),
      query: {
        logicalServices: { findMany: async () => [{ id: 1 }, { id: 2 }] },
        serviceDependencies: {
          findMany: async () => [{ sourceServiceId: 2, targetServiceId: 1 }],
        },
      },
    };
    const app = buildApp(
      {
        transaction: (run: (tx: typeof transaction) => Promise<unknown>) => run(transaction),
      } as never,
      async () => undefined,
    );
    const response = await app.inject({
      method: 'POST',
      url: '/api/v1/logical-services/1/dependencies',
      payload: { dependsOnServiceId: 2 },
    });
    expect(response.statusCode).toBe(409);
    expect(response.json().error.code).toBe('DEPENDENCY_CYCLE');
    await app.close();
  });

  it('rejects logical service IDs outside the PostgreSQL integer range', async () => {
    const app = buildApp({} as never, async () => undefined);
    const invalidPathId = await app.inject({
      method: 'GET',
      url: '/api/v1/logical-services/2147483648',
    });
    const invalidTargetId = await app.inject({
      method: 'POST',
      url: '/api/v1/logical-services/1/dependencies',
      payload: { dependsOnServiceId: 2147483648 },
    });
    expect(invalidPathId.statusCode).toBe(400);
    expect(invalidPathId.json().error.code).toBe('VALIDATION_ERROR');
    expect(invalidTargetId.statusCode).toBe(400);
    expect(invalidTargetId.json().error.code).toBe('VALIDATION_ERROR');
    await app.close();
  });
});
