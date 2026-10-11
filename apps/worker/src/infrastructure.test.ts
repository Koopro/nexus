import { describe, expect, it } from 'vitest';
import { collectInfrastructure } from './infrastructure.js';

const snapshot = {
  collectedAt: '2026-10-11T10:00:00.000Z',
  host: {
    cpuPercent: 10,
    memoryTotalBytes: 100,
    memoryAvailableBytes: 50,
    diskTotalBytes: 100,
    diskAvailableBytes: 40,
    uptimeSeconds: 20,
    networkRxBytes: 1,
    networkTxBytes: 2,
  },
  docker: { available: true, containers: [] },
};
describe('infrastructure collection', () => {
  it('does nothing until a collector is explicitly configured', async () => {
    await expect(
      collectInfrastructure({}, async () => {
        throw new Error('not called');
      }),
    ).resolves.toEqual({ attempted: false });
  });
  it('validates and persists a bounded collector response', async () => {
    const saved: unknown[] = [];
    const result = await collectInfrastructure(
      { url: 'http://127.0.0.1:3010', token: 'test-token' },
      async (value) => {
        saved.push(value);
      },
      async (url, init) => {
        expect(url.toString()).toBe('http://127.0.0.1:3010/v1/snapshot');
        expect(init?.redirect).toBe('error');
        expect(init?.headers).toEqual({ authorization: 'Bearer test-token' });
        return new Response(JSON.stringify(snapshot), { status: 200 });
      },
    );
    expect(result.attempted).toBe(true);
    expect(saved).toEqual([snapshot]);
  });
  it('requires an authenticated HTTP(S) endpoint', async () => {
    const persist = async () => undefined;
    await expect(collectInfrastructure({ url: 'http://collector:3010' }, persist)).rejects.toThrow(
      'NEXUS_COLLECTOR_TOKEN is required',
    );
    await expect(
      collectInfrastructure({ url: 'file:///etc/passwd', token: 'token' }, persist),
    ).rejects.toThrow('must use HTTPS');
    await expect(
      collectInfrastructure({ url: 'http://user:pass@collector/', token: 'token' }, persist),
    ).rejects.toThrow('must use HTTPS');
    await expect(
      collectInfrastructure({ url: 'http://collector:3010', token: 'token' }, persist),
    ).rejects.toThrow('must use HTTPS');
    await expect(
      collectInfrastructure({ url: 'https://collector.example/internal', token: 'token' }, persist),
    ).rejects.toThrow('must use HTTPS');
  });
});
