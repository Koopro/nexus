import { beforeEach, describe, expect, it, vi } from 'vitest';
import {
  claimBackupNotifications,
  completeBackupNotification,
  evaluateBackupJobs,
} from '@nexus/database';
import { notifyNtfy } from '@nexus/integrations';
import { deliverNotifications, evaluateBackups } from './backups.js';

vi.mock('@nexus/database', () => ({
  claimBackupNotifications: vi.fn(),
  completeBackupNotification: vi.fn(),
  evaluateBackupJobs: vi.fn(),
}));

describe('backup notification worker', () => {
  const db = {} as never;
  const now = new Date('2026-10-11T12:00:00.000Z');
  const delivery = {
    id: 12,
    title: 'Backup failed',
    message: 'Review the job',
    tags: ['warning'],
    priority: 5,
    attempts: 1,
  };

  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(claimBackupNotifications).mockResolvedValue([delivery] as never);
  });

  it('evaluates conditions and records successful outbox delivery', async () => {
    const send = vi.fn<typeof notifyNtfy>().mockResolvedValue(true);
    await evaluateBackups(db, now);
    expect(evaluateBackupJobs).toHaveBeenCalledWith(db, now);
    await expect(
      deliverNotifications(db, { NTFY_TOPIC: 'test-topic' }, send, now),
    ).resolves.toEqual({
      notificationsProcessed: 1,
    });
    expect(send).toHaveBeenCalledWith(
      {
        title: delivery.title,
        message: delivery.message,
        tags: delivery.tags,
        priority: delivery.priority,
      },
      { NTFY_TOPIC: 'test-topic' },
    );
    expect(completeBackupNotification).toHaveBeenCalledWith(
      db,
      delivery.id,
      { state: 'sent' },
      now,
    );
  });

  it('records unconfigured delivery and bounded retries without logging exception details', async () => {
    const send = vi.fn<typeof notifyNtfy>().mockResolvedValue(false);
    await deliverNotifications(db, {}, send, now);
    expect(completeBackupNotification).toHaveBeenCalledWith(
      db,
      delivery.id,
      { state: 'unconfigured' },
      now,
    );

    vi.clearAllMocks();
    vi.mocked(claimBackupNotifications).mockResolvedValue([{ ...delivery, attempts: 5 }] as never);
    const failingSend = vi
      .fn<typeof notifyNtfy>()
      .mockRejectedValue(new Error('sensitive endpoint'));
    await deliverNotifications(db, { NTFY_TOPIC: 'test-topic' }, failingSend, now);
    expect(completeBackupNotification).toHaveBeenCalledWith(
      db,
      delivery.id,
      { state: 'failed', error: 'Delivery failed' },
      now,
    );
  });
});
