'use client';

import Link from 'next/link';
import type { OperationsOverview } from '@nexus/contracts';
import { usePolledData } from './api-client';
import { DataState, PageHeader, StatusBadge, formatAge, formatDuration } from './ui';

const healthLabels: Record<OperationsOverview['health']['state'], string> = {
  operational: 'Operational',
  degraded: 'Degraded',
  critical: 'Critical',
  unknown: 'Unknown',
};

export default function Overview() {
  const { data, error, loading, updatedAt } = usePolledData<OperationsOverview>(
    '/api/v1/overview',
    15_000,
  );
  return (
    <>
      <PageHeader
        title="Overview"
        description={
          updatedAt ? `Updated ${updatedAt.toLocaleTimeString()}` : 'Current state of the homelab'
        }
      />
      <DataState loading={loading} error={error} hasData={Boolean(data)}>
        {data && <OverviewBody overview={data} />}
      </DataState>
    </>
  );
}

function OverviewBody({ overview }: { overview: OperationsOverview }) {
  const { health, modules, incidents, attention, recentChanges, components } = overview;
  const worker = components.find((component) => component.component === 'worker');
  return (
    <>
      <section className={`health-banner state-${health.state}`} aria-labelledby="health-state">
        <div>
          <p className="eyebrow">Overall health</p>
          <h2 id="health-state">{healthLabels[health.state]}</h2>
          <p>{health.headline}</p>
        </div>
        {health.reasons.length > 0 && (
          <ul>
            {health.reasons.map((reason) => (
              <li key={reason}>{reason}</li>
            ))}
          </ul>
        )}
      </section>

      <section className="module-grid" aria-label="Module status">
        <ModuleCard
          title="Services"
          href="/services"
          primary={`${modules.services.healthy} of ${modules.services.total - modules.services.disabled} healthy`}
          facts={[
            ['Unhealthy', modules.services.unhealthy],
            ['Stale', modules.services.stale],
            ['Awaiting check', modules.services.pending],
          ]}
          configured={modules.services.total > 0}
        />
        <ModuleCard
          title="Network"
          href="/network"
          primary={`${modules.network.healthy} of ${modules.network.total - modules.network.disabled} reachable`}
          facts={[
            ['Unreachable', modules.network.unreachable],
            ['Degraded', modules.network.degraded],
            ['Stale or unknown', modules.network.stale + modules.network.unknown],
          ]}
          configured={modules.network.total > 0}
        />
        <ModuleCard
          title="Backups"
          href="/backups"
          primary={`${modules.backups.success} of ${modules.backups.total - modules.backups.disabled} succeeded`}
          facts={[
            ['Failed', modules.backups.failure],
            ['Overdue', modules.backups.overdue],
            ['Stale or unknown', modules.backups.stale + modules.backups.unknown],
          ]}
          configured={modules.backups.total > 0}
        />
        <ModuleCard
          title="Docker"
          href="/infrastructure"
          primary={
            modules.docker.inventory === 'available'
              ? `${modules.docker.running} of ${modules.docker.total} running`
              : `Inventory ${modules.docker.inventory}`
          }
          facts={[
            ['Unhealthy', modules.docker.unhealthy],
            ['Stopped', modules.docker.stopped],
            ['No healthcheck', modules.docker.withoutHealthcheck],
          ]}
          configured={modules.docker.inventory !== 'missing'}
        />
        <HostCard host={modules.host} />
        <ModuleCard
          title="Notifications"
          href="/notifications"
          primary={`${overview.notifications.sent} sent`}
          facts={[
            ['Queued', overview.notifications.pending + overview.notifications.retrying],
            ['Failed', overview.notifications.failed],
            ['Unconfigured', overview.notifications.unconfigured],
          ]}
          configured
        />
      </section>

      <div className="split">
        <section className="section" aria-labelledby="attention-heading">
          <h2 id="attention-heading">Needs attention</h2>
          {attention.length ? (
            <ul className="row-list">
              {attention.map((item) => (
                <li key={`${item.title}-${item.href}`}>
                  <Link href={item.href} className="row-link">
                    <StatusBadge status={item.severity} />
                    <span>
                      <strong>{item.title}</strong>
                      <small className="muted">{item.detail}</small>
                    </span>
                  </Link>
                </li>
              ))}
            </ul>
          ) : (
            <div className="empty">Nothing needs attention.</div>
          )}
        </section>

        <section className="section" aria-labelledby="active-heading">
          <h2 id="active-heading">Active incidents ({incidents.open})</h2>
          {incidents.active.length ? (
            <ul className="row-list">
              {incidents.active.map((incident) => (
                <li key={incident.id}>
                  <Link href={`/incidents?id=${incident.id}`} className="row-link">
                    <StatusBadge status={incident.severity} />
                    <span>
                      <strong>{incident.title}</strong>
                      <small className="muted">
                        Opened {formatAge(incident.openedAt)}
                        {incident.acknowledgedAt ? ' · acknowledged' : ''}
                        {incident.affectedServices.length
                          ? ` · affects ${incident.affectedServices.map((item) => item.name).join(', ')}`
                          : ''}
                      </small>
                    </span>
                  </Link>
                </li>
              ))}
            </ul>
          ) : (
            <div className="empty">No open incidents.</div>
          )}
        </section>
      </div>

      <div className="split">
        <section className="section" aria-labelledby="changes-heading">
          <h2 id="changes-heading">Last 24 hours</h2>
          {recentChanges.length ? (
            <ul className="row-list compact">
              {recentChanges.map((change) => (
                <li key={`${change.incidentId}-${change.kind}`}>
                  <Link href={`/incidents?id=${change.incidentId}`} className="row-link">
                    <span className="change-kind">{change.kind}</span>
                    <span>{change.title}</span>
                    <small className="muted">{formatAge(change.at)}</small>
                  </Link>
                </li>
              ))}
            </ul>
          ) : (
            <div className="empty">No incident activity in the last 24 hours.</div>
          )}
        </section>

        <section className="section" aria-labelledby="monitoring-heading">
          <h2 id="monitoring-heading">Monitoring freshness</h2>
          <ul className="row-list compact">
            {components.map((component) => (
              <li key={component.component} className="row-static">
                <StatusBadge
                  status={component.status === 'unconfigured' ? 'unknown' : component.status}
                  label={component.status}
                />
                <span>{component.label}</span>
                <small className="muted">{formatAge(component.lastSuccessAt)}</small>
              </li>
            ))}
          </ul>
          {worker?.status !== 'ok' && (
            <p className="notice tone-warn">
              Results on this page come from the worker. While it is silent they may be out of date.
            </p>
          )}
        </section>
      </div>
    </>
  );
}

