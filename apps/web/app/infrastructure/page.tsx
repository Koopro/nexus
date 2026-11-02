'use client';

import type { InfrastructureOverview } from '@nexus/contracts';
import { usePolledData } from '../api-client';
import { DataState, PageHeader, StatusBadge, formatAge, formatBytes, formatDuration } from '../ui';

function containerStatus(container: InfrastructureOverview['containers'][number]) {
  if (container.health) return container.health;
  // Running without a healthcheck proves the process exists, not that the service works.
  return container.state === 'running' ? 'unknown' : container.state;
}

export default function InfrastructurePage() {
  const { data, error, loading } = usePolledData<InfrastructureOverview>(
    '/api/v1/infrastructure/overview',
  );
  return (
    <>
      <PageHeader
        title="Hosts & Docker"
        description="Read-only metrics and inventory from the host collector."
      />
      <DataState loading={loading} error={error} hasData={Boolean(data)}>
        {data && <Infrastructure data={data} />}
      </DataState>
    </>
  );
}

function Infrastructure({ data }: { data: InfrastructureOverview }) {
  const { host } = data;
  if (!host)
    return (
      <div className="empty">
        No host collector has reported yet. See the collector guide to connect the monitored host.
      </div>
    );
  return (
    <>
      {data.stale && (
        <p className="notice tone-warn" role="alert">
          Host metrics are stale. The last sample arrived {formatAge(host.observedAt)}, so these
          values may no longer be true.
        </p>
      )}
      <section className="section" aria-labelledby="host-heading">
        <div className="topline">
          <h2 id="host-heading">{host.hostname ?? 'Monitored host'}</h2>
          <span className="muted">Sampled {formatAge(host.observedAt)}</span>
        </div>
        <div className="summary-row">
          <Metric label="CPU" value={host.cpuPercent === null ? '—' : `${host.cpuPercent}%`} />
          <Metric
            label="Memory available"
            value={formatBytes(host.memoryAvailableBytes)}
            detail={`of ${formatBytes(host.memoryTotalBytes)}`}
          />
          <Metric
            label="Disk available"
            value={formatBytes(host.diskAvailableBytes)}
            detail={`of ${formatBytes(host.diskTotalBytes)}`}
          />
          <Metric label="Host uptime" value={formatDuration(host.uptimeSeconds)} />
          <Metric
            label="Network received"
            value={formatBytes(host.networkRxBytes)}
            detail="Aggregate non-loopback bytes"
          />
          <Metric
            label="Network sent"
            value={formatBytes(host.networkTxBytes)}
            detail="Aggregate non-loopback bytes"
          />
        </div>
      </section>
      <section className="section" aria-labelledby="docker-heading">
        <div className="topline">
          <h2 id="docker-heading">Docker inventory</h2>
          <span className="muted">
            {data.dockerAvailable
              ? `${data.containers.length} containers`
              : 'Docker inventory unavailable'}
          </span>
        </div>
        {!data.dockerAvailable ? (
          <div className="empty">
            Docker inventory is unavailable. Host metrics may still be current.
          </div>
        ) : data.containers.length ? (
          <div className="table-wrap">
            <table>
              <thead>
                <tr>
                  <th scope="col">Container</th>
                  <th scope="col">Status</th>
                  <th scope="col">Image</th>
                  <th scope="col">Restarts</th>
                  <th scope="col">Detail</th>
                </tr>
              </thead>
              <tbody>
                {data.containers.map((container) => (
                  <tr key={container.containerId}>
                    <td>{container.name}</td>
                    <td>
                      <StatusBadge status={containerStatus(container)} />
                    </td>
                    <td>{container.image}</td>
                    <td>{container.restartCount}</td>
                    <td>{container.status}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        ) : (
          <div className="empty">The collector reported no containers.</div>
        )}
      </section>
    </>
  );
}

function Metric({ label, value, detail }: { label: string; value: string; detail?: string }) {
  return (
    <div className="card">
      <div className="muted">{label}</div>
      <div className="metric">{value}</div>
      {detail && <small className="muted">{detail}</small>}
    </div>
  );
}
