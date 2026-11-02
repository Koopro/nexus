import { describe, expect, it, vi } from 'vitest';
import { checkHttp } from './check.js';
import { checkDestination } from './network.js';

describe('checkHttp', () => {
  it('marks expected response as healthy', async () => {
    const result = await checkHttp(
      { url: 'https://test.local', expectedStatus: 200 },
      async () => 200,
    );
    expect(result.status).toBe('healthy');
  });
  it('records unexpected status without throwing', async () => {
    const result = await checkHttp(
      { url: 'https://test.local', expectedStatus: 200 },
      async () => 503,
    );
    expect(result).toMatchObject({ status: 'unhealthy', statusCode: 503 });
  });
  it('does not retain exception text that can contain a credential-bearing URL', async () => {
    const result = await checkHttp(
      { url: 'https://user:password@example.test/status', expectedStatus: 200 },
      vi
        .fn<(url: URL) => Promise<number>>()
        .mockRejectedValue(
          new TypeError('fetch failed for https://user:password@example.test/status?token=secret'),
        ),
    );

    expect(result.status).toBe('unhealthy');
    expect(result.errorMessage).toBe('Request failed');
    expect(JSON.stringify(result)).not.toMatch(/password|secret|user/);
  });

  it('classifies timeouts without exposing low-level error details', async () => {
    const result = await checkHttp(
      { url: 'https://example.test', expectedStatus: 200 },
      vi.fn<(url: URL) => Promise<number>>().mockRejectedValue(new Error('PROBE_TIMEOUT')),
    );

    expect(result.errorMessage).toBe('Request timed out');
  });

  it.each([
    'http://db:5432/',
    'http://api:3001/healthz',
    'http://localhost:8080/',
    'http://127.0.0.1:8080/',
    'http://169.254.169.254/latest/meta-data/',
    'http://[::1]/',
    'http://host.docker.internal/',
  ])('refuses internal destination %s without contacting it', async (url) => {
    await expect(checkDestination(new URL(url), 100)).rejects.toThrow('TARGET_POLICY_BLOCKED');
    const result = await checkHttp({ url, expectedStatus: 200 });
    expect(result).toMatchObject({
      status: 'unhealthy',
      errorMessage: 'Destination blocked by policy',
    });
  });
});
