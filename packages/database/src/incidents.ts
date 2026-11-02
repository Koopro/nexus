import { and, desc, eq, inArray, lt, sql } from 'drizzle-orm';
import type { Incident, IncidentListQuery } from '@nexus/contracts';
import type { Database } from './index.js';
import * as schema from './schema.js';

type Transaction = Parameters<Parameters<Database['transaction']>[0]>[0];
export type IncidentStore = Database | Transaction;

type DependencyEdge = { sourceServiceId: number; targetServiceId: number };

/** Walks configured dependents: when A depends on B, a fault in B affects A. */
export function dependentServiceIds(rootId: number, dependencies: DependencyEdge[]) {
  const dependents = new Map<number, number[]>();
  for (const { sourceServiceId, targetServiceId } of dependencies) {
    const edges = dependents.get(targetServiceId) ?? [];
    edges.push(sourceServiceId);
    dependents.set(targetServiceId, edges);
  }
  const affected = new Set<number>();
  const pending = [rootId];
  while (pending.length) {
    const current = pending.pop()!;
    for (const dependent of dependents.get(current) ?? []) {
      if (dependent === rootId || affected.has(dependent)) continue;
      affected.add(dependent);
      pending.push(dependent);
    }
  }
  return [...affected];
}

export async function acknowledgeIncident(db: Database, id: number, actor: string, note?: string) {
  return db.transaction(async (tx) => {
    const [incident] = await tx
      .update(schema.incidents)
      .set({ acknowledgedAt: new Date(), acknowledgedBy: actor, acknowledgementNote: note })
      .where(and(eq(schema.incidents.id, id), eq(schema.incidents.state, 'open')))
      .returning();
    if (!incident) return undefined;
    await tx.insert(schema.auditRecords).values({
      action: 'incident.acknowledged',
      actor,
      resourceType: 'incident',
      resourceId: String(id),
      details: JSON.stringify({ note }),
    });
    return incident;
  });
}

/** Operator closure. If the fault persists, the owning monitor opens a new incident. */
export async function resolveIncident(db: Database, id: number, actor: string, note?: string) {
  return db.transaction(async (tx) => {
    const [incident] = await tx
      .update(schema.incidents)
      .set({
        state: 'resolved',
        resolvedAt: new Date(),
        resolvedReason: 'operator',
        resolvedBy: actor,
      })
      .where(and(eq(schema.incidents.id, id), eq(schema.incidents.state, 'open')))
      .returning();
    if (!incident) return undefined;
    await tx.insert(schema.auditRecords).values({
      action: 'incident.resolved',
      actor,
      resourceType: 'incident',
      resourceId: String(id),
      details: JSON.stringify({ note }),
    });
    return incident;
  });
}

type ListedIncident = Pick<
  typeof schema.incidents.$inferSelect,
  | 'id'
  | 'state'
  | 'severity'
  | 'title'
  | 'conditionKind'
  | 'component'
  | 'openedAt'
  | 'resolvedAt'
  | 'resolvedReason'
  | 'resolvedBy'
  | 'acknowledgedAt'
  | 'acknowledgedBy'
  | 'acknowledgementNote'
> & {
  serviceId: number | null;
  serviceName: string | null;
  serviceLogicalId: number | null;
  networkTargetId: number | null;
  targetName: string | null;
  targetLogicalId: number | null;
  backupJobId: number | null;
  jobName: string | null;
  jobLogicalId: number | null;
  logicalServiceId: number | null;
};

async function selectIncidents(db: Database, where: ReturnType<typeof and>, limit: number) {
  const { incidents, services, networkTargets, backupJobs } = schema;
  return db
    .select({
      id: incidents.id,
      state: incidents.state,
      severity: incidents.severity,
      title: incidents.title,
      conditionKind: incidents.conditionKind,
      component: incidents.component,
      openedAt: incidents.openedAt,
      resolvedAt: incidents.resolvedAt,
      resolvedReason: incidents.resolvedReason,
      resolvedBy: incidents.resolvedBy,
      acknowledgedAt: incidents.acknowledgedAt,
      acknowledgedBy: incidents.acknowledgedBy,
      acknowledgementNote: incidents.acknowledgementNote,
      serviceId: incidents.serviceId,
      serviceName: services.name,
      serviceLogicalId: services.logicalServiceId,
      networkTargetId: incidents.networkTargetId,
      targetName: networkTargets.name,
      targetLogicalId: networkTargets.logicalServiceId,
      backupJobId: incidents.backupJobId,
      jobName: backupJobs.name,
      jobLogicalId: backupJobs.logicalServiceId,
      logicalServiceId: incidents.logicalServiceId,
    })
    .from(incidents)
    .leftJoin(services, eq(services.id, incidents.serviceId))
    .leftJoin(networkTargets, eq(networkTargets.id, incidents.networkTargetId))
    .leftJoin(backupJobs, eq(backupJobs.id, incidents.backupJobId))
    .where(where)
    .orderBy(desc(incidents.id))
    .limit(limit);
}

