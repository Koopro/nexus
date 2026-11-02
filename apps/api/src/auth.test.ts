import { describe, expect, it } from 'vitest';
import { PassThrough } from 'node:stream';
import { buildApp } from './app.js';

const password = 'nexus-test-password-with-at-least-32-bytes';

describe('admin API authentication', () => {
  it('protects API reads and writes with a strict, signed session and CSRF token', async () => {
    const app = buildApp(
      {
        query: {
          services: {
            findMany: async () => [
              { url: 'https://operator:fake-password@example.test/health?token=fake-token' },
            ],
            findFirst: async () => ({
              id: 1,
              name: 'Legacy endpoint',
              url: 'https://operator:fake-password@example.test/health?token=fake-token',
            }),
          },
          healthObservations: {
            findMany: async () => [
              {
                errorMessage:
                  'fetch failed for https://operator:fake-password@example.test/health?token=fake-token',
              },
            ],
          },
          logicalServices: {
            findMany: async () => [
              { endpoint: 'https://operator:fake-password@example.test/?token=fake-token' },
            ],
          },
        },
        insert: () => ({
          values: (input: Record<string, unknown>) => ({
            returning: async () => [{ ...input, id: 1 }],
          }),
        }),
      } as never,
      async () => undefined,
      { adminPassword: password },
    );
    const unauthenticated = await app.inject({ method: 'GET', url: '/api/v1/services' });
    expect(unauthenticated.statusCode).toBe(401);
    expect(unauthenticated.json().error.code).toBe('UNAUTHORIZED');
    for (const cookie of [
      'nexus_session=malformed',
      'nexus_session=99999999999.not-a-signature; nexus_csrf=invalid',
    ]) {
      const rejected = await app.inject({
        method: 'GET',
        url: '/api/v1/services',
        headers: { cookie },
      });
      expect(rejected.statusCode).toBe(401);
    }
    const bootstrap = await app.inject({
      method: 'GET',
      url: '/api/v1/auth/session',
      headers: { cookie: 'nexus_session=malformed' },
    });
    expect(bootstrap.statusCode).toBe(200);
    expect(bootstrap.json().data.authenticated).toBe(false);
    const unauthenticatedWrite = await app.inject({
      method: 'POST',
      url: '/api/v1/services',
      payload: { name: 'unauthorized', url: 'https://example.test/health' },
    });
    expect(unauthenticatedWrite.statusCode).toBe(401);
    for (const [method, url] of [
      ['PATCH', '/api/v1/logical-services/1'],
      ['DELETE', '/api/v1/network/targets/1'],
      ['POST', '/api/v1/backup-jobs'],
      ['POST', '/api/v1/incidents/1/acknowledge'],
      ['PUT', '/api/v1/services'],
    ] as const) {
      const response = await app.inject({ method, url, payload: {} });
      expect(response.statusCode).toBe(401);
    }

    const invalidLogin = await app.inject({
      method: 'POST',
      url: '/api/v1/auth/login',
      payload: { password: 'incorrect' },
    });
    expect(invalidLogin.statusCode).toBe(401);

    const login = await app.inject({
      method: 'POST',
      url: '/api/v1/auth/login',
      payload: { password },
    });
    expect(login.statusCode).toBe(200);
    expect(login.body).not.toContain(password);
    const setCookie = login.headers['set-cookie'];
    const cookies = Array.isArray(setCookie) ? setCookie : setCookie ? [setCookie] : [];
    const sessionCookie = cookies.find((cookie) => cookie.startsWith('nexus_session='))!;
    const csrfCookie = cookies.find((cookie) => cookie.startsWith('nexus_csrf='))!;
    expect(sessionCookie).toContain('HttpOnly');
    expect(sessionCookie).toContain('SameSite=Strict');
    expect(csrfCookie).toContain('SameSite=Strict');
    const cookieHeader = `${sessionCookie.split(';')[0]}; ${csrfCookie.split(';')[0]}`;
    const csrfToken = csrfCookie.split(';')[0]!.slice('nexus_csrf='.length);
    const authenticatedRead = await app.inject({
      method: 'GET',
      url: '/api/v1/services',
      headers: { cookie: cookieHeader },
    });
    expect(authenticatedRead.statusCode).toBe(200);
    expect(authenticatedRead.json().data[0].url).toBe('https://example.test/health');
    const serviceDetail = await app.inject({
      method: 'GET',
      url: '/api/v1/services/1',
      headers: { cookie: cookieHeader },
    });
    expect(serviceDetail.json().data.url).toBe('https://example.test/health');
    expect(serviceDetail.json().data.history[0].errorMessage).toBe('Request failed');
    const logicalServices = await app.inject({
      method: 'GET',
      url: '/api/v1/logical-services',
      headers: { cookie: cookieHeader },
    });
    expect(logicalServices.json().data[0].endpoint).toBe('https://example.test/');

    const rejectedWrite = await app.inject({
      method: 'POST',
      url: '/api/v1/services',
      headers: { cookie: cookieHeader, 'x-nexus-csrf': 'incorrect' },
      payload: { name: 'test', url: 'https://example.test' },
    });
    expect(rejectedWrite.statusCode).toBe(403);
    expect(rejectedWrite.json().error.code).toBe('CSRF_REJECTED');

    const acceptedWrite = await app.inject({
      method: 'POST',
      url: '/api/v1/services',
      headers: { cookie: cookieHeader, 'x-nexus-csrf': csrfToken },
      payload: { name: 'test', url: 'https://example.test' },
    });
    expect(acceptedWrite.statusCode).toBe(201);

    const logout = await app.inject({
      method: 'POST',
      url: '/api/v1/auth/logout',
      headers: { cookie: cookieHeader, 'x-nexus-csrf': csrfToken },
    });
    expect(logout.statusCode).toBe(200);
    expect(logout.headers['set-cookie']).toEqual(
      expect.arrayContaining([expect.stringContaining('Max-Age=0')]),
    );
    const revokedSession = await app.inject({
      method: 'GET',
      url: '/api/v1/services',
      headers: { cookie: cookieHeader },
    });
    expect(revokedSession.statusCode).toBe(401);
    await app.close();
  });

  it('bounds repeated failed sign-in attempts', async () => {
    const app = buildApp({} as never, async () => undefined, { adminPassword: password });
    for (let attempt = 0; attempt < 10; attempt++) {
      const response = await app.inject({
        method: 'POST',
        url: '/api/v1/auth/login',
        payload: { password: 'wrong-password' },
      });
      expect(response.statusCode).toBe(401);
    }
    const rateLimited = await app.inject({
      method: 'POST',
      url: '/api/v1/auth/login',
      payload: { password: 'wrong-password' },
    });
    expect(rateLimited.statusCode).toBe(429);
    expect(rateLimited.headers['retry-after']).toBe('300');
    await app.close();

    const restarted = buildApp({} as never, async () => undefined, { adminPassword: password });
    const afterRestart = await restarted.inject({
      method: 'POST',
      url: '/api/v1/auth/login',
      payload: { password: 'wrong-password' },
    });
    expect(afterRestart.statusCode).toBe(401);
    await restarted.close();
  });

  it('isolates backup-report credentials and redacts request credentials from logs', async () => {
    const passwordSecret = 'nexus-test-password-with-at-least-32-bytes';
    const reportSecret = 'nexus-test-backup-report-token-not-real';
    const stream = new PassThrough();
    let logs = '';
    stream.on('data', (chunk: Buffer) => {
      logs += chunk.toString('utf8');
    });
    const app = buildApp({} as never, async () => undefined, {
      adminPassword: passwordSecret,
      backupReportToken: reportSecret,
      logStream: stream,
      ingestReport: async () => ({ duplicate: false, jobId: 1 }),
    });

    const login = await app.inject({
      method: 'POST',
      url: '/api/v1/auth/login',
      payload: { password: passwordSecret },
    });
    const setCookie = login.headers['set-cookie'];
    const cookies = Array.isArray(setCookie) ? setCookie : setCookie ? [setCookie] : [];
    const cookieHeader = cookies.map((cookie) => cookie.split(';')[0]).join('; ');
    const report = {
      eventId: 'm3a1-test-event',
      attemptKey: 'm3a1-test-attempt',
      status: 'success',
      startedAt: '2026-10-12T00:00:00.000Z',
      completedAt: '2026-10-12T00:00:10.000Z',
      eventAt: '2026-10-12T00:00:10.000Z',
    };

    const administratorOnly = await app.inject({
      method: 'POST',
      url: '/api/v1/backup-reports/test-job',
      headers: { cookie: cookieHeader },
      payload: report,
    });
    expect(administratorOnly.statusCode).toBe(401);

    const reportingTokenOnAdminRoute = await app.inject({
      method: 'GET',
      url: '/api/v1/services',
      headers: { 'x-nexus-backup-token': reportSecret },
    });
    expect(reportingTokenOnAdminRoute.statusCode).toBe(401);

    const acceptedReport = await app.inject({
      method: 'POST',
      url: '/api/v1/backup-reports/test-job',
      headers: { 'x-nexus-backup-token': reportSecret },
      payload: report,
    });
    expect(acceptedReport.statusCode).toBe(202);

    const health = await app.inject({ method: 'GET', url: '/healthz' });
    expect(health.statusCode).toBe(200);
    app.log.info(
      {
        req: {
          headers: { cookie: cookieHeader, 'x-nexus-backup-token': reportSecret },
          body: { password: passwordSecret },
        },
      },
      'synthetic credential redaction check',
    );
    const unavailableReadiness = buildApp(
      {} as never,
      async () => {
        throw new Error('database unavailable');
      },
      { adminPassword: passwordSecret },
    );
    const readiness = await unavailableReadiness.inject({ method: 'GET', url: '/readyz' });
    expect(readiness.statusCode).toBe(503);
    expect(readiness.body).not.toContain('database unavailable');
    await unavailableReadiness.close();
    await app.close();

    expect(logs).not.toContain(passwordSecret);
    expect(logs).not.toContain(reportSecret);
    expect(logs).toContain('incoming request');
  });

  it('requires a strong administrator password at startup and marks cookies Secure when configured', async () => {
    expect(() => buildApp({} as never, async () => undefined, { adminPassword: 'short' })).toThrow(
      /at least 32 bytes/,
    );

    const originalSecure = process.env.NEXUS_COOKIE_SECURE;
    process.env.NEXUS_COOKIE_SECURE = 'true';
    const app = buildApp({} as never, async () => undefined, { adminPassword: password });
    try {
      const login = await app.inject({
        method: 'POST',
        url: '/api/v1/auth/login',
        payload: { password },
      });
      const setCookie = login.headers['set-cookie'];
      const cookies = Array.isArray(setCookie) ? setCookie : setCookie ? [setCookie] : [];
      expect(cookies).toHaveLength(2);
      expect(cookies.every((cookie) => cookie.includes('Secure'))).toBe(true);
    } finally {
      await app.close();
      if (originalSecure === undefined) delete process.env.NEXUS_COOKIE_SECURE;
      else process.env.NEXUS_COOKIE_SECURE = originalSecure;
    }
  });
});
