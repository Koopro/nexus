import { writeFile } from 'node:fs/promises';
import type { Logger } from 'pino';
import {
  applyRetention,
  driverError,
  dueServices,
  recordComponentResult,
  reconcileLogicalServiceIncidents,
  recordObservation,
  retentionPolicyFromEnvironment,
  saveInfrastructureSnapshot,
  type Database,
} from '@nexus/database';
import { checkHttp } from './check.js';
import { deliverNotifications, evaluateBackups } from './backups.js';
import { collectInfrastructure } from './infrastructure.js';
import { processNetworkChecks } from './network-checks.js';
import type { WorkerTask } from './scheduler.js';
import type { loadWorkerConfig } from './config.js';

const SERVICE_CHECK_CONCURRENCY = 10;
const HEARTBEAT_INTERVAL_MS = 30_000;
const RETENTION_INTERVAL_MS = 60 * 60_000;
export const HEARTBEAT_FILE = '/tmp/nexus-worker-heartbeat';

/** Error classes only: exception text can carry URLs and must not reach the dashboard. */
function errorCode(error: unknown) {
  const message = error instanceof Error ? error.message : '';
  if (/^(COLLECTOR|PROBE|CONNECTION)_[A-Z0-9_]+$/.test(message)) return message;
  if (error instanceof Error && error.name === 'ZodError') return 'INVALID_RESPONSE';
  return 'TASK_FAILED';
}

async function inBatches<T>(items: T[], size: number, run: (item: T) => Promise<void>) {
  let failed = 0;
  for (let offset = 0; offset < items.length; offset += size) {
    const results = await Promise.allSettled(items.slice(offset, offset + size).map(run));
    failed += results.filter((result) => result.status === 'rejected').length;
  }
  return failed;
}

export function createWorkerTasks(
  db: Database,
  config: ReturnType<typeof loadWorkerConfig>,
  log: Logger,
  isStopping: () => boolean,
  env: Record<string, string | undefined> = process.env,
): WorkerTask[] {
  /** Records success or failure of one task. Component reporting must never mask the task result. */
  const tracked = (component: string, run: () => Promise<void>) => async () => {
    try {
      await run();
      await recordComponentResult(db, component, { status: 'ok' });
    } catch (error) {
      log.warn({ err: driverError(error), component }, 'worker task failed');
      await recordComponentResult(db, component, {
        status: 'failing',
        error: errorCode(error),
      });
    }
  };

  const collect = async () => {
    if (!config.collector.url) {
      await recordComponentResult(db, 'collector', { status: 'unconfigured' });
      await recordComponentResult(db, 'docker', { status: 'unconfigured' });
      return;
    }
    let dockerAvailable = false;
    try {
      await collectInfrastructure(config.collector, async (snapshot) => {
        dockerAvailable = snapshot.docker.available;
        await saveInfrastructureSnapshot(db, snapshot);
      });
    } catch (error) {
      log.warn({ err: driverError(error) }, 'infrastructure collection failed');
      await recordComponentResult(db, 'collector', { status: 'failing', error: errorCode(error) });
      return;
    }
    await recordComponentResult(db, 'collector', { status: 'ok' });
    await recordComponentResult(
      db,
      'docker',
      dockerAvailable ? { status: 'ok' } : { status: 'failing', error: 'DOCKER_UNAVAILABLE' },
    );
    if (dockerAvailable)
      await reconcileLogicalServiceIncidents(db, config.maxInfrastructureAgeSeconds);
  };

  const checkServices = async () => {
    const services = await dueServices(db);
    const failed = await inBatches(services, SERVICE_CHECK_CONCURRENCY, async (service) => {
      if (isStopping()) return;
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
    });
    if (failed) throw new Error(`Observations failed to persist for ${failed} service(s)`);
  };

  const checkNetwork = async () => {
    const { checked } = await processNetworkChecks(db, undefined, undefined, undefined, isStopping);
    if (checked) log.info({ checked }, 'network checks completed');
  };

  const deliver = async () => {
    const { notificationsProcessed } = await deliverNotifications(db, env);
    if (notificationsProcessed)
      log.info({ notificationsProcessed }, 'notification outbox deliveries processed');
  };

  const retain = async () => {
    const deleted = await applyRetention(db, retentionPolicyFromEnvironment(env));
    log.info({ deleted }, 'retention pass completed');
  };

  const heartbeat = async () => {
    await recordComponentResult(db, 'worker', { status: 'ok' });
    await writeFile(HEARTBEAT_FILE, new Date().toISOString());
  };

  return [
    { name: 'heartbeat', intervalMs: HEARTBEAT_INTERVAL_MS, run: heartbeat },
    { name: 'collector', intervalMs: config.intervalMs, run: collect },
    {
      name: 'service-checks',
      intervalMs: config.intervalMs,
      run: tracked('service-checks', checkServices),
    },
    {
      name: 'network-checks',
      intervalMs: config.intervalMs,
      run: tracked('network-checks', checkNetwork),
    },
    {
      name: 'backup-evaluation',
      intervalMs: config.intervalMs,
      run: tracked('backup-evaluation', () => evaluateBackups(db)),
    },
    {
      name: 'notification-delivery',
      intervalMs: config.intervalMs,
      run: tracked('notification-delivery', deliver),
    },
    { name: 'retention', intervalMs: RETENTION_INTERVAL_MS, run: tracked('retention', retain) },
  ];
}
