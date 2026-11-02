import { and, eq, sql } from 'drizzle-orm';
import type { ComponentHealth } from '@nexus/contracts';
import type { Database } from './index.js';
import type { IncidentStore } from './incidents.js';
import { getServiceTopology } from './topology.js';
import * as schema from './schema.js';

/** Consecutive failures before a monitoring component opens an incident. */
export const COMPONENT_FAILURE_THRESHOLD = 3;
/** The heartbeat runs every 30 seconds, so two missed beats mean the worker stopped. */
export const WORKER_STALE_SECONDS = 120;

export const componentLabels: Record<string, string> = {
  worker: 'Monitoring worker',
  collector: 'Host collector',
  docker: 'Docker inventory',
  'service-checks': 'HTTP service checks',
  'network-checks': 'Network checks',
  'backup-evaluation': 'Backup evaluation',
  'notification-delivery': 'Notification delivery',
  retention: 'Data retention',
};

export type ComponentResult =
  { status: 'ok' } | { status: 'unconfigured' } | { status: 'failing'; error: string };

async function notifyTransition(
  tx: IncidentStore,
  incidentId: number,
  title: string,
  eventType: 'incident_failure' | 'incident_recovered',
) {
  const recovered = eventType === 'incident_recovered';
  await tx
    .insert(schema.backupNotificationOutbox)
    .values({
      incidentId,
      conditionKind: 'incident',
      transitionCount: recovered ? 2 : 1,
      eventType,
      title: recovered ? `NEXUS: ${title} recovered` : `NEXUS: ${title}`,
      message: recovered
        ? `${title}: condition cleared. Review the incident history in NEXUS.`
        : `${title}. Review the incident in NEXUS.`,
      priority: recovered ? 3 : 4,
      tags: recovered ? ['white_check_mark'] : ['warning'],
    })
    .onConflictDoNothing();
}

export async function recordComponentResult(
  db: Database,
  component: string,
  result: ComponentResult,
  now = new Date(),
) {
  return db.transaction(async (tx) => {
    const failing = result.status === 'failing';
    const [row] = await tx
      .insert(schema.componentStatus)
      .values({
        component,
        status: result.status,
        consecutiveFailures: failing ? 1 : 0,
        lastSuccessAt: result.status === 'ok' ? now : null,
        lastFailureAt: failing ? now : null,
        lastError: failing ? result.error : null,
        updatedAt: now,
      })
      .onConflictDoUpdate({
        target: schema.componentStatus.component,
        set: failing
          ? {
              status: 'failing',
              consecutiveFailures: sql`${schema.componentStatus.consecutiveFailures} + 1`,
              lastFailureAt: now,
              lastError: result.error,
              updatedAt: now,
            }
          : {
              status: result.status,
              consecutiveFailures: 0,
              ...(result.status === 'ok' ? { lastSuccessAt: now } : {}),
              lastError: null,
              updatedAt: now,
            },
      })
      .returning();
    const open = await tx.query.incidents.findFirst({
      where: and(eq(schema.incidents.component, component), eq(schema.incidents.state, 'open')),
    });
    const label = componentLabels[component] ?? component;
    if (failing && !open && row!.consecutiveFailures >= COMPONENT_FAILURE_THRESHOLD) {
      const title = `${label} failing`;
      const [incident] = await tx
        .insert(schema.incidents)
        .values({ component, severity: 'warning', title, openedAt: now })
        .onConflictDoNothing()
        .returning();
      if (incident) await notifyTransition(tx, incident.id, title, 'incident_failure');
    } else if (!failing && open) {
      await tx
        .update(schema.incidents)
        .set({
          state: 'resolved',
          resolvedAt: now,
          resolvedReason: result.status === 'ok' ? 'recovered' : 'monitoring_disabled',
        })
        .where(eq(schema.incidents.id, open.id));
      if (result.status === 'ok')
        await notifyTransition(tx, open.id, open.title, 'incident_recovered');
    }
    return row!;
  });
}

export async function listComponentHealth(db: Database, now = new Date()) {
  const rows = await db.query.componentStatus.findMany();
  const byComponent = new Map(rows.map((row) => [row.component, row]));
  const components = Object.keys(componentLabels);
  for (const row of rows) if (!components.includes(row.component)) components.push(row.component);
  return components.map((component): ComponentHealth => {
    const row = byComponent.get(component);
    const label = componentLabels[component] ?? component;
    if (!row)
      return {
        component,
        label,
        status: 'missing',
        consecutiveFailures: 0,
        lastSuccessAt: null,
        lastFailureAt: null,
        lastError: null,
      };
    const stale =
      component === 'worker' &&
      (!row.lastSuccessAt ||
        now.getTime() - row.lastSuccessAt.getTime() > WORKER_STALE_SECONDS * 1000);
    return {
      component,
      label,
      status: stale ? 'stale' : (row.status as ComponentHealth['status']),
      consecutiveFailures: row.consecutiveFailures,
      lastSuccessAt: row.lastSuccessAt?.toISOString() ?? null,
      lastFailureAt: row.lastFailureAt?.toISOString() ?? null,
      lastError: row.lastError,
    };
  });
}

/**
 * A mapped service whose fresh observations are unhealthy holds one incident. Stale or missing
 * inventory proves nothing, so it neither opens an incident nor claims a recovery.
 */
export async function reconcileLogicalServiceIncidents(
  db: Database,
  maxAgeSeconds: number,
  now = new Date(),
) {
  const topology = await getServiceTopology(db, maxAgeSeconds);
  if (topology.inventory.status !== 'available') return;
  for (const service of topology.services) {
    await db.transaction(async (tx) => {
      const open = await tx.query.incidents.findFirst({
        where: and(
          eq(schema.incidents.logicalServiceId, service.id),
          eq(schema.incidents.state, 'open'),
        ),
      });
      if (service.enabled && service.status === 'unhealthy' && !open) {
        const title = `${service.name} unhealthy`;
        const [incident] = await tx
          .insert(schema.incidents)
          .values({ logicalServiceId: service.id, severity: 'critical', title, openedAt: now })
          .onConflictDoNothing()
          .returning();
        if (incident) await notifyTransition(tx, incident.id, title, 'incident_failure');
      } else if (open && (!service.enabled || service.status !== 'unhealthy')) {
        await tx
          .update(schema.incidents)
          .set({
            state: 'resolved',
            resolvedAt: now,
            resolvedReason: service.enabled ? 'recovered' : 'monitoring_disabled',
          })
          .where(eq(schema.incidents.id, open.id));
        if (service.enabled) await notifyTransition(tx, open.id, open.title, 'incident_recovered');
      }
    });
  }
}
