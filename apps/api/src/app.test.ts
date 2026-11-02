import { describe, expect, it, vi } from 'vitest';
import { buildApp as buildApiApp } from './app.js';

const TEST_ADMIN_PASSWORD = 'nexus-test-password-with-at-least-32-bytes';

type TestInjectOptions = {
  method?: string;
  url: string;
  payload?: object | string | Buffer;
  headers?: Record<string, string>;
};

function buildApp(
  db: Parameters<typeof buildApiApp>[0],
  readiness: Parameters<typeof buildApiApp>[1],
  options: Parameters<typeof buildApiApp>[2] = {},
) {
  const app = buildApiApp(db, readiness, { ...options, adminPassword: TEST_ADMIN_PASSWORD });
  const rawInject = app.inject.bind(app);
  let cookieHeader = '';
  let csrfToken = '';
  Object.defineProperty(app, 'inject', {
    configurable: true,
    value: async (request: TestInjectOptions) => {
      const path = request.url.split('?')[0]!;
      if (
        path !== '/healthz' &&
        path !== '/readyz' &&
        !/^\/api\/v1\/backup-reports\/[^/]+$/.test(path) &&
        !cookieHeader
      ) {
        const login = await rawInject({
          method: 'POST',
          url: '/api/v1/auth/login',
          payload: { password: TEST_ADMIN_PASSWORD },
        });
        const setCookies = login.headers['set-cookie'];
        const values = Array.isArray(setCookies) ? setCookies : [setCookies ?? ''];
        const session = values.find((value) => value.startsWith('nexus_session='));
        const csrf = values.find((value) => value.startsWith('nexus_csrf='));
        if (!session || !csrf) throw new Error('Test API authentication failed');
        cookieHeader = `${session.split(';')[0]}; ${csrf.split(';')[0]}`;
        csrfToken = csrf.split(';')[0]!.slice('nexus_csrf='.length);
      }
      if (
        !cookieHeader ||
        path === '/healthz' ||
        path === '/readyz' ||
        path.startsWith('/api/v1/backup-reports/')
      )
        return rawInject(request as never);
      const headers: Record<string, string> = { ...request.headers, cookie: cookieHeader };
      if (!['GET', 'HEAD', 'OPTIONS'].includes(request.method ?? 'GET'))
        headers['x-nexus-csrf'] = csrfToken;
      return rawInject({ ...request, headers } as never);
    },
  });
  return app;
}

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
      hostname: null,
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
      hostname: null,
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

  it('authenticates backup reports, validates payloads and returns idempotent responses', async () => {
    const token = 'fake-backup-report-token-long-enough-for-tests';
    const ingestReport = vi
      .fn()
      .mockResolvedValueOnce({ duplicate: false, jobId: 7 })
      .mockResolvedValueOnce({ duplicate: true, jobId: 7 });
    const app = buildApp({} as never, async () => undefined, {
      backupReportToken: token,
      ingestReport,
    });
    const now = new Date();
    const payload = {
      eventId: 'event-key-0001',
      attemptKey: 'nightly-20261011',
      status: 'success',
      startedAt: new Date(now.getTime() - 60_000).toISOString(),
      completedAt: new Date(now.getTime() - 30_000).toISOString(),
      eventAt: now.toISOString(),
      durationSeconds: 30,
      sizeBytes: 1024,
    };
    const unauthorized = await app.inject({
      method: 'POST',
      url: '/api/v1/backup-reports/nightly',
      payload,
    });
    expect(unauthorized.statusCode).toBe(401);
    expect(unauthorized.body).not.toContain(token);

    const invalid = await app.inject({
      method: 'POST',
      url: '/api/v1/backup-reports/nightly',
      headers: { 'x-nexus-backup-token': token },
      payload: { ...payload, eventAt: 'not-a-date' },
    });
    expect(invalid.statusCode).toBe(400);

    const submitted = await app.inject({
      method: 'POST',
      url: '/api/v1/backup-reports/nightly',
      headers: { 'x-nexus-backup-token': token },
      payload,
    });
    const duplicate = await app.inject({
      method: 'POST',
      url: '/api/v1/backup-reports/nightly',
      headers: { 'x-nexus-backup-token': token },
      payload,
    });
    expect(submitted.statusCode).toBe(202);
    expect(duplicate.statusCode).toBe(200);
    expect(ingestReport).toHaveBeenCalledTimes(2);
    expect(submitted.body).not.toContain(token);
    await app.close();
  });

  it('rejects unconfigured, weak and rate-limited backup reporting credentials', async () => {
    const payload = {
      eventId: 'event-key-0002',
      attemptKey: 'nightly',
      status: 'running',
      startedAt: new Date().toISOString(),
      completedAt: null,
      eventAt: new Date().toISOString(),
    };
    for (const token of ['', 'too-short']) {
      const app = buildApp({} as never, async () => undefined, { backupReportToken: token });
      const response = await app.inject({
        method: 'POST',
        url: '/api/v1/backup-reports/nightly',
        headers: { 'x-nexus-backup-token': token },
        payload,
      });
      expect(response.statusCode).toBe(503);
      await app.close();
    }
    const token = 'another-fake-token-long-enough-for-rate-limit-test';
    const app = buildApp({} as never, async () => undefined, {
      backupReportToken: token,
      reportsPerMinute: 1,
      ingestReport: async () => ({ duplicate: false, jobId: 1 }),
    });
    const request = () =>
      app.inject({
        method: 'POST',
        url: '/api/v1/backup-reports/nightly',
        headers: { 'x-nexus-backup-token': token },
        payload,
      });
    expect((await request()).statusCode).toBe(202);
    expect((await request()).statusCode).toBe(429);
    await app.close();
  });

  it('enforces the backup report body-size limit', async () => {
    const token = 'fake-token-for-oversize-report-test-long';
    const app = buildApp({} as never, async () => undefined, { backupReportToken: token });
    const response = await app.inject({
      method: 'POST',
      url: '/api/v1/backup-reports/nightly',
      headers: { 'x-nexus-backup-token': token },
      payload: { data: 'x'.repeat(9_000) },
    });
    expect(response.statusCode).toBe(413);
    expect(response.json().error.code).toBe('PAYLOAD_TOO_LARGE');
    await app.close();
  });

  it('exposes notification readiness without returning topic or credential values', async () => {
    vi.stubEnv('NTFY_CONFIGURED', 'true');
    vi.stubEnv('NTFY_AUTH_CONFIGURED', 'true');
    vi.stubEnv('NTFY_SERVER_URL', 'https://notify.example.invalid/private-proxy-path');
    vi.stubEnv('NTFY_TOPIC', 'fake-private-topic');
    vi.stubEnv('NTFY_TOKEN', 'fake-token-never-return-this');
    const emptySelect = {
      from: () => ({ where: () => ({ groupBy: async () => [] }) }),
    };
    const app = buildApp(
      {
        query: {
          backupJobs: { findMany: async () => [] },
          backupConditions: { findMany: async () => [] },
          logicalServices: { findMany: async () => [] },
        },
        select: () => emptySelect,
      } as never,
      async () => undefined,
    );
    const response = await app.inject({ method: 'GET', url: '/api/v1/backups' });
    expect(response.statusCode).toBe(200);
    expect(response.json().data).toMatchObject({
      notifications: {
        configured: true,
        serverUrl: 'https://notify.example.invalid',
        topicConfigured: true,
        authenticationConfigured: true,
      },
      notificationDelivery: { pending: 0, retrying: 0, unconfigured: 0, failed: 0 },
      jobs: [],
    });
    expect(response.body).not.toContain('fake-private-topic');
    expect(response.body).not.toContain('fake-token-never-return-this');
    expect(response.body).not.toContain('private-proxy-path');
    await app.close();
    vi.unstubAllEnvs();
  });

  it('creates and configures backup-job metadata without exposing reporting credentials', async () => {
    let stored: Record<string, unknown> | undefined;
    const db = {
      insert: () => ({
        values: (values: Record<string, unknown>) => ({
          returning: async () => {
            stored = {
              ...values,
              id: 9,
              sourceType: 'http_report',
              createdAt: new Date(),
              updatedAt: new Date(),
            };
            return [stored];
          },
        }),
      }),
      update: () => ({
        set: (values: Record<string, unknown>) => ({
          where: () => ({
            returning: async () => {
              stored = { ...stored, ...values, updatedAt: new Date() };
              return [stored];
            },
          }),
        }),
      }),
      transaction: async (callback: (tx: object) => Promise<unknown>) => callback(db),
    };
    const app = buildApp(db as never, async () => undefined, {
      backupReportToken: 'private-report-token-is-never-returned-by-the-api',
    });
    const created = await app.inject({
      method: 'POST',
      url: '/api/v1/backup-jobs',
      payload: { slug: 'daily-snapshot', name: 'Daily snapshot' },
    });
    expect(created.statusCode).toBe(201);
    expect(stored).toMatchObject({
      slug: 'daily-snapshot',
      expectedIntervalSeconds: null,
      gracePeriodSeconds: 3600,
      staleAfterSeconds: 86400,
    });

    const edited = await app.inject({
      method: 'PATCH',
      url: '/api/v1/backup-jobs/9',
      payload: { expectedIntervalSeconds: 86400, gracePeriodSeconds: 1800 },
    });
    expect(edited.statusCode).toBe(200);
    expect(stored).toMatchObject({ expectedIntervalSeconds: 86400, gracePeriodSeconds: 1800 });

    const renameSlug = await app.inject({
      method: 'PATCH',
      url: '/api/v1/backup-jobs/9',
      payload: { slug: 'renamed-job' },
    });
    expect(renameSlug.statusCode).toBe(400);
    expect(created.body).not.toContain('private-report-token-is-never-returned-by-the-api');
    await app.close();
  });

  it('validates network target requests before persistence', async () => {
    const db = {
      $count: async () => 0,
      insert: () => ({
        values: (values: Record<string, unknown>) => ({
          returning: async () => [
            { ...values, id: 14, createdAt: new Date(), updatedAt: new Date() },
          ],
        }),
      }),
    };
    const app = buildApp(db as never, async () => undefined);
    const invalid = await app.inject({
      method: 'POST',
      url: '/api/v1/network/targets',
      payload: {
        name: 'Invalid endpoint',
        targetType: 'http_endpoint',
        checkType: 'http',
        host: 'device.example.lan',
        url: 'file:///etc/passwd',
        expectedStatus: 200,
      },
    });
    expect(invalid.statusCode).toBe(400);
    const valid = await app.inject({
      method: 'POST',
      url: '/api/v1/network/targets',
      payload: {
        name: 'Test endpoint',
        targetType: 'tcp_service',
        checkType: 'tcp',
        host: '192.168.1.20',
        port: 443,
      },
    });
    expect(valid.statusCode).toBe(201);
    expect(valid.json().data).toMatchObject({
      id: 14,
      targetType: 'tcp_service',
      checkType: 'tcp',
      intervalSeconds: 60,
      timeoutMs: 3000,
    });
    await app.close();
  });
});
