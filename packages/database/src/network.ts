import { and, desc, eq, inArray, or, sql } from 'drizzle-orm';
import {
  networkTargetInputSchema,
  type NetworkTargetInput,
  type NetworkTargetUpdate,
} from '@nexus/contracts';
import type { Database } from './index.js';
import * as schema from './schema.js';

export type NetworkProbeResult = {
  status: 'healthy' | 'degraded' | 'unreachable';
  latencyMs: number | null;
  statusCode: number | null;
  errorCode: string | null;
};

export async function createNetworkTarget(db: Database, input: NetworkTargetInput) {
  const count = await db.$count(schema.networkTargets);
  if (count >= 250)
    throw new NetworkTargetError('Network target limit reached', 'LIMIT_REACHED', 409);
  if (input.parentTargetId !== null) await assertParentChain(db, undefined, input.parentTargetId);
  const [target] = await db.insert(schema.networkTargets).values(input).returning();
  return target;
}

export async function updateNetworkTarget(db: Database, id: number, input: NetworkTargetUpdate) {
  return db.transaction(async (tx) => {
    if (input.parentTargetId !== undefined && input.parentTargetId !== null)
      await tx.execute(sql`SELECT pg_advisory_xact_lock(2147483000, 43)`);
    const target = await tx.query.networkTargets.findFirst({
      where: eq(schema.networkTargets.id, id),
    });
    if (!target) return undefined;
    const current = networkTargetConfig(target);
    const updated = networkTargetInputSchema.parse({ ...current, ...input });
    if (updated.parentTargetId !== null)
      await assertParentChain(tx, target.id, updated.parentTargetId);
    if (updated.enabled && !target.enabled) {
      const count = await tx.$count(schema.networkTargets, eq(schema.networkTargets.enabled, true));
      if (count >= 250)
        throw new NetworkTargetError('Network target limit reached', 'LIMIT_REACHED', 409);
    }
    const [result] = await tx
      .update(schema.networkTargets)
      .set({
        ...updated,
        ...(updated.enabled ? {} : { consecutiveFailures: 0, consecutiveSuccesses: 0 }),
        updatedAt: new Date(),
      })
      .where(eq(schema.networkTargets.id, id))
      .returning();
    if (!updated.enabled) {
      await tx
        .update(schema.incidents)
        .set({ state: 'resolved', resolvedAt: new Date(), resolvedReason: 'monitoring_disabled' })
        .where(and(eq(schema.incidents.networkTargetId, id), eq(schema.incidents.state, 'open')));
    }
    return result;
  });
}

async function assertParentChain(
  db: Pick<Database, 'query'>,
  targetId: number | undefined,
  parentId: number,
) {
  const visited = new Set<number>();
  let currentId: number | null = parentId;
  while (currentId !== null) {
    if (currentId === targetId || visited.has(currentId))
      throw new NetworkTargetError(
        'Configured grouping cannot contain a cycle',
        'GROUP_CYCLE',
        400,
      );
    visited.add(currentId);
    const parent: { parentTargetId: number | null } | undefined =
      await db.query.networkTargets.findFirst({
        where: eq(schema.networkTargets.id, currentId),
        columns: { parentTargetId: true },
      });
    if (!parent)
      throw new NetworkTargetError(
        'Configured parent target does not exist',
        'PARENT_NOT_FOUND',
        404,
      );
    currentId = parent.parentTargetId;
  }
}

function networkTargetConfig(
  target: typeof schema.networkTargets.$inferSelect,
): NetworkTargetInput {
  return {
    name: target.name,
    targetType: target.targetType as NetworkTargetInput['targetType'],
    checkType: target.checkType as NetworkTargetInput['checkType'],
    host: target.host,
    url: target.url,
    port: target.port,
    resolver: target.resolver,
    expectedStatus: target.expectedStatus,
    description: target.description,
    tags: target.tags,
    location: target.location,
    logicalServiceId: target.logicalServiceId,
    parentTargetId: target.parentTargetId,
    enabled: target.enabled,
    intervalSeconds: target.intervalSeconds,
    timeoutMs: target.timeoutMs,
    staleAfterSeconds: target.staleAfterSeconds,
    failureThreshold: target.failureThreshold,
    recoveryThreshold: target.recoveryThreshold,
  };
}

