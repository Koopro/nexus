import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { randomUUID } from 'node:crypto';
import { eq } from 'drizzle-orm';
import { Pool } from 'pg';
import { createDatabase, createService, recordObservation } from './index.js';
import * as schema from './schema.js';

const testDatabaseUrl = process.env.NEXUS_TEST_DATABASE_URL;
if (testDatabaseUrl) {
  const parsed = new URL(testDatabaseUrl);
  if (
    !['localhost', '127.0.0.1', '[::1]'].includes(parsed.hostname) ||
    !parsed.pathname.startsWith('/nexus_m3a_test')
  )
    throw new Error('NEXUS_TEST_DATABASE_URL must use a local database named nexus_m3a_test');
}

describe.skipIf(!testDatabaseUrl)('service notification outbox PostgreSQL integration', () => {
  const pool = new Pool({ connectionString: testDatabaseUrl });
  const db = createDatabase(pool);

  beforeAll(async () => {
    await pool.query('SELECT 1');
  });

  afterAll(async () => {
    await pool.end();
  });

  it('persists deduplicated failure and recovery notices with incident transitions', async () => {
    const service = await createService(db, {
      name: `outbox-test-${randomUUID()}`,
      description: '',
      url: 'https://example.test/health',
      intervalSeconds: 60,
      failureThreshold: 3,
      expectedStatus: 200,
      enabled: true,
    });

    try {
      await Promise.all(
        Array.from({ length: 4 }, () =>
          recordObservation(db, service.id, {
            status: 'unhealthy',
            errorMessage: 'Request failed',
          }),
        ),
      );

      const failed = await db.query.backupNotificationOutbox.findMany({
        where: eq(schema.backupNotificationOutbox.serviceId, service.id),
      });
      const incidents = await db.query.incidents.findMany({
        where: eq(schema.incidents.serviceId, service.id),
      });
      expect(failed).toHaveLength(1);
      expect(failed[0]).toMatchObject({
        eventType: 'service_failure',
        state: 'pending',
      });
      expect(incidents).toHaveLength(1);
      expect(incidents[0]!.state).toBe('open');

      await recordObservation(db, service.id, { status: 'healthy', statusCode: 200 });

      const notifications = await db.query.backupNotificationOutbox.findMany({
        where: eq(schema.backupNotificationOutbox.serviceId, service.id),
      });
      const recoveredIncident = await db.query.incidents.findFirst({
        where: eq(schema.incidents.serviceId, service.id),
      });
      expect(notifications.map(({ eventType }) => eventType).sort()).toEqual([
        'service_failure',
        'service_recovered',
      ]);
      expect(recoveredIncident!.state).toBe('resolved');
    } finally {
      await db.delete(schema.services).where(eq(schema.services.id, service.id));
    }
  });
});
