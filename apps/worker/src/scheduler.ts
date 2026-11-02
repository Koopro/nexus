const MIN_CYCLE_INTERVAL_MS = 5_000;
const MAX_CYCLE_INTERVAL_MS = 86_400_000;

export function normalizeCycleInterval(value: string | undefined) {
  if (value === undefined || value.trim() === '') return 60_000;
  const parsed = Number(value);
  if (!Number.isFinite(parsed)) return 60_000;
  return Math.min(MAX_CYCLE_INTERVAL_MS, Math.max(MIN_CYCLE_INTERVAL_MS, Math.floor(parsed)));
}

export type WorkerTask = {
  name: string;
  intervalMs: number;
  run: () => Promise<void>;
};

/**
 * Runs each task on its own timer. Tasks never overlap themselves and a slow or failing task
 * cannot delay the others. stop() drains every in-flight task.
 */
export function createTaskRunner(
  tasks: WorkerTask[],
  onError: (task: string, error: unknown) => void,
) {
  const runners = tasks.map((task) => {
    const scheduler = createCycleScheduler(() =>
      task.run().catch((error: unknown) => onError(task.name, error)),
    );
    return { task, scheduler };
  });
  let timers: NodeJS.Timeout[] = [];
  return {
    start() {
      timers = runners.map(({ task, scheduler }) => {
        void scheduler.run();
        return setInterval(() => void scheduler.run(), task.intervalMs);
      });
    },
    async stop() {
      for (const timer of timers) clearInterval(timer);
      await Promise.all(runners.map(({ scheduler }) => scheduler.stop()));
    },
  };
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
