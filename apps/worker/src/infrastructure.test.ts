import { createServer } from 'node:http';
import { once } from 'node:events';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { collectInfrastructure, fetchCollectorSocket } from './infrastructure.js';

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
    expect(saved).toEqual([{ ...snapshot, hostname: null }]);
  });
  it('reads a Unix socket collector without any network route', async () => {
    const saved: unknown[] = [];
    await collectInfrastructure(
      { url: 'unix:///run/nexus-collector/collector.sock', token: 'test-token' },
      async (value) => {
        saved.push(value);
      },
      undefined,
      async (socketPath, token) => {
        expect(socketPath).toBe('/run/nexus-collector/collector.sock');
        expect(token).toBe('test-token');
        return snapshot;
      },
    );
    expect(saved).toHaveLength(1);
  });

  it('never lets a host clock ahead of the worker keep samples fresh', async () => {
    const future = new Date(Date.now() + 86_400_000).toISOString();
    const saved: Array<{ collectedAt: string }> = [];
    await collectInfrastructure(
      { url: 'http://127.0.0.1:3010', token: 'test-token' },
      async (value) => {
        saved.push(value);
      },
      async () => new Response(JSON.stringify({ ...snapshot, collectedAt: future })),
    );
    expect(Date.parse(saved[0]!.collectedAt)).toBeLessThanOrEqual(Date.now());
  });

  it.skipIf(process.platform === 'win32')('talks HTTP over a real Unix socket', async () => {
    const directory = await mkdtemp(join(tmpdir(), 'nexus-collector-'));
    const socketPath = join(directory, 'collector.sock');
    const server = createServer((request, response) => {
      response.statusCode = request.headers.authorization === 'Bearer test-token' ? 200 : 401;
      response.end(JSON.stringify(snapshot));
    });
    server.listen(socketPath);
    await once(server, 'listening');
    try {
      await expect(fetchCollectorSocket(socketPath, 'test-token')).resolves.toEqual(snapshot);
      await expect(fetchCollectorSocket(socketPath, 'wrong')).rejects.toThrow('COLLECTOR_HTTP_401');
    } finally {
      server.close();
      await rm(directory, { recursive: true, force: true });
    }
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
