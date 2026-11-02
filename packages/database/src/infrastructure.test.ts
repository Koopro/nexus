import { describe, expect, it, vi } from 'vitest';
import type { CollectorSnapshot } from '@nexus/contracts';
import { saveInfrastructureSnapshot } from './index.js';

const snapshot = (dockerAvailable: boolean): CollectorSnapshot => ({
  hostname: 'test-host',
  collectedAt: '2026-10-11T10:00:00.000Z',
  host: {
    cpuPercent: null,
    memoryTotalBytes: 1_000,
    memoryAvailableBytes: 500,
    diskTotalBytes: 2_000,
    diskAvailableBytes: 1_000,
    uptimeSeconds: 100,
    networkRxBytes: 50,
    networkTxBytes: 60,
  },
  docker: { available: dockerAvailable, containers: [] },
});

describe('infrastructure persistence', () => {
  it('records Docker availability and reconciles inventory only after successful polls', async () => {
    const query = {
      values: vi.fn().mockReturnThis(),
      onConflictDoUpdate: vi.fn().mockReturnThis(),
      where: vi.fn().mockReturnThis(),
    };
    const transaction = {
      insert: vi.fn(() => query),
      delete: vi.fn(() => query),
    };
    const db = {
      transaction: (run: (tx: typeof transaction) => Promise<void>) => run(transaction),
    };

    await saveInfrastructureSnapshot(db as never, snapshot(true));
    expect(transaction.delete).toHaveBeenCalledTimes(1);
    expect(query.values).toHaveBeenCalledWith(expect.objectContaining({ dockerAvailable: true }));

    transaction.delete.mockClear();
    query.values.mockClear();
    await saveInfrastructureSnapshot(db as never, snapshot(false));
    expect(transaction.delete).not.toHaveBeenCalled();
    expect(query.values).toHaveBeenCalledWith(expect.objectContaining({ dockerAvailable: false }));
  });
});
