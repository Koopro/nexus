import { desc, gte, or, sql } from 'drizzle-orm';
import type { ComponentHealth, OperationsOverview, OverallHealthState } from '@nexus/contracts';
import type { Database } from './index.js';
import { latestHostMetrics, listDockerContainers, listServices, serviceStatus } from './index.js';
import { backupOverview } from './backups.js';
import { listComponentHealth } from './components.js';
import { listIncidents, openIncidentCounts } from './incidents.js';
import { networkOverview } from './network.js';
import { notificationSummary } from './notifications.js';
import { getServiceTopology } from './topology.js';
import * as schema from './schema.js';

type HealthInput = {
  worker: ComponentHealth['status'];
  collector: ComponentHealth['status'];
  incidents: { critical: number; warning: number };
  /** Enabled checks and jobs across modules. */
  monitored: number;
  /** Enabled items with no current result: stale, pending, or never reported. */
  withoutCurrentData: number;
  /** Enabled items currently reporting a fault that has not reached an incident threshold. */
  faulted: number;
  failedNotifications: number;
};

/**
 * "Operational" is a positive claim, so it needs a live worker, at least one monitored item, and a
 * current healthy result for every item. Anything less is degraded, critical, or unknown.
 */
export function deriveOverallHealth(input: HealthInput): {
  state: OverallHealthState;
  headline: string;
  reasons: string[];
} {
  const reasons: string[] = [];
  const count = (value: number, noun: string) => `${value} ${noun}${value === 1 ? '' : 's'}`;
  if (input.incidents.critical)
    reasons.push(`${count(input.incidents.critical, 'critical incident')} open`);
  if (input.incidents.warning)
    reasons.push(`${count(input.incidents.warning, 'warning incident')} open`);
  const workerSilent = input.worker !== 'ok';
  if (workerSilent)
    reasons.push(
      input.worker === 'missing'
        ? 'Monitoring worker has never reported'
        : 'Monitoring worker has stopped reporting, so all results below may be out of date',
    );
  if (input.collector === 'failing') reasons.push('Host collector is failing');
  if (input.faulted) reasons.push(`${count(input.faulted, 'check')} reporting a fault`);
  if (input.withoutCurrentData)
    reasons.push(`${count(input.withoutCurrentData, 'check')} without current data`);
  if (input.failedNotifications)
    reasons.push(`${count(input.failedNotifications, 'notification')} failed to deliver`);

  if (input.incidents.critical)
    return { state: 'critical', headline: 'Critical incidents need attention', reasons };
  if (workerSilent) return { state: 'unknown', headline: 'Health cannot be confirmed', reasons };
  if (input.monitored === 0 && input.collector !== 'ok') {
    reasons.push('Nothing is being monitored yet');
    return { state: 'unknown', headline: 'No monitoring is configured', reasons };
  }
  if (
    input.incidents.warning ||
    input.faulted ||
    input.collector === 'failing' ||
    input.failedNotifications
  )
    return { state: 'degraded', headline: 'Some monitored items need attention', reasons };
  if (input.withoutCurrentData)
    return { state: 'unknown', headline: 'Some results are not current', reasons };
  return { state: 'operational', headline: 'All monitored items are healthy', reasons };
}

function tally<T extends string>(values: T[]) {
  const counts = new Map<T, number>();
  for (const value of values) counts.set(value, (counts.get(value) ?? 0) + 1);
  return (key: T) => counts.get(key) ?? 0;
}

