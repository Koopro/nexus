const MIN_CYCLE_INTERVAL_MS = 5_000;
const MAX_CYCLE_INTERVAL_MS = 86_400_000;

export function normalizeCycleInterval(value: string | undefined) {
  if (value === undefined || value.trim() === '') return 60_000;
  const parsed = Number(value);
  if (!Number.isFinite(parsed)) return 60_000;
  return Math.min(MAX_CYCLE_INTERVAL_MS, Math.max(MIN_CYCLE_INTERVAL_MS, Math.floor(parsed)));
}

export function createCycleScheduler(runCycle: () => Promise<void>) {
  let currentCycle: Promise<void> | undefined;
  let stopping = false;

  return {
    run() {
      if (stopping || currentCycle) return currentCycle;
      currentCycle = runCycle().finally(() => {
        currentCycle = undefined;
      });
      return currentCycle;
    },
    async stop() {
      stopping = true;
      await currentCycle;
    },
  };
}