export class NetworkTargetError extends Error {
  constructor(
    message: string,
    readonly code: string,
    readonly statusCode: number,
  ) {
    super(message);
    this.name = 'NetworkTargetError';
  }
}

export async function deleteNetworkTarget(db: Database, id: number) {
  const [target] = await db
    .delete(schema.networkTargets)
    .where(eq(schema.networkTargets.id, id))
    .returning({ id: schema.networkTargets.id });
  return target;
}

export async function listNetworkTargets(db: Database) {
  return db.query.networkTargets.findMany({ orderBy: [schema.networkTargets.name] });
}

export async function getNetworkTarget(db: Database, id: number) {
  return db.query.networkTargets.findFirst({ where: eq(schema.networkTargets.id, id) });
}

export async function dueNetworkTargets(db: Database, now = new Date(), limit = 5) {
  return db.transaction(async (tx) => {
    const candidates = await tx
      .select({ id: schema.networkTargets.id })
      .from(schema.networkTargets)
      .where(
        and(
          eq(schema.networkTargets.enabled, true),
          or(
            sql`${schema.networkTargets.lastCheckedAt} IS NULL`,
            sql`${schema.networkTargets.lastCheckedAt} + (${schema.networkTargets.intervalSeconds} * interval '1 second') <= ${now}`,
          ),
          or(
            sql`${schema.networkTargets.checkStartedAt} IS NULL`,
            sql`${schema.networkTargets.checkStartedAt} + ((${schema.networkTargets.timeoutMs} + 30000) * interval '1 millisecond') <= ${now}`,
          ),
        ),
      )
      .orderBy(sql`${schema.networkTargets.lastCheckedAt} NULLS FIRST`)
      .limit(limit)
      .for('update', { skipLocked: true });
    if (!candidates.length) return [];
    return tx
      .update(schema.networkTargets)
      .set({ checkStartedAt: now })
      .where(
        inArray(
          schema.networkTargets.id,
          candidates.map(({ id }) => id),
        ),
      )
      .returning();
  });
}

export async function recordNetworkObservation(
  db: Database,
  targetId: number,
  result: NetworkProbeResult,
  observedAt = new Date(),
) {
  return db.transaction(async (tx) => {
    const locked = await tx.execute(
      sql`SELECT id FROM network_targets WHERE id = ${targetId} FOR UPDATE`,
    );
    // The target can be removed while its probe is in flight; that is not a monitoring failure.
    if (!locked.rows[0])
      return { event: undefined, consecutiveFailures: 0, consecutiveSuccesses: 0, skipped: true };
    const target = await tx.query.networkTargets.findFirst({
      where: eq(schema.networkTargets.id, targetId),
    });
    if (!target || !target.enabled) {
      await tx
        .update(schema.networkTargets)
        .set({ checkStartedAt: null })
        .where(eq(schema.networkTargets.id, targetId));
      return { event: undefined, consecutiveFailures: 0, consecutiveSuccesses: 0, skipped: true };
    }

    await tx.insert(schema.networkObservations).values({
      targetId,
      ...result,
      observedAt,
    });
    const openIncident = await tx.query.incidents.findFirst({
      where: and(
        eq(schema.incidents.networkTargetId, targetId),
        eq(schema.incidents.state, 'open'),
      ),
    });
    const failed = result.status !== 'healthy';
    const failures = failed ? target.consecutiveFailures + 1 : 0;
    const successes = failed ? 0 : target.consecutiveSuccesses + 1;
    let event: 'opened' | 'resolved' | undefined;
    if (failed && failures >= target.failureThreshold && !openIncident) {
      const [incident] = await tx
        .insert(schema.incidents)
        .values({
          networkTargetId: targetId,
          severity: 'critical',
          title: `${target.name} unreachable`,
          openedAt: observedAt,
        })
        .returning();
      event = 'opened';
      await enqueueNetworkTransition(tx, target, incident!.id, 'network_failure', observedAt);
    } else if (!failed && openIncident && successes >= target.recoveryThreshold) {
      await tx
        .update(schema.incidents)
        .set({ state: 'resolved', resolvedAt: observedAt, resolvedReason: 'recovered' })
        .where(eq(schema.incidents.id, openIncident.id));
      event = 'resolved';
      await enqueueNetworkTransition(tx, target, openIncident.id, 'network_recovered', observedAt);
    }
    await tx
      .update(schema.networkTargets)
      .set({
        consecutiveFailures: failures,
        consecutiveSuccesses: successes,
        lastStatus: result.status,
        lastCheckedAt: observedAt,
        checkStartedAt: null,
        lastLatencyMs: result.latencyMs,
        updatedAt: observedAt,
      })
      .where(eq(schema.networkTargets.id, targetId));
    return { event, consecutiveFailures: failures, consecutiveSuccesses: successes };
  });
}

