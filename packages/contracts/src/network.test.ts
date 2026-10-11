import { describe, expect, it } from 'vitest';
import { isNetworkAddressAllowed, networkTargetInputSchema } from './index.js';

const tcpTarget = {
  name: 'Office switch',
  targetType: 'network_device',
  checkType: 'tcp',
  host: '192.168.1.20',
  port: 443,
};

describe('network target contract', () => {
  it('applies an explicit address policy while permitting homelab-private ranges', () => {
    expect(isNetworkAddressAllowed('192.168.1.1')).toBe(true);
    expect(isNetworkAddressAllowed('10.0.0.1')).toBe(true);
    expect(isNetworkAddressAllowed('172.20.0.1')).toBe(true);
    expect(isNetworkAddressAllowed('127.0.0.1')).toBe(false);
    expect(isNetworkAddressAllowed('169.254.1.1')).toBe(false);
    expect(isNetworkAddressAllowed('224.0.0.1')).toBe(false);
    expect(isNetworkAddressAllowed('192.0.2.10')).toBe(false);
    expect(isNetworkAddressAllowed('192.88.99.1')).toBe(false);
    expect(isNetworkAddressAllowed('::1')).toBe(false);
    expect(isNetworkAddressAllowed('fec0::1')).toBe(false);
    expect(isNetworkAddressAllowed('2002:7f00:1::1')).toBe(false);
    expect(isNetworkAddressAllowed('2001:0:4136:e378:8000:63bf:3fff:fdd2')).toBe(false);
    expect(isNetworkAddressAllowed('2001:2::1')).toBe(false);
    expect(isNetworkAddressAllowed('64:ff9b::c0a8:101')).toBe(false);
    expect(isNetworkAddressAllowed('[::ffff:7f00:1]')).toBe(false);
    expect(isNetworkAddressAllowed('::ffff:127.0.0.1')).toBe(false);
    expect(isNetworkAddressAllowed('::ffff:192.168.1.20')).toBe(true);
  });

  it('accepts an explicit TCP target with bounded defaults', () => {
    expect(networkTargetInputSchema.parse(tcpTarget)).toMatchObject({
      intervalSeconds: 60,
      timeoutMs: 3000,
      staleAfterSeconds: 180,
      failureThreshold: 3,
      recoveryThreshold: 1,
    });
  });

  it.each([
    { ...tcpTarget, host: 'https://example.test' },
    { ...tcpTarget, host: 'host.example.test:443' },
    { ...tcpTarget, host: '192.168.999.1' },
    { ...tcpTarget, port: 65536 },
    { ...tcpTarget, port: 0 },
    { ...tcpTarget, intervalSeconds: 1 },
  ])('rejects malformed target configuration %#', (input) => {
    expect(networkTargetInputSchema.safeParse(input).success).toBe(false);
  });

  it('requires a matching credential-free HTTP(S) URL and expected status', () => {
    const valid = networkTargetInputSchema.safeParse({
      name: 'Router web endpoint',
      targetType: 'http_endpoint',
      checkType: 'http',
      host: 'router.example.lan',
      url: 'https://router.example.lan/status',
      expectedStatus: 200,
    });
    expect(valid.success).toBe(true);

    for (const url of [
      'file:///etc/passwd',
      'https://user:password@router.example.lan/status',
      'https://other.example.lan/status',
      'https://router.example.lan/status?token=not-real',
      'https://router.example.lan/status#fragment',
    ]) {
      expect(
        networkTargetInputSchema.safeParse({
          name: 'bad',
          targetType: 'http_endpoint',
          checkType: 'http',
          host: 'router.example.lan',
          url,
          expectedStatus: 200,
        }).success,
      ).toBe(false);
    }
    const credentialUrl = new URL('https://router.example.lan/status');
    credentialUrl.username = 'operator';
    credentialUrl.password = 'fake-secret';
    expect(
      networkTargetInputSchema.safeParse({
        name: 'bad credentials',
        targetType: 'http_endpoint',
        checkType: 'http',
        host: 'router.example.lan',
        url: credentialUrl.toString(),
        expectedStatus: 200,
      }).success,
    ).toBe(false);
  });

  it('rejects mismatched target/check types and invalid DNS resolver addresses', () => {
    expect(
      networkTargetInputSchema.safeParse({
        name: 'Web',
        targetType: 'http_endpoint',
        checkType: 'tcp',
        host: 'example.test',
        port: 443,
      }).success,
    ).toBe(false);
    expect(
      networkTargetInputSchema.safeParse({
        name: 'Local',
        targetType: 'gateway',
        checkType: 'tcp',
        host: '127.0.0.1',
        port: 443,
      }).success,
    ).toBe(false);
    expect(
      networkTargetInputSchema.safeParse({
        name: 'DNS literal',
        targetType: 'dns_resolver',
        checkType: 'dns',
        host: '1.1.1.1',
      }).success,
    ).toBe(false);
    expect(
      networkTargetInputSchema.safeParse({
        name: 'DNS',
        targetType: 'dns_resolver',
        checkType: 'dns',
        host: 'example.test',
        resolver: '999.999.1.1',
      }).success,
    ).toBe(false);
  });
});
