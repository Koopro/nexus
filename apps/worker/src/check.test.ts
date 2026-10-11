import { describe, expect, it } from 'vitest';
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
});
