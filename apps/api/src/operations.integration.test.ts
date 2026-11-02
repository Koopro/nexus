import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { randomUUID } from 'node:crypto';
import type { FastifyInstance } from 'fastify';
import { createDatabase, createPool, recordObservation } from '@nexus/database';
import { describeWithDatabase, testDatabaseUrl } from '@nexus/database/test-database';
import { buildApp } from './app.js';

const password = 'nexus-test-password-with-at-least-32-bytes';
const databaseUrl = testDatabaseUrl();

describeWithDatabase('operations API against PostgreSQL', () => {
  const pool = createPool(databaseUrl);
  const db = createDatabase(pool);
  const suffix = randomUUID().slice(0, 8);
  let app: FastifyInstance;
  let headers: Record<string, string>;

  beforeAll(async () => {
    app = buildApp(db, async () => undefined, { adminPassword: password });
    const login = await app.inject({
      method: 'POST',
      url: '/api/v1/auth/login',
      payload: { password },
    });
    const cookies = login.headers['set-cookie'] as string[];
    const pairs = cookies.map((cookie) => cookie.split(';')[0]!);
    headers = {
      cookie: pairs.join('; '),
      'x-nexus-csrf': pairs.find((pair) => pair.startsWith('nexus_csrf='))!.split('=')[1]!,
    };
  });

  afterAll(async () => {
    await app.close();
    await pool.end();
  });

  const call = (method: 'GET' | 'POST' | 'PATCH' | 'DELETE', url: string, payload?: object) =>
    app.inject({ method, url, headers, ...(payload ? { payload } : {}) });

  it('runs the service and incident lifecycle through the API', async () => {
    const created = await call('POST', '/api/v1/services', {
      name: `api-${suffix}`,
      url: 'https://example.test/health',
      failureThreshold: 1,
    });
    expect(created.statusCode).toBe(201);
    const service = created.json().data;
    expect(service.status).toBe('pending');

    await recordObservation(db, service.id, {
      status: 'unhealthy',
      errorMessage: 'Request failed',
    });

    const open = (await call('GET', '/api/v1/incidents?state=open&limit=200')).json();
    const incident = open.data.find(
      (item: { subject: { id: number } }) => item.subject.id === service.id,
    );
    expect(incident).toMatchObject({ state: 'open', severity: 'critical' });

    const acknowledged = await call('POST', `/api/v1/incidents/${incident.id}/acknowledge`, {
      actor: 'operator',
      note: 'investigating',
    });
    expect(acknowledged.statusCode).toBe(200);

    const detail = await call('GET', `/api/v1/incidents/${incident.id}`);
    expect(detail.json().data).toMatchObject({
      acknowledgedBy: 'operator',
      notifications: [{ eventType: 'service_failure', state: 'pending' }],
    });

    const overview = (await call('GET', '/api/v1/overview')).json().data;
    expect(overview.incidents.open).toBeGreaterThanOrEqual(1);
    expect(overview.health.state).toBe('critical');
    expect(overview.recentChanges.map((item: { kind: string }) => item.kind)).toContain('opened');

    const notifications = (await call('GET', '/api/v1/notifications?limit=5')).json().data;
    expect(notifications.summary.pending).toBeGreaterThanOrEqual(1);
    expect(JSON.stringify(notifications)).not.toContain('topic":"');

    expect((await call('POST', `/api/v1/incidents/${incident.id}/resolve`, {})).statusCode).toBe(
      200,
    );
    expect((await call('POST', `/api/v1/incidents/${incident.id}/resolve`, {})).statusCode).toBe(
      404,
    );
    const resolved = (await call('GET', `/api/v1/incidents?state=resolved&limit=1`)).json();
    expect(resolved.data[0]).toMatchObject({ id: incident.id, resolvedReason: 'operator' });

    const disabled = await call('PATCH', `/api/v1/services/${service.id}`, { enabled: false });
    expect(disabled.json().data.status).toBe('disabled');
    expect((await call('DELETE', `/api/v1/services/${service.id}`)).statusCode).toBe(200);
    expect((await call('DELETE', `/api/v1/services/${service.id}`)).statusCode).toBe(404);
  });

  it('serves every read model from real rows through its response contract', async () => {
    const created = await call('POST', '/api/v1/network/targets', {
      name: `contract-${suffix}`,
      targetType: 'tcp_service',
      checkType: 'tcp',
      host: '192.168.1.10',
      port: 443,
    });
    expect(created.statusCode).toBe(201);
    await pool.query(`UPDATE network_targets SET check_started_at = now() WHERE id = $1`, [
      created.json().data.id,
    ]);
    const job = await call('POST', '/api/v1/backup-jobs', {
      slug: `contract-${suffix}`,
      name: 'Contract job',
    });
    expect(job.statusCode).toBe(201);
    const service = await call('POST', '/api/v1/logical-services', {
      slug: `contract-${suffix}`,
      name: 'Contract service',
    });
    expect(service.statusCode).toBe(201);
    for (const url of [
      '/api/v1/overview',
      '/api/v1/network/overview',
      '/api/v1/network/targets',
      '/api/v1/backups',
      '/api/v1/backup-jobs',
      '/api/v1/topology',
      '/api/v1/infrastructure/overview',
      '/api/v1/incidents',
      '/api/v1/notifications',
      '/api/v1/system/status',
      '/api/v1/services',
      '/api/v1/logical-services',
    ]) {
      const response = await call('GET', url);
      expect(response.statusCode, `${url}: ${response.body.slice(0, 200)}`).toBe(200);
    }
    const targets = (await call('GET', '/api/v1/network/targets')).json().data;
    expect(JSON.stringify(targets)).not.toContain('checkStartedAt');
    await call('DELETE', `/api/v1/network/targets/${created.json().data.id}`);
    await call('DELETE', `/api/v1/logical-services/${service.json().data.id}`);
    await pool.query('DELETE FROM backup_jobs WHERE id = $1', [job.json().data.id]);
  });

  it('reports a duplicate name as a conflict through the wrapped driver error', async () => {
    const name = `duplicate-${suffix}`;
    const payload = { name, url: 'https://example.test/health' };
    const first = await call('POST', '/api/v1/services', payload);
    expect(first.statusCode).toBe(201);
    const second = await call('POST', '/api/v1/services', payload);
    expect(second.statusCode).toBe(409);
    expect(second.json().error.code).toBe('CONFLICT');
    await call('DELETE', `/api/v1/services/${first.json().data.id}`);
  });

  it('pages incidents with a stable cursor and rejects invalid queries', async () => {
    const invalid = await call('GET', '/api/v1/incidents?limit=100000');
    expect(invalid.statusCode).toBe(400);
    const first = (await call('GET', '/api/v1/incidents?limit=1')).json();
    if (first.nextBefore) {
      const second = (
        await call('GET', `/api/v1/incidents?limit=1&before=${first.nextBefore}`)
      ).json();
      expect(second.data[0].id).toBeLessThan(first.data[0].id);
    }
  });

  it('reports system status without exposing secret values', async () => {
    process.env.NTFY_TOKEN = 'never-return-this-ntfy-token';
    process.env.NTFY_TOPIC = 'never-return-this-topic';
    try {
      const response = await call('GET', '/api/v1/system/status');
      expect(response.statusCode).toBe(200);
      const status = response.json().data;
      expect(status.migrations.applied).toBeGreaterThanOrEqual(8);
      expect(status.notifications.topicConfigured).toBe(true);
      expect(response.body).not.toContain('never-return-this');
      expect(response.body).not.toContain(password);
    } finally {
      delete process.env.NTFY_TOKEN;
      delete process.env.NTFY_TOPIC;
    }
  });
});

