import pino from 'pino';
import {
  createDatabase,
  createPool,
  dueServices,
  recordObservation,
  saveInfrastructureSnapshot,
} from '@nexus/database';
import { checkHttp } from './check.js';
import { collectInfrastructure } from './infrastructure.js';
import { processBackups } from './backups.js';
import { processNetworkChecks } from './network-checks.js';
import { createCycleScheduler, normalizeCycleInterval } from './scheduler.js';

const log = pino({ name: 'nexus-worker', level: process.env.LOG_LEVEL ?? 'info' });
const pool = createPool();
const db = createDatabase(pool);
const intervalMs = normalizeCycleInterval(process.env.CHECK_INTERVAL_MS);
async function tick() {
  try {
    await collectInfrastructure(
      { url: process.env.NEXUS_COLLECTOR_URL, token: process.env.NEXUS_COLLECTOR_TOKEN },
      (snapshot) => saveInfrastructureSnapshot(db, snapshot),
    ).catch((error) => log.warn({ err: error }, 'infrastructure collection failed'));
    const services = await dueServices(db);
    await Promise.all(
      services.map(async (service) => {
        const result = await checkHttp(service);
        const outcome = await recordObservation(db, service.id, result);
        log.info(
          {
            serviceId: service.id,
            status: result.status,
            latencyMs: result.latencyMs,
            event: outcome.event,
          },
          'health check completed',
        );
      }),
    );
    await processNetworkChecks(db)
      .then(({ checked }) => {
        if (checked) log.info({ checked }, 'network checks completed');
      })
      .catch((error) => log.warn({ err: error }, 'network monitoring cycle failed'));
    await processBackups(db)
      .then(({ notificationsProcessed }) => {
        if (notificationsProcessed)
          log.info({ notificationsProcessed }, 'notification outbox deliveries processed');
      })
      .catch((error) => log.warn({ err: error }, 'backup monitoring cycle failed'));
  } catch (error) {
    log.error({ err: error }, 'health check cycle failed');
  }
}

const scheduler = createCycleScheduler(tick);
const scheduledTimer = setInterval(() => void scheduler.run(), intervalMs);
let shutdownPromise: Promise<void> | undefined;

function shutdown() {
  if (shutdownPromise) return shutdownPromise;
  clearInterval(scheduledTimer);
  shutdownPromise = (async () => {
    await scheduler.stop();
    await pool.end();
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

await scheduler.run();
