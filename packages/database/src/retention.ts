import { sql, type SQL } from 'drizzle-orm';
import type { Database } from './index.js';

export type RetentionPolicy = {
  observationDays: number;
  incidentDays: number;
  notificationDays: number;
  backupHistoryDays: number;
};

export const defaultRetentionPolicy: RetentionPolicy = {
  observationDays: 30,
  incidentDays: 365,
  notificationDays: 90,
  backupHistoryDays: 365,
};

/** A value of 0 keeps that history indefinitely. Invalid values fall back to the default. */
export function retentionPolicyFromEnvironment(
  env: Record<string, string | undefined> = process.env,
): RetentionPolicy {
  const read = (name: string, fallback: number) => {
    const value = env[name];
    if (value === undefined || value.trim() === '') return fallback;
    const parsed = Number(value);
    return Number.isInteger(parsed) && parsed >= 0 && parsed <= 36_500 ? parsed : fallback;
  };
  return {
    observationDays: read('NEXUS_RETENTION_OBSERVATION_DAYS', 30),
    incidentDays: read('NEXUS_RETENTION_INCIDENT_DAYS', 365),
    notificationDays: read('NEXUS_RETENTION_NOTIFICATION_DAYS', 90),
    backupHistoryDays: read('NEXUS_RETENTION_BACKUP_HISTORY_DAYS', 365),
  };
}

const BATCH_SIZE = 5_000;
const MAX_BATCHES = 20;

async function deleteInBatches(db: Database, statement: (limit: number) => SQL) {
  let deleted = 0;
  for (let batch = 0; batch < MAX_BATCHES; batch += 1) {
    const result = await db.execute(statement(BATCH_SIZE));
    deleted += result.rowCount ?? 0;
    if ((result.rowCount ?? 0) < BATCH_SIZE) break;
  }
  return deleted;
}

/**
 * Deletes aged history in bounded batches so a backlog cannot hold long locks. Open incidents,
 * undelivered notifications, the newest sample, and each job's newest attempt are always kept.
 */
export async function applyRetention(
  db: Database,
  policy: RetentionPolicy,
  now = new Date(),
): Promise<Record<string, number>> {
  const cutoff = (days: number) => new Date(now.getTime() - days * 86_400_000).toISOString();
  const deleted: Record<string, number> = {};
  if (policy.observationDays > 0) {
    const before = cutoff(policy.observationDays);
    deleted.healthObservations = await deleteInBatches(
      db,
      (limit) => sql`DELETE FROM health_observations WHERE id IN (
        SELECT id FROM health_observations
        WHERE observed_at < ${before}::timestamptz LIMIT ${limit})`,
    );
    deleted.networkObservations = await deleteInBatches(
      db,
      (limit) => sql`DELETE FROM network_observations WHERE id IN (
        SELECT id FROM network_observations
        WHERE observed_at < ${before}::timestamptz LIMIT ${limit})`,
    );
    deleted.hostMetrics = await deleteInBatches(
      db,
      (limit) => sql`DELETE FROM host_metrics WHERE id IN (
        SELECT id FROM host_metrics
        WHERE observed_at < ${before}::timestamptz
          AND id <> (SELECT id FROM host_metrics ORDER BY observed_at DESC LIMIT 1)
        LIMIT ${limit})`,
    );
  }
  if (policy.notificationDays > 0) {
    const before = cutoff(policy.notificationDays);
    deleted.notifications = await deleteInBatches(
      db,
      (limit) => sql`DELETE FROM backup_notification_outbox WHERE id IN (
        SELECT id FROM backup_notification_outbox
        WHERE state IN ('sent', 'failed') AND created_at < ${before}::timestamptz
        LIMIT ${limit})`,
    );
  }
  if (policy.incidentDays > 0) {
    const before = cutoff(policy.incidentDays);
    deleted.incidents = await deleteInBatches(
      db,
      (limit) => sql`DELETE FROM incidents WHERE id IN (
        SELECT id FROM incidents
        WHERE state = 'resolved' AND resolved_at < ${before}::timestamptz LIMIT ${limit})`,
    );
  }
  if (policy.backupHistoryDays > 0) {
    const before = cutoff(policy.backupHistoryDays);
    deleted.backupReportEvents = await deleteInBatches(
      db,
      (limit) => sql`DELETE FROM backup_report_events WHERE event_id IN (
        SELECT event_id FROM backup_report_events
        WHERE received_at < ${before}::timestamptz LIMIT ${limit})`,
    );
    deleted.backupConditionEvents = await deleteInBatches(
      db,
      (limit) => sql`DELETE FROM backup_condition_events WHERE id IN (
        SELECT id FROM backup_condition_events
        WHERE occurred_at < ${before}::timestamptz LIMIT ${limit})`,
    );
    deleted.backupAttempts = await deleteInBatches(
      db,
      (limit) => sql`DELETE FROM backup_attempts WHERE id IN (
        SELECT a.id FROM backup_attempts a
        WHERE a.started_at < ${before}::timestamptz
          AND a.id <> (
            SELECT newest.id FROM backup_attempts newest
            WHERE newest.job_id = a.job_id
            ORDER BY newest.started_at DESC, newest.id DESC LIMIT 1)
        LIMIT ${limit})`,
    );
  }
  return deleted;
}
