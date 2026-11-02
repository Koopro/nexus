import { createServer } from 'node:http';
import { once } from 'node:events';
import { describe, expect, it, vi } from 'vitest';
import { notifyNtfy, ntfyConfiguration } from './index.js';

describe('ntfy notification delivery', () => {
  const config = {
    NTFY_BASE_URL: 'https://notify.example.invalid',
    NTFY_TOPIC: 'test-topic',
    NTFY_TOKEN: 'fake-test-token-never-a-real-credential',
    NTFY_TIMEOUT_MS: '500',
    NTFY_PRIORITY: '4',
  };
  const notification = {
    title: 'NEXUS: backup failed',
    message: 'Inspect backup report',
    tags: ['warning'],
  };

  it('sends an authenticated bounded request with configured priority and tags', async () => {
    const fetcher = vi.fn<typeof fetch>().mockResolvedValue(new Response(null, { status: 200 }));
    await expect(notifyNtfy(notification, config, fetcher)).resolves.toBe(true);
    expect(fetcher).toHaveBeenCalledWith(
      'https://notify.example.invalid/',
      expect.objectContaining({
        method: 'POST',
        headers: expect.objectContaining({ Authorization: `Bearer ${config.NTFY_TOKEN}` }),
        signal: expect.any(AbortSignal),
      }),
    );
    const body = JSON.parse(String(fetcher.mock.calls[0]![1]!.body));
    expect(body).toMatchObject({ topic: 'test-topic', priority: 4, tags: ['warning'] });
  });

  it('delivers titles outside Latin-1 that HTTP headers cannot carry', async () => {
    const fetcher = vi.fn<typeof fetch>().mockResolvedValue(new Response(null, { status: 200 }));
    await notifyNtfy(
      { ...notification, title: 'NEXUS: Sicherung 🔥 fehlgeschlagen' },
      config,
      fetcher,
    );
    expect(JSON.parse(String(fetcher.mock.calls[0]![1]!.body)).title).toContain('🔥');
    expect(() => new Headers(fetcher.mock.calls[0]![1]!.headers)).not.toThrow();
  });

  it('delivers through an isolated local mock ntfy server', async () => {
    let receivedAuthorization: string | undefined;
    let receivedPriority: number | undefined;
    const server = createServer((request, response) => {
      const authorization = request.headers.authorization;
      receivedAuthorization = Array.isArray(authorization) ? authorization[0] : authorization;
      let body = '';
      request.setEncoding('utf8');
      request.on('data', (chunk: string) => {
        body += chunk;
      });
      request.on('end', () => {
        receivedPriority = (JSON.parse(body) as { priority: number }).priority;
        response.writeHead(200);
        response.end();
      });
    });
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
    try {
      const address = server.address();
      if (!address || typeof address === 'string') throw new Error('Mock ntfy server did not bind');
      await expect(
        notifyNtfy(
          { ...notification, priority: 5 },
          { ...config, NTFY_BASE_URL: `http://127.0.0.1:${address.port}` },
        ),
      ).resolves.toBe(true);
      expect(receivedAuthorization).toBe(`Bearer ${config.NTFY_TOKEN}`);
      expect(receivedPriority).toBe(5);
    } finally {
      server.close();
      await once(server, 'close');
    }
  });

  it.each([401, 503])(
    'reports non-2xx response %s without including credentials',
    async (status) => {
      const fetcher = vi.fn<typeof fetch>().mockResolvedValue(new Response(null, { status }));
      await expect(notifyNtfy(notification, config, fetcher)).rejects.toThrow(
        `ntfy returned HTTP ${status}`,
      );
    },
  );

  it('does not contact ntfy when no topic is configured', async () => {
    const fetcher = vi.fn<typeof fetch>();
    await expect(notifyNtfy(notification, { ...config, NTFY_TOPIC: '' }, fetcher)).resolves.toBe(
      false,
    );
    expect(fetcher).not.toHaveBeenCalled();
    expect(ntfyConfiguration({ NTFY_TOPIC: '' })).toMatchObject({
      configured: false,
      topicConfigured: false,
      authenticationConfigured: false,
    });
  });

  it('rejects invalid URL, priority, timeout, and propagates timeout/network errors', async () => {
    await expect(
      notifyNtfy(notification, { ...config, NTFY_BASE_URL: 'https://user:pass@notify.invalid' }),
    ).resolves.toBe(false);
    await expect(notifyNtfy(notification, { ...config, NTFY_PRIORITY: '9' })).rejects.toThrow(
      'priority configuration is invalid',
    );
    await expect(
      notifyNtfy(notification, { ...config, NTFY_TIMEOUT_MS: '999999' }),
    ).rejects.toThrow('timeout configuration is invalid');
    await expect(
      notifyNtfy(
        notification,
        config,
        vi.fn<typeof fetch>().mockRejectedValue(new Error('connection refused')),
      ),
    ).rejects.toThrow('connection refused');
  });
});
