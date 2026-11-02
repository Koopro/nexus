import { describe, expect, it, vi } from 'vitest';
import { createServer } from 'node:http';
import { once } from 'node:events';
import { checkNetworkTarget, isProbeAddressAllowed, requestPinnedHttp } from './network.js';

describe('network probe address policy', () => {
  it('permits explicit private and public hosts but rejects local, reserved and mapped loopback IPs', () => {
    expect(isProbeAddressAllowed('192.168.1.20')).toBe(true);
    expect(isProbeAddressAllowed('10.0.0.1')).toBe(true);
    expect(isProbeAddressAllowed('1.1.1.1')).toBe(true);
    expect(isProbeAddressAllowed('127.0.0.1')).toBe(false);
    expect(isProbeAddressAllowed('169.254.1.1')).toBe(false);
    expect(isProbeAddressAllowed('224.0.0.1')).toBe(false);
    expect(isProbeAddressAllowed('192.0.2.1')).toBe(false);
    expect(isProbeAddressAllowed('::1')).toBe(false);
    expect(isProbeAddressAllowed('fe80::1')).toBe(false);
    expect(isProbeAddressAllowed('::ffff:7f00:1')).toBe(false);
  });

  it('connects to a validated, pinned address and records latency without application data', async () => {
    const connect = vi.fn().mockResolvedValue(undefined);
    let clock = 100;
    const result = await checkNetworkTarget(
      {
        checkType: 'tcp',
        host: 'switch.example.lan',
        url: null,
        port: 443,
        resolver: null,
        expectedStatus: null,
        timeoutMs: 1000,
      },
      {
        lookup: async () => [{ address: '192.168.1.20', family: 4 }],
        connect,
        now: () => (clock += 5),
      },
    );
    expect(result).toEqual({
      status: 'healthy',
      latencyMs: 5,
      statusCode: null,
      errorCode: null,
    });
    expect(connect).toHaveBeenCalledWith({ address: '192.168.1.20', family: 4 }, 443, 1000);
  });

  it('rejects mixed DNS answers and NEXUS administration ports before connecting', async () => {
    const connect = vi.fn();
    const mixed = await checkNetworkTarget(
      {
        checkType: 'tcp',
        host: 'rebound.example',
        url: null,
        port: 443,
        resolver: null,
        expectedStatus: null,
        timeoutMs: 500,
      },
      {
        lookup: async () => [
          { address: '192.168.1.2', family: 4 },
          { address: '127.0.0.1', family: 4 },
        ],
        connect,
      },
    );
    expect(mixed.errorCode).toBe('TARGET_POLICY_BLOCKED');
    const admin = await checkNetworkTarget({
      checkType: 'tcp',
      host: '192.168.1.2',
      url: null,
      port: 5432,
      resolver: null,
      expectedStatus: null,
      timeoutMs: 500,
    });
    expect(admin.errorCode).toBe('TARGET_POLICY_BLOCKED');
    expect(connect).not.toHaveBeenCalled();
  });

  it('uses only the configured DNS query/resolver and turns lookup failures into bounded results', async () => {
    const resolveDns = vi.fn().mockResolvedValue(true);
    const result = await checkNetworkTarget(
      {
        checkType: 'dns',
        host: 'service.example.lan',
        url: null,
        port: null,
        resolver: '192.168.1.53',
        expectedStatus: null,
        timeoutMs: 750,
      },
      {
        resolveDns,
        now: (() => {
          let value = 0;
          return () => (value += 10);
        })(),
      },
    );
    expect(result.status).toBe('healthy');
    expect(resolveDns).toHaveBeenCalledWith('service.example.lan', '192.168.1.53', 750);

    const failed = await checkNetworkTarget(
      {
        checkType: 'dns',
        host: 'bad.example.lan',
        url: null,
        port: null,
        resolver: null,
        expectedStatus: null,
        timeoutMs: 750,
      },
      {
        resolveDns: async () => {
          throw new Error('PROBE_TIMEOUT');
        },
      },
    );
    expect(failed).toMatchObject({ status: 'unreachable', errorCode: 'PROBE_TIMEOUT' });
  });

  it('stores only classified probe errors, not resolver diagnostics or target names', async () => {
    const lookupError = Object.assign(
      new Error('getaddrinfo ENOTFOUND private-device-name.example'),
      { code: 'ENOTFOUND' },
    );
    const result = await checkNetworkTarget(
      {
        checkType: 'tcp',
        host: 'private-device-name.example',
        url: null,
        port: 443,
        resolver: null,
        expectedStatus: null,
        timeoutMs: 500,
      },
      { lookup: async () => Promise.reject(lookupError) },
    );
    expect(result.errorCode).toBe('DNS_NO_ANSWER');
    expect(JSON.stringify(result)).not.toContain('private-device-name');
  });

  it('treats an HTTP redirect or unexpected status as degraded and never follows it', async () => {
    const requestHttp = vi.fn().mockResolvedValue(302);
    const result = await checkNetworkTarget(
      {
        checkType: 'http',
        host: 'device.example.lan',
        url: 'https://device.example.lan/status',
        port: null,
        resolver: null,
        expectedStatus: 200,
        timeoutMs: 1000,
      },
      {
        lookup: async () => [{ address: '192.168.1.30', family: 4 }],
        requestHttp,
      },
    );
    expect(result).toMatchObject({
      status: 'degraded',
      statusCode: 302,
      errorCode: 'UNEXPECTED_HTTP_STATUS',
    });
    expect(requestHttp).toHaveBeenCalledTimes(1);
  });

  it('blocks configured NEXUS administration ports before sending HTTP requests', async () => {
    const requestHttp = vi.fn();
    const result = await checkNetworkTarget(
      {
        checkType: 'http',
        host: 'device.example.lan',
        url: 'http://device.example.lan:3000/status',
        port: null,
        resolver: null,
        expectedStatus: 200,
        timeoutMs: 1000,
      },
      {
        lookup: async () => [{ address: '192.168.1.30', family: 4 }],
        requestHttp,
      },
    );
    expect(result.errorCode).toBe('TARGET_POLICY_BLOCKED');
    expect(requestHttp).not.toHaveBeenCalled();
  });

  it('uses HEAD and does not follow redirects against an isolated local mock server', async () => {
    let requests = 0;
    let method = '';
    const server = createServer((request, response) => {
      requests += 1;
      method = request.method ?? '';
      response.writeHead(302, { Location: '/elsewhere' });
      response.end();
    });
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
    try {
      const address = server.address();
      if (!address || typeof address === 'string') throw new Error('Mock server did not bind');
      await expect(
        requestPinnedHttp(
          new URL(`http://127.0.0.1:${address.port}/status`),
          [{ address: '127.0.0.1', family: 4 }],
          1000,
        ),
      ).resolves.toBe(302);
      expect(method).toBe('HEAD');
      expect(requests).toBe(1);

      // A hostname goes through the pinned lookup, which an IP literal skips.
      await expect(
        requestPinnedHttp(
          new URL(`http://monitored-host.invalid:${address.port}/status`),
          [{ address: '127.0.0.1', family: 4 }],
          1000,
          'GET',
        ),
      ).resolves.toBe(302);
      expect(method).toBe('GET');

      // A dead first address must not hide a reachable second one.
      await expect(
        requestPinnedHttp(
          new URL(`http://monitored-host.invalid:${address.port}/status`),
          [
            { address: '127.0.0.2', family: 4 },
            { address: '127.0.0.1', family: 4 },
          ],
          1000,
        ),
      ).resolves.toBe(302);
    } finally {
      server.close();
      await once(server, 'close');
    }
  });
});
