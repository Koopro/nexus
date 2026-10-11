import { describe, expect, it, vi } from 'vitest';
import { createCycleScheduler, normalizeCycleInterval } from './scheduler.js';

describe('worker cycle scheduler', () => {
  it('bounds configured cycle intervals and falls back safely for invalid values', () => {
    expect(normalizeCycleInterval(undefined)).toBe(60_000);
    expect(normalizeCycleInterval('not-a-number')).toBe(60_000);
    expect(normalizeCycleInterval('1')).toBe(5_000);
    expect(normalizeCycleInterval('999999999999')).toBe(86_400_000);
  });

  it('prevents overlapping cycles and drains an active cycle on shutdown', async () => {
    let finishCycle!: () => void;
    const runCycle = vi.fn(
      () =>
        new Promise<void>((resolve) => {
          finishCycle = resolve;
        }),
    );
    const scheduler = createCycleScheduler(runCycle);

    const activeCycle = scheduler.run();
    expect(scheduler.run()).toBe(activeCycle);
    expect(runCycle).toHaveBeenCalledTimes(1);

    let stopped = false;
    const shutdown = scheduler.stop().then(() => {
      stopped = true;
    });
    await Promise.resolve();
    expect(stopped).toBe(false);
    finishCycle();
    await shutdown;
    expect(stopped).toBe(true);
    expect(scheduler.run()).toBeUndefined();
    expect(runCycle).toHaveBeenCalledTimes(1);
  });
});
