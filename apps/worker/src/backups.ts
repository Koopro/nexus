import {
  claimBackupNotifications,
  completeBackupNotification,
  evaluateBackupJobs,
  type Database,
} from '@nexus/database';
import { notifyNtfy, ntfyConfiguration } from '@nexus/integrations';

export const evaluateBackups = (db: Database, now = new Date()) => evaluateBackupJobs(db, now);

/** Delivers the shared outbox: service, network, backup, and component notifications alike. */
export async function deliverNotifications(
  db: Database,
  config: Record<string, string | undefined> = process.env,
  send: typeof notifyNtfy = notifyNtfy,
  now = new Date(),
) {
  const deliveries = await claimBackupNotifications(
    db,
    now,
    20,
    ntfyConfiguration(config).configured,
  );
  await Promise.all(
    deliveries.map(async (delivery) => {
      try {
        const sent = await send(
          {
            title: delivery.title,
            message: delivery.message,
            tags: delivery.tags,
            priority: delivery.priority,
          },
          config,
        );
        await completeBackupNotification(
          db,
          delivery.id,
          { state: sent ? 'sent' : 'unconfigured' },
          now,
        );
      } catch {
        await completeBackupNotification(
          db,
          delivery.id,
          {
            state: delivery.attempts >= 5 ? 'failed' : 'retrying',
            error: 'Delivery failed',
          },
          now,
        );
      }
    }),
  );
  return { notificationsProcessed: deliveries.length };
}
