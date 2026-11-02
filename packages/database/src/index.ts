import { and, DrizzleQueryError, eq, desc, notInArray, sql } from 'drizzle-orm';
import { drizzle, type NodePgDatabase } from 'drizzle-orm/node-postgres';
import { Pool } from 'pg';
import type {
  CollectorSnapshot,
  ServiceInput,
  ServiceStatus,
  ServiceUpdate,
} from '@nexus/contracts';
import * as schema from './schema.js';
import { healthTransition } from './incident.js';

export { schema };
export {
  BackupError,
  backupConditionStates,
  backupNotificationSummary,
  backupOverview,
  claimBackupNotifications,
  completeBackupNotification,
  createBackupJob,
  evaluateBackupJobs,
  getBackupJob,
  ingestBackupReport,
  listBackupAttempts,
  listBackupJobs,
  sanitizeBackupSummary,
  updateBackupJob,
} from './backups.js';
export {
  NetworkTargetError,
  createNetworkTarget,
  deleteNetworkTarget,
  dueNetworkTargets,
  getNetworkTarget,
  listNetworkObservations,
  listNetworkTargets,
  networkOverview,
  networkTargetIncidents,
  recordNetworkObservation,
  updateNetworkTarget,
} from './network.js';
export {
  TopologyError,
  createsDependencyCycle,
  createLogicalService,
  createServiceDependency,
  createServiceResourceMapping,
  deleteLogicalService,
  deleteServiceDependency,
  deleteServiceResourceMapping,
  getLogicalService,
  getServiceTopology,
  listLogicalServices,
  listServiceResourceMappings,
  updateLogicalService,
  updateServiceDependency,
  updateServiceResourceMapping,
} from './topology.js';
export {
  COMPONENT_FAILURE_THRESHOLD,
  WORKER_STALE_SECONDS,
  componentLabels,
  listComponentHealth,
  reconcileLogicalServiceIncidents,
  recordComponentResult,
  type ComponentResult,
} from './components.js';
export {
  acknowledgeIncident,
  dependentServiceIds,
  getIncident,
  listIncidents,
  openIncidentCounts,
  resolveIncident,
} from './incidents.js';
export { listNotifications, notificationSummary } from './notifications.js';
export { deriveOverallHealth, operationsOverview, storageStatus } from './overview.js';
export {
  applyRetention,
  defaultRetentionPolicy,
  retentionPolicyFromEnvironment,
  type RetentionPolicy,
} from './retention.js';
export type Database = NodePgDatabase<typeof schema>;

/** Drizzle wraps driver errors, and the wrapper's message carries the query's parameters. */
export function driverError(error: unknown): unknown {
  return error instanceof DrizzleQueryError ? error.cause : error;
}

export function databaseErrorCode(error: unknown) {
  const cause = driverError(error);
  return typeof cause === 'object' && cause !== null && 'code' in cause
    ? (cause as { code?: unknown }).code
    : undefined;
}

/**
 * Bounded so a stalled database cannot hang a worker task or a request indefinitely. Idle-client
 * errors are expected during a database restart; without a listener they would crash the process.
 */
export function createPool(
  connectionString = process.env.DATABASE_URL,
  onError: (error: Error) => void = () => undefined,
) {
  const pool = new Pool({
    connectionString,
    max: 10,
    connectionTimeoutMillis: 10_000,
    idleTimeoutMillis: 30_000,
    statement_timeout: 30_000,
  });
  pool.on('error', onError);
  return pool;
}
export const createDatabase = (pool: Pool): Database => drizzle(pool, { schema });

export type ObservationInput = {
  status: 'healthy' | 'unhealthy';
  statusCode?: number;
  latencyMs?: number;
  errorMessage?: string;
};

/** Three missed checks, or three minutes for fast checks, before a result stops being current. */
export function serviceStaleAfterSeconds(intervalSeconds: number) {
  return Math.max(intervalSeconds * 3, 180);
}

export function serviceStatus(
  service: Pick<
    typeof schema.services.$inferSelect,
    'enabled' | 'lastStatus' | 'lastCheckedAt' | 'intervalSeconds'
  >,
  now = new Date(),
): ServiceStatus {
  if (!service.enabled) return 'disabled';
  if (!service.lastCheckedAt || !service.lastStatus) return 'pending';
  if (
    now.getTime() - service.lastCheckedAt.getTime() >
    serviceStaleAfterSeconds(service.intervalSeconds) * 1000
  )
    return 'stale';
  return service.lastStatus === 'healthy' ? 'healthy' : 'unhealthy';
}

export async function listServices(db: Database) {
  return db.query.services.findMany({ orderBy: [schema.services.name] });
}

export async function createService(db: Database, input: ServiceInput) {
  const [service] = await db.insert(schema.services).values(input).returning();
  return service;
}

export async function updateService(db: Database, id: number, input: ServiceUpdate) {
  return db.transaction(async (tx) => {
    const [service] = await tx
      .update(schema.services)
      .set({
        ...input,
        ...(input.enabled === false ? { consecutiveFailures: 0 } : {}),
        updatedAt: new Date(),
      })
      .where(eq(schema.services.id, id))
      .returning();
    if (service && input.enabled === false)
      await tx
        .update(schema.incidents)
        .set({ state: 'resolved', resolvedAt: new Date(), resolvedReason: 'monitoring_disabled' })
        .where(and(eq(schema.incidents.serviceId, id), eq(schema.incidents.state, 'open')));
    return service;
  });
}

