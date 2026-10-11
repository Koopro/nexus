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
});
