import { and, desc, eq, lt, sql } from 'drizzle-orm';
import type {
  NotificationDeliverySummary,
  NotificationListQuery,
  NotificationRecord,
} from '@nexus/contracts';
import type { Database } from './index.js';
import * as schema from './schema.js';

export async function notificationSummary(db: Database): Promise<NotificationDeliverySummary> {
  const rows = await db
    .select({
      state: schema.backupNotificationOutbox.state,
      count: sql<number>`count(*)::integer`,
    })
    .from(schema.backupNotificationOutbox)
    .groupBy(schema.backupNotificationOutbox.state);
  const summary = { pending: 0, retrying: 0, unconfigured: 0, sent: 0, failed: 0 };
  for (const { state, count } of rows)
    if (state in summary) summary[state as keyof typeof summary] = count;
  return summary;
}

export async function listNotifications(db: Database, query: Partial<NotificationListQuery> = {}) {
  const limit = query.limit ?? 50;
  const { backupNotificationOutbox: outbox } = schema;
  const rows = await db.query.backupNotificationOutbox.findMany({
    where: and(
      query.state ? eq(outbox.state, query.state) : undefined,
      query.before ? lt(outbox.id, query.before) : undefined,
    ),
    orderBy: [desc(outbox.id)],
    limit: limit + 1,
  });
  const page = rows.slice(0, limit);
  return {
    records: page.map((row): NotificationRecord => ({
      id: row.id,
      incidentId: row.incidentId,
      eventType: row.eventType,
      title: row.title,
      priority: row.priority,
      tags: row.tags,
      state: row.state as NotificationRecord['state'],
      attempts: row.attempts,
      nextAttemptAt: row.nextAttemptAt.toISOString(),
      lastError: row.lastError,
      sentAt: row.sentAt?.toISOString() ?? null,
      createdAt: row.createdAt.toISOString(),
    })),
    nextBefore: rows.length > limit ? page[page.length - 1]!.id : null,
  };
}