export async function deleteService(db: Database, id: number) {
  const [service] = await db
    .delete(schema.services)
    .where(eq(schema.services.id, id))
    .returning({ id: schema.services.id });
  return service;
}

export async function getService(db: Database, id: number) {
  return db.query.services.findFirst({ where: eq(schema.services.id, id) });
}

export async function serviceHistory(db: Database, id: number, limit = 100) {
  return db.query.healthObservations.findMany({
    where: eq(schema.healthObservations.serviceId, id),
    orderBy: [desc(schema.healthObservations.observedAt)],
    limit,
  });
}

export async function latestHostMetrics(db: Database) {
  return db.query.hostMetrics.findFirst({ orderBy: [desc(schema.hostMetrics.observedAt)] });
}

export async function listDockerContainers(db: Database) {
  return db.query.dockerContainers.findMany({ orderBy: [schema.dockerContainers.name] });
}

export async function saveInfrastructureSnapshot(db: Database, snapshot: CollectorSnapshot) {
  return db.transaction(async (tx) => {
    const observedAt = new Date(snapshot.collectedAt);
    await tx.insert(schema.hostMetrics).values({
      ...snapshot.host,
      hostname: snapshot.hostname,
      dockerAvailable: snapshot.docker.available,
      observedAt,
    });
    if (snapshot.docker.available) {
      const containerIds = snapshot.docker.containers.map((container) => container.containerId);
      if (containerIds.length) {
        await tx
          .delete(schema.dockerContainers)
          .where(notInArray(schema.dockerContainers.containerId, containerIds));
      } else {
        await tx.delete(schema.dockerContainers);
      }
    }
    for (const container of snapshot.docker.containers) {
      await tx
        .insert(schema.dockerContainers)
        .values({
          ...container,
          resourceKey: container.resourceKey ?? `docker-container:${container.containerId}`,
          startedAt: container.startedAt ? new Date(container.startedAt) : null,
          observedAt,
        })
        .onConflictDoUpdate({
          target: schema.dockerContainers.containerId,
          set: {
            name: container.name,
            resourceKey: container.resourceKey ?? `docker-container:${container.containerId}`,
            image: container.image,
            state: container.state,
            health: container.health,
            restartCount: container.restartCount,
            startedAt: container.startedAt ? new Date(container.startedAt) : null,
            status: container.status,
            observedAt,
          },
        });
    }
  });
}

export async function recordObservation(db: Database, serviceId: number, result: ObservationInput) {
  return db.transaction(async (tx) => {
    const locked = await tx.execute(
      sql`SELECT id FROM services WHERE id = ${serviceId} FOR UPDATE`,
    );
    // A service can be removed or disabled while its check is in flight.
    if (!locked.rows[0]) return { service: undefined, event: undefined, consecutiveFailures: 0 };
    const service = await tx.query.services.findFirst({ where: eq(schema.services.id, serviceId) });
    if (!service || !service.enabled) return { service, event: undefined, consecutiveFailures: 0 };
    await tx.insert(schema.healthObservations).values({ serviceId, ...result });
    const open = await tx.query.incidents.findFirst({
      where: and(eq(schema.incidents.serviceId, serviceId), eq(schema.incidents.state, 'open')),
    });
    const transition = healthTransition({
      status: result.status,
      previousFailures: service.consecutiveFailures,
      failureThreshold: service.failureThreshold,
      hasOpenIncident: Boolean(open),
    });
    const { consecutiveFailures } = transition;
    await tx
      .update(schema.services)
      .set({
        consecutiveFailures,
        lastStatus: result.status,
        lastCheckedAt: new Date(),
        updatedAt: new Date(),
      })
      .where(eq(schema.services.id, serviceId));
    if (transition.event === 'opened') {
      const [incident] = await tx
        .insert(schema.incidents)
        .values({ serviceId, severity: 'critical', title: `${service.name} unavailable` })
        .returning();
      await tx
        .insert(schema.backupNotificationOutbox)
        .values({
          serviceId,
          incidentId: incident!.id,
          conditionKind: 'service_failure',
          transitionCount: incident!.id,
          eventType: 'service_failure',
          title: `NEXUS: ${service.name} unavailable`,
          message: `${service.name}: health checks failed repeatedly. Review recent observations in NEXUS.`,
          priority: 5,
          tags: ['warning'],
        })
        .onConflictDoNothing();
    } else if (transition.event === 'resolved' && open) {
      await tx
        .update(schema.incidents)
        .set({ state: 'resolved', resolvedAt: new Date(), resolvedReason: 'recovered' })
        .where(eq(schema.incidents.id, open.id));
      await tx
        .insert(schema.backupNotificationOutbox)
        .values({
          serviceId,
          incidentId: open.id,
          conditionKind: 'service_recovered',
          transitionCount: open.id,
          eventType: 'service_recovered',
          title: `NEXUS: ${service.name} recovered`,
          message: `${service.name}: health checks recovered. Review recent observations in NEXUS.`,
          priority: 3,
          tags: ['white_check_mark'],
        })
        .onConflictDoNothing();
    }
    return { service, event: transition.event, consecutiveFailures };
  });
}

export async function dueServices(db: Database) {
  return db.query.services.findMany({
    where: and(
      eq(schema.services.enabled, true),
      sql`(${schema.services.lastCheckedAt} IS NULL OR ${schema.services.lastCheckedAt} + (${schema.services.intervalSeconds} * interval '1 second') <= now())`,
    ),
    orderBy: [sql`${schema.services.lastCheckedAt} NULLS FIRST`],
    limit: 100,
  });
}
