import { describe, expect, it } from 'vitest';
import { loadWorkerConfig } from './config.js';

const base = { DATABASE_URL: 'postgresql://user:password-secret@db:5432/nexus' };

describe('worker configuration', () => {
  it('accepts the minimal deployment and leaves integrations off', () => {
    expect(loadWorkerConfig(base)).toMatchObject({
      intervalMs: 60_000,
      collector: { url: undefined },
      maxInfrastructureAgeSeconds: 180,
    });
  });

  it('reports every problem by variable name and never echoes a value', () => {
    let message = '';
    try {
      loadWorkerConfig({
        DATABASE_URL: 'mysql://user:password-secret@db/nexus',
        NEXUS_COLLECTOR_URL: 'unix:///run/nexus-collector/collector.sock',
        NEXUS_COLLECTOR_TOKEN: 'short-token-value',
        NTFY_TOPIC: 'private-topic',
        NTFY_BASE_URL: 'https://user:ntfy-secret@notify.invalid',
        NTFY_PRIORITY: '9',
        NTFY_TIMEOUT_MS: '1',
      });
    } catch (error) {
      message = (error as Error).message;
    }
    for (const name of [
      'DATABASE_URL',
      'NEXUS_COLLECTOR_TOKEN',
      'NTFY_BASE_URL',
      'NTFY_PRIORITY',
      'NTFY_TIMEOUT_MS',
    ])
      expect(message).toContain(name);
    for (const secret of ['password-secret', 'short-token-value', 'ntfy-secret', 'private-topic'])
      expect(message).not.toContain(secret);
  });
});