export async function operationsOverview(
  db: Database,
  maxInfrastructureAgeSeconds: number,
  now = new Date(),
): Promise<OperationsOverview> {
  const dayAgo = new Date(now.getTime() - 86_400_000);
  const weekAgo = new Date(now.getTime() - 7 * 86_400_000);
  const [
    components,
    services,
    network,
    backups,
    topology,
    host,
    containers,
    counts,
    active,
    resolved,
    notifications,
    recent,
  ] = await Promise.all([
    listComponentHealth(db, now),
    listServices(db),
    networkOverview(db, now),
    backupOverview(db, now),
    getServiceTopology(db, maxInfrastructureAgeSeconds),
    latestHostMetrics(db),
    listDockerContainers(db),
    openIncidentCounts(db),
    listIncidents(db, { state: 'open', limit: 20 }),
    listIncidents(db, { state: 'resolved', limit: 10 }),
    notificationSummary(db),
    db.query.incidents.findMany({
      where: or(
        gte(schema.incidents.openedAt, dayAgo),
        gte(schema.incidents.resolvedAt, dayAgo),
        gte(schema.incidents.acknowledgedAt, dayAgo),
      ),
      orderBy: [desc(sql`greatest(${schema.incidents.openedAt}, ${schema.incidents.resolvedAt})`)],
      limit: 15,
    }),
  ]);

  const serviceCount = tally(services.map((service) => serviceStatus(service, now)));
  const networkCount = tally(network.targets.map((target) => target.status ?? 'unknown'));
  const enabledJobs = backups.filter((job) => job.enabled);
  const backupCount = tally(enabledJobs.map((job) => job.status));
  const logicalCount = tally(topology.services.map((service) => service.status));
  const dockerFresh = topology.inventory.status === 'available';
  const observedContainers = dockerFresh ? containers : [];
  const isStopped = (state: string) => state === 'exited' || state === 'dead';
  const worker = components.find((item) => item.component === 'worker')!.status;
  const collector = components.find((item) => item.component === 'collector')!.status;

  const hostStale =
    !host || now.getTime() - host.observedAt.getTime() > maxInfrastructureAgeSeconds * 1000;
  const modules: OperationsOverview['modules'] = {
    services: {
      total: services.length,
      healthy: serviceCount('healthy'),
      unhealthy: serviceCount('unhealthy'),
      stale: serviceCount('stale'),
      pending: serviceCount('pending'),
      disabled: serviceCount('disabled'),
    },
    network: {
      total: network.targets.length,
      healthy: networkCount('healthy'),
      degraded: networkCount('degraded'),
      unreachable: networkCount('unreachable'),
      stale: networkCount('stale'),
      unknown: networkCount('unknown'),
      disabled: networkCount('disabled'),
    },
    backups: {
      total: backups.length,
      success: backupCount('success'),
      failure: backupCount('failure'),
      running: backupCount('running'),
      overdue: backupCount('overdue'),
      stale: backupCount('stale'),
      unknown: backupCount('unknown'),
      disabled: backups.length - enabledJobs.length,
    },
    logicalServices: {
      total: topology.services.length,
      healthy: logicalCount('healthy'),
      degraded: logicalCount('degraded'),
      unhealthy: logicalCount('unhealthy'),
      other: logicalCount('unknown') + logicalCount('stale') + logicalCount('unavailable'),
    },
    docker: {
      inventory: topology.inventory.status,
      total: observedContainers.length,
      running: observedContainers.filter((container) => container.state === 'running').length,
      unhealthy: observedContainers.filter((container) => container.health === 'unhealthy').length,
      stopped: observedContainers.filter((container) => isStopped(container.state)).length,
      withoutHealthcheck: observedContainers.filter(
        (container) => container.state === 'running' && container.health === null,
      ).length,
    },
    host: host
      ? {
          hostname: host.hostname,
          observedAt: host.observedAt.toISOString(),
          stale: hostStale,
          cpuPercent: host.cpuPercent,
          memoryUsedPercent: percent(
            host.memoryTotalBytes - host.memoryAvailableBytes,
            host.memoryTotalBytes,
          ),
          diskUsedPercent: percent(
            host.diskTotalBytes - host.diskAvailableBytes,
            host.diskTotalBytes,
          ),
          uptimeSeconds: host.uptimeSeconds,
        }
      : null,
  };

  const monitored =
    modules.services.total -
    modules.services.disabled +
    (modules.network.total - modules.network.disabled) +
    enabledJobs.length;
  const withoutCurrentData =
    modules.services.stale +
    modules.services.pending +
    modules.network.stale +
    modules.network.unknown +
    modules.backups.stale +
    modules.backups.unknown;
  const faulted =
    modules.services.unhealthy +
    modules.network.degraded +
    modules.network.unreachable +
    modules.backups.failure +
    modules.backups.overdue;

  const attention: OperationsOverview['attention'] = [];
  for (const incident of active.data.filter((item) => !item.acknowledgedAt))
    attention.push({
      severity: incident.severity,
      title: incident.title,
      detail: `Opened ${incident.openedAt}. Not acknowledged.`,
      href: `/incidents?id=${incident.id}`,
    });
  if (worker !== 'ok')
    attention.push({
      severity: 'critical',
      title: 'Monitoring worker is not reporting',
      detail: 'Check the worker container. No notification can be sent while it is down.',
      href: '/settings',
    });
  if (notifications.failed)
    attention.push({
      severity: 'warning',
      title: `${notifications.failed} notification(s) failed`,
      detail: 'Retries are exhausted. Review delivery history.',
      href: '/notifications',
    });
  if (modules.backups.unknown)
    attention.push({
      severity: 'info',
      title: `${modules.backups.unknown} backup job(s) have never reported`,
      detail: 'No report has arrived, so the state of these backups is unknown.',
      href: '/backups',
    });
  if (collector === 'unconfigured' || collector === 'missing')
    attention.push({
      severity: 'info',
      title: 'Host and Docker monitoring are not configured',
      detail: 'The optional host collector has not been connected.',
      href: '/infrastructure',
    });

  const recentChanges: OperationsOverview['recentChanges'] = recent
    .flatMap((incident) => {
      const event = (at: Date | null, kind: 'opened' | 'acknowledged' | 'resolved') =>
        at && at >= dayAgo
          ? [
              {
                at: at.toISOString(),
                kind,
                incidentId: incident.id,
                title: incident.title,
                severity: incident.severity as 'critical' | 'warning',
              },
            ]
          : [];
      return [
        ...event(incident.openedAt, 'opened'),
        ...event(incident.acknowledgedAt, 'acknowledged'),
        ...event(incident.resolvedAt, 'resolved'),
      ];
    })
    .sort((left, right) => right.at.localeCompare(left.at))
    .slice(0, 15);

  return {
    generatedAt: now.toISOString(),
    health: deriveOverallHealth({
      worker,
      collector,
      incidents: counts,
      monitored,
      withoutCurrentData,
      faulted,
      failedNotifications: notifications.failed,
    }),
    components,
    modules,
    incidents: {
      ...counts,
      active: active.data,
      recentlyResolved: resolved.data.filter(
        (incident) => incident.resolvedAt && new Date(incident.resolvedAt) >= weekAgo,
      ),
    },
    notifications,
    attention,
    recentChanges,
  };
}

/** Planner estimates are enough for a capacity view and never scan the large history tables. */
export async function storageStatus(db: Database) {
  const [migrations, tables] = await Promise.all([
    db.execute<{ applied: number; latest: string | null }>(
      sql`SELECT count(*)::integer AS applied, max(created_at)::text AS latest
          FROM drizzle.__drizzle_migrations`,
    ),
    db.execute<{ table: string; estimatedRows: number }>(
      sql`SELECT c.relname AS "table", greatest(c.reltuples, 0)::bigint::integer AS "estimatedRows"
          FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
          WHERE n.nspname = 'public' AND c.relkind = 'r'
          ORDER BY c.relname`,
    ),
  ]);
  const latest = migrations.rows[0]?.latest;
  return {
    migrations: {
      applied: migrations.rows[0]?.applied ?? 0,
      latestAppliedAt: latest ? new Date(Number(latest)).toISOString() : null,
    },
    storage: tables.rows,
  };
}

function percent(part: number, total: number) {
  return total > 0 ? Math.round((part / total) * 100) : 0;
}