function ModuleCard({
  title,
  href,
  primary,
  facts,
  configured,
}: {
  title: string;
  href: string;
  primary: string;
  facts: Array<[string, number]>;
  configured: boolean;
}) {
  return (
    <Link href={href} className="card module-card">
      <h3>{title}</h3>
      {configured ? (
        <>
          <p className="module-primary">{primary}</p>
          <dl>
            {facts.map(([label, value]) => (
              <div key={label}>
                <dt>{label}</dt>
                <dd className={value > 0 ? 'has-value' : undefined}>{value}</dd>
              </div>
            ))}
          </dl>
        </>
      ) : (
        <p className="muted">Not configured</p>
      )}
    </Link>
  );
}

function HostCard({ host }: { host: OperationsOverview['modules']['host'] }) {
  return (
    <Link href="/infrastructure" className="card module-card">
      <h3>Host</h3>
      {host ? (
        <>
          <p className="module-primary">{host.hostname ?? 'Monitored host'}</p>
          {host.stale ? (
            <p>
              <StatusBadge status="stale" /> Last sample {formatAge(host.observedAt)}
            </p>
          ) : (
            <dl>
              <div>
                <dt>CPU</dt>
                <dd>{host.cpuPercent === null ? '—' : `${host.cpuPercent}%`}</dd>
              </div>
              <div>
                <dt>Memory</dt>
                <dd>{host.memoryUsedPercent}%</dd>
              </div>
              <div>
                <dt>Disk</dt>
                <dd>{host.diskUsedPercent}%</dd>
              </div>
              <div>
                <dt>Uptime</dt>
                <dd>{formatDuration(host.uptimeSeconds)}</dd>
              </div>
            </dl>
          )}
        </>
      ) : (
        <p className="muted">Not configured</p>
      )}
    </Link>
  );
}
