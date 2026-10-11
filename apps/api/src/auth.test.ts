import { describe, expect, it } from 'vitest';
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
    const unauthenticatedWrite = await app.inject({
      method: 'POST',
      url: '/api/v1/services',
      payload: { name: 'unauthorized', url: 'https://example.test/health' },
    });
    expect(unauthenticatedWrite.statusCode).toBe(401);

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
  });
});