describe('API error contract', () => {
  it('answers malformed JSON and unsupported media as client errors', async () => {
    const app = buildApp({} as never, async () => undefined, { adminPassword: password });
    const malformed = await app.inject({
      method: 'POST',
      url: '/api/v1/auth/login',
      headers: { 'content-type': 'application/json' },
      payload: '{not-json',
    });
    expect(malformed.statusCode).toBe(400);
    expect(malformed.json().error.code).toBe('BAD_REQUEST');
    const media = await app.inject({
      method: 'POST',
      url: '/api/v1/auth/login',
      headers: { 'content-type': 'application/xml' },
      payload: '<a/>',
    });
    expect(media.statusCode).toBe(415);
    await app.close();
  });

  it('requires a session for every new operations route', async () => {
    const app = buildApp({} as never, async () => undefined, { adminPassword: password });
    for (const [method, url] of [
      ['GET', '/api/v1/overview'],
      ['GET', '/api/v1/system/status'],
      ['GET', '/api/v1/notifications'],
      ['GET', '/api/v1/incidents/1'],
      ['POST', '/api/v1/incidents/1/resolve'],
      ['PATCH', '/api/v1/services/1'],
      ['DELETE', '/api/v1/services/1'],
    ] as const) {
      expect((await app.inject({ method, url })).statusCode, url).toBe(401);
    }
    await app.close();
  });
});
