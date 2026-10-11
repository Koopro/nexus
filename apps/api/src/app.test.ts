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
});
