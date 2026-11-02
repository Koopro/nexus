import { beforeEach, describe, expect, it, vi } from 'vitest';
import { dueNetworkTargets, recordNetworkObservation } from '@nexus/database';
import { processNetworkChecks } from './network-checks.js';

vi.mock('@nexus/database', () => ({
  dueNetworkTargets: vi.fn(),
  recordNetworkObservation: vi.fn(),
}));

describe('network worker scheduling', () => {
  const targets = Array.from({ length: 12 }, (_, index) => ({
    id: index + 1,
    checkType: 'tcp',
    host: `192.168.1.${index + 1}`,
    url: null,
    port: 443,
    resolver: null,
    expectedStatus: null,
    timeoutMs: 1000,
  }));

  beforeEach(() => {
    vi.clearAllMocks();
    let claimed = 0;
    vi.mocked(dueNetworkTargets).mockImplementation(async (_db, _now, limit = 5) => {
      const batch = targets.slice(claimed, claimed + limit);
      claimed += limit;
      return batch as never;
    });
    vi.mocked(recordNetworkObservation).mockResolvedValue({} as never);
  });

  it('limits probe concurrency to five and persists every due observation', async () => {
    let active = 0;
    let maximum = 0;
    const check = vi.fn(async () => {
      active += 1;
      maximum = Math.max(maximum, active);
      await new Promise((resolve) => setTimeout(resolve, 2));
      active -= 1;
      return { status: 'healthy' as const, latencyMs: 1, statusCode: null, errorCode: null };
    });
    const now = new Date();
    await expect(processNetworkChecks({} as never, check, now, () => now)).resolves.toEqual({
      checked: targets.length,
    });
    expect(maximum).toBe(5);
    expect(recordNetworkObservation).toHaveBeenCalledTimes(targets.length);
    expect(dueNetworkTargets).toHaveBeenCalledWith({}, now, 5);
    expect(recordNetworkObservation).toHaveBeenCalledWith(
      {},
      expect.any(Number),
      expect.objectContaining({ status: 'healthy' }),
      now,
    );
  });
});
