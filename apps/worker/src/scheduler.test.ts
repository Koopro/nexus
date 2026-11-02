import { describe, expect, it, vi } from 'vitest';
import { createCycleScheduler, createTaskRunner, normalizeCycleInterval } from './scheduler.js';

describe('worker cycle scheduler', () => {
  it('bounds configured cycle intervals and falls back safely for invalid values', () => {
    expect(normalizeCycleInterval(undefined)).toBe(60_000);
    expect(normalizeCycleInterval('not-a-number')).toBe(60_000);
    expect(normalizeCycleInterval('1')).toBe(5_000);
    expect(normalizeCycleInterval('999999999999')).toBe(86_400_000);
  });

  it('isolates failing and hung tasks from the rest and drains on stop', async () => {
    vi.useFakeTimers();
    try {
      const healthy = vi.fn(async () => undefined);
      const failing = vi.fn(async () => {
        throw new Error('boom');
      });
      let release!: () => void;
      const slow = vi.fn(
        () =>
          new Promise<void>((resolve) => {
            release = resolve;
          }),
      );
      const errors: string[] = [];
      const runner = createTaskRunner(
        [
          { name: 'healthy', intervalMs: 1_000, run: healthy },
          { name: 'failing', intervalMs: 1_000, run: failing },
          { name: 'slow', intervalMs: 1_000, run: slow },
        ],
        (task) => errors.push(task),
      );
      runner.start();
      await vi.advanceTimersByTimeAsync(3_500);
      expect(healthy.mock.calls.length).toBe(4);
      expect(failing.mock.calls.length).toBe(4);
      expect(errors.filter((task) => task === 'failing')).toHaveLength(4);
      expect(slow).toHaveBeenCalledTimes(1);

      let stopped = false;
      const stopping = runner.stop().then(() => {
        stopped = true;
      });
      await vi.advanceTimersByTimeAsync(5_000);
      expect(stopped).toBe(false);
      expect(healthy.mock.calls.length).toBe(4);
      release();
      await stopping;
      expect(stopped).toBe(true);
    } finally {
      vi.useRealTimers();
    }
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