function incidentSubject(row: ListedIncident, serviceNames: Map<number, string>) {
  if (row.serviceId !== null)
    return { type: 'service' as const, id: row.serviceId, name: row.serviceName ?? row.title };
  if (row.networkTargetId !== null)
    return {
      type: 'network_target' as const,
      id: row.networkTargetId,
      name: row.targetName ?? row.title,
    };
  if (row.backupJobId !== null)
    return { type: 'backup_job' as const, id: row.backupJobId, name: row.jobName ?? row.title };
  if (row.logicalServiceId !== null)
    return {
      type: 'logical_service' as const,
      id: row.logicalServiceId,
      name: serviceNames.get(row.logicalServiceId) ?? row.title,
    };
  return { type: 'component' as const, id: null, name: row.component ?? row.title };
}

async function presentIncidents(db: Database, rows: ListedIncident[]): Promise<Incident[]> {
  if (!rows.length) return [];
  const [services, dependencies, notifications] = await Promise.all([
    db.query.logicalServices.findMany({
      columns: { id: true, slug: true, name: true },
    }),
    db.query.serviceDependencies.findMany({
      columns: { sourceServiceId: true, targetServiceId: true },
    }),
    db.query.backupNotificationOutbox.findMany({
      where: inArray(
        schema.backupNotificationOutbox.incidentId,
        rows.map((row) => row.id),
      ),
      columns: {
        id: true,
        incidentId: true,
        eventType: true,
        state: true,
        attempts: true,
        sentAt: true,
        createdAt: true,
      },
      orderBy: [schema.backupNotificationOutbox.id],
    }),
  ]);
  const serviceById = new Map(services.map((service) => [service.id, service]));
  const serviceNames = new Map(services.map((service) => [service.id, service.name]));
  return rows.map((row) => {
    const rootId =
      row.logicalServiceId ?? row.serviceLogicalId ?? row.targetLogicalId ?? row.jobLogicalId;
    return {
      id: row.id,
      state: row.state as Incident['state'],
      severity: row.severity as Incident['severity'],
      title: row.title,
      conditionKind: row.conditionKind,
      subject: incidentSubject(row, serviceNames),
      openedAt: row.openedAt.toISOString(),
      resolvedAt: row.resolvedAt?.toISOString() ?? null,
      resolvedReason: row.resolvedReason,
      resolvedBy: row.resolvedBy,
      acknowledgedAt: row.acknowledgedAt?.toISOString() ?? null,
      acknowledgedBy: row.acknowledgedBy,
      acknowledgementNote: row.acknowledgementNote,
      logicalService: rootId === null ? null : (serviceById.get(rootId) ?? null),
      affectedServices:
        rootId === null
          ? []
          : dependentServiceIds(rootId, dependencies).flatMap((id) => {
              const service = serviceById.get(id);
              return service ? [service] : [];
            }),
      notifications: notifications
        .filter((notification) => notification.incidentId === row.id)
        .map((notification) => ({
          id: notification.id,
          eventType: notification.eventType,
          state: notification.state as Incident['notifications'][number]['state'],
          attempts: notification.attempts,
          sentAt: notification.sentAt?.toISOString() ?? null,
          createdAt: notification.createdAt.toISOString(),
        })),
    };
  });
}

export async function listIncidents(db: Database, query: Partial<IncidentListQuery> = {}) {
  const limit = query.limit ?? 50;
  const { incidents } = schema;
  const rows = await selectIncidents(
    db,
    and(
      query.state && query.state !== 'all' ? eq(incidents.state, query.state) : undefined,
      query.severity ? eq(incidents.severity, query.severity) : undefined,
      query.before ? lt(incidents.id, query.before) : undefined,
    ),
    limit + 1,
  );
  const page = rows.slice(0, limit);
  return {
    data: await presentIncidents(db, page),
    nextBefore: rows.length > limit ? page[page.length - 1]!.id : null,
  };
}

export async function getIncident(db: Database, id: number) {
  const rows = await selectIncidents(db, eq(schema.incidents.id, id), 1);
  return (await presentIncidents(db, rows))[0];
}

export async function openIncidentCounts(db: Database) {
  const [counts] = await db
    .select({
      open: sql<number>`count(*)::integer`,
      critical: sql<number>`count(*) FILTER (WHERE ${schema.incidents.severity} = 'critical')::integer`,
      warning: sql<number>`count(*) FILTER (WHERE ${schema.incidents.severity} = 'warning')::integer`,
      unacknowledged: sql<number>`count(*) FILTER (WHERE ${schema.incidents.acknowledgedAt} IS NULL)::integer`,
    })
    .from(schema.incidents)
    .where(eq(schema.incidents.state, 'open'));
  return counts!;
}
