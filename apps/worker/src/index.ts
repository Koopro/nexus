import pino from 'pino';
import {
  createDatabase,
  createPool,
  dueServices,
  recordObservation,
  saveInfrastructureSnapshot,
} from '@nexus/database';
import { notifyNtfy } from '@nexus/integrations';
import { checkHttp } from './check.js';
import { collectInfrastructure } from './infrastructure.js';
import { processBackups } from './backups.js';
import { processNetworkChecks } from './network-checks.js';

const log = pino({ name: 'nexus-worker', level: process.env.LOG_LEVEL ?? 'info' });
const pool = createPool();
const db = createDatabase(pool);
const intervalMs = Math.max(5_000, Number(process.env.CHECK_INTERVAL_MS ?? 60_000));
let running = false;

async function tick() {
  if (running) return;
  running = true;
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
        if (outcome.event) {
          const title =
            outcome.event === 'opened'
              ? `NEXUS: ${service.name} unavailable`
              : `NEXUS: ${service.name} recovered`;
          await notifyNtfy({
            title,
            message: `${service.name}: ${result.errorMessage ?? 'HTTP health check succeeded'}`,
            tags: [outcome.event === 'opened' ? 'warning' : 'white_check_mark'],
          }).catch((error) =>
            log.warn({ err: error, serviceId: service.id }, 'ntfy notification failed'),
          );
        }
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
          log.info({ notificationsProcessed }, 'backup notifications processed');
      })
      .catch((error) => log.warn({ err: error }, 'backup monitoring cycle failed'));
  } catch (error) {
    log.error({ err: error }, 'health check cycle failed');
  } finally {
    running = false;
  }
}

await tick();
const timer = setInterval(() => void tick(), intervalMs);
for (const signal of ['SIGINT', 'SIGTERM'])
  process.on(signal, () => {
    clearInterval(timer);
    void pool.end().then(() => process.exit(0));
  });