async function enqueueNetworkTransition(
  tx: Parameters<Parameters<Database['transaction']>[0]>[0],
  target: typeof schema.networkTargets.$inferSelect,
  incidentId: number,
  eventType: 'network_failure' | 'network_recovered',
  occurredAt: Date,
) {
  const recovered = eventType === 'network_recovered';
  await tx.insert(schema.backupNotificationOutbox).values({
    networkTargetId: target.id,
    incidentId,
    conditionKind: `incident-${incidentId}`,
    transitionCount: recovered ? 2 : 1,
    eventType,
    title: recovered ? `NEXUS: ${target.name} recovered` : `NEXUS: ${target.name} unreachable`,
    message: recovered
      ? `${target.name}: monitored connectivity recovered at ${occurredAt.toISOString()}.`
      : `${target.name}: connectivity check failed repeatedly at ${occurredAt.toISOString()}. Check the configured target and network path.`,
    priority: recovered ? 3 : 4,
    tags: recovered ? ['white_check_mark', 'network'] : ['warning', 'network'],
  });
}

export async function listNetworkObservations(db: Database, targetId: number, limit = 50) {
  return db.query.networkObservations.findMany({
    where: eq(schema.networkObservations.targetId, targetId),
    orderBy: [desc(schema.networkObservations.observedAt), desc(schema.networkObservations.id)],
    limit,
  });
}

export async function networkOverview(db: Database, now = new Date()) {
  const [targets, services, incidents] = await Promise.all([
    listNetworkTargets(db),
    db.query.logicalServices.findMany(),
    db.query.incidents.findMany({
      where: and(
        eq(schema.incidents.state, 'open'),
        sql`${schema.incidents.networkTargetId} IS NOT NULL`,
      ),
      columns: { networkTargetId: true },
    }),
  ]);
  const serviceById = new Map(services.map((service) => [service.id, service]));
  const parentById = new Map(targets.map((target) => [target.id, target]));
  const openTargets = new Set(incidents.map((incident) => incident.networkTargetId));
  return {
    targets: targets.map((target) => {
      const stale =
        target.lastCheckedAt !== null &&
        now.getTime() - target.lastCheckedAt.getTime() > target.staleAfterSeconds * 1000;
      const status = !target.enabled
        ? 'disabled'
        : !target.lastCheckedAt
          ? 'unknown'
          : stale
            ? 'stale'
            : openTargets.has(target.id) && target.lastStatus === 'healthy'
              ? 'degraded'
              : target.lastStatus;
      const service =
        target.logicalServiceId === null
          ? null
          : (serviceById.get(target.logicalServiceId) ?? null);
      const parent =
        target.parentTargetId === null ? null : (parentById.get(target.parentTargetId) ?? null);
      const { checkStartedAt: _checkStartedAt, ...publicTarget } = target;
      return {
        ...publicTarget,
        status,
        stale,
        logicalService: service ? { id: service.id, slug: service.slug, name: service.name } : null,
        parent: parent ? { id: parent.id, name: parent.name } : null,
        lastCheckedAt: target.lastCheckedAt?.toISOString() ?? null,
        createdAt: target.createdAt.toISOString(),
        updatedAt: target.updatedAt.toISOString(),
      };
    }),
    telemetry: { vendorAdapters: 'unsupported' as const, icmp: 'unsupported' as const },
  };
}

export async function networkTargetIncidents(db: Database, targetId: number) {
  return db.query.incidents.findMany({
    where: eq(schema.incidents.networkTargetId, targetId),
    orderBy: [desc(schema.incidents.openedAt)],
  });
}
