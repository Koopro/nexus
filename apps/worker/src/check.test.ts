import { describe, expect, it, vi } from 'vitest';
import { checkHttp } from './check.js';

describe('checkHttp', () => {
  it('marks expected response as healthy', async () => {
    const result = await checkHttp(
      { url: 'https://test.local', expectedStatus: 200 },
      async () => new Response('', { status: 200 }),
    );
    expect(result.status).toBe('healthy');
  });
  it('records unexpected status without throwing', async () => {
    const result = await checkHttp(
      { url: 'https://test.local', expectedStatus: 200 },
      async () => new Response('', { status: 503 }),
    );
    expect(result).toMatchObject({ status: 'unhealthy', statusCode: 503 });
  });
  it('does not retain exception text that can contain a credential-bearing URL', async () => {
    const result = await checkHttp(
      { url: 'https://user:password@example.test/status', expectedStatus: 200 },
      vi
        .fn<typeof fetch>()
        .mockRejectedValue(
          new TypeError('fetch failed for https://user:password@example.test/status?token=secret'),
        ),
    );

    expect(result.status).toBe('unhealthy');
    expect(result.errorMessage).toBe('Request failed');
    expect(JSON.stringify(result)).not.toMatch(/password|secret|user/);
  });

  it('classifies timeouts without exposing low-level error details', async () => {
    const timeout = new DOMException(
      'timed out at https://example.test?token=secret',
      'TimeoutError',
    );
    const result = await checkHttp(
      { url: 'https://example.test', expectedStatus: 200 },
      vi.fn<typeof fetch>().mockRejectedValue(timeout),
    );

    expect(result.errorMessage).toBe('Request timed out');
    expect(JSON.stringify(result)).not.toContain('secret');
  });
});
