import pino from 'pino';
import { createDatabase, createPool, driverError } from '@nexus/database';
import { loadWorkerConfig } from './config.js';
import { createTaskRunner } from './scheduler.js';
import { createWorkerTasks } from './tasks.js';

const log = pino({ name: 'nexus-worker', level: process.env.LOG_LEVEL ?? 'info' });
const config = loadWorkerConfig();
const pool = createPool(undefined, (error) =>
  log.warn({ err: error }, 'idle database connection failed'),
);
const db = createDatabase(pool);

let stopping = false;
const runner = createTaskRunner(
  createWorkerTasks(db, config, log, () => stopping, process.env),
  (task, error) => log.error({ err: driverError(error), task }, 'worker task failed'),
);
runner.start();
log.info({ intervalMs: config.intervalMs }, 'worker started');

let shutdownPromise: Promise<void> | undefined;
function shutdown() {
  if (shutdownPromise) return shutdownPromise;
  stopping = true;
  shutdownPromise = (async () => {
    await runner.stop();
    await pool.end();
    log.info('worker stopped');
    process.exit(0);
  })();
  return shutdownPromise;
}

for (const signal of ['SIGINT', 'SIGTERM'])
  process.on(signal, () => {
    void shutdown().catch((error) => {
      log.error({ err: error }, 'worker shutdown failed');
      process.exit(1);
    });
  });
