import { afterEach, describe, expect, it } from 'vitest';
import { buildCollectorApp } from './app.js';

const host = {
  cpuPercent: 10,
  memoryTotalBytes: 100,
  memoryAvailableBytes: 50,
  diskTotalBytes: 100,
  diskAvailableBytes: 40,
  uptimeSeconds: 20,
  networkRxBytes: 1,
  networkTxBytes: 2,
};

describe('collector API', () => {
  let close: (() => Promise<void>) | undefined;
  afterEach(async () => {
    await close?.();
    close = undefined;
  });

  it('keeps liveness public, requires a bearer token, and reports Docker failures separately', async () => {
    const app = buildCollectorApp({
      token: 'collector-test-token-with-at-least-32-bytes',
      hostname: 'test-host',
      collectHost: async () => host,
      listContainers: async () => {
        throw new Error('Docker unavailable');
      },
    });
    close = () => app.close();

    const health = await app.inject({ method: 'GET', url: '/healthz' });
    expect(health.statusCode).toBe(200);

    const unauthorized = await app.inject({ method: 'GET', url: '/v1/snapshot' });
    expect(unauthorized.statusCode).toBe(401);

    const response = await app.inject({
      method: 'GET',
      url: '/v1/snapshot',
      headers: { authorization: 'Bearer collector-test-token-with-at-least-32-bytes' },
    });
    expect(response.statusCode).toBe(200);
    expect(response.json()).toMatchObject({
      hostname: 'test-host',
      host,
      docker: { available: false, containers: [] },
    });

    const wrongToken = await app.inject({
      method: 'GET',
      url: '/v1/snapshot',
      headers: { authorization: 'Bearer wrong-test-token-with-at-least-32-bytes' },
    });
    expect(wrongToken.statusCode).toBe(401);
  }, 30_000);

  it('rejects a weak token before creating a server', () => {
    expect(() => buildCollectorApp({ token: '' })).toThrow('at least 32 bytes');
    expect(() => buildCollectorApp({ token: 'short' })).toThrow('at least 32 bytes');
  });
});
