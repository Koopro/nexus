'use client';
import { useEffect, useMemo, useState } from 'react';
import Link from 'next/link';
import type { InfrastructureOverview } from '@nexus/contracts';
import ServiceTopology from './service-topology';
import BackupVisibility from './backup-visibility';
import NetworkObservability from './network-observability';
import { apiFetch } from './api-client';

type Service = {
  id: number;
  name: string;
  description: string;
  url: string;
  enabled: boolean;
  lastStatus: string | null;
  lastCheckedAt: string | null;
  consecutiveFailures: number;
};
type Incident = {
  id: number;
  serviceId: number;
  state: string;
  openedAt: string;
  acknowledgedAt: string | null;
};
const emptyForm = {
  name: '',
  url: '',
  description: '',
  intervalSeconds: 60,
  failureThreshold: 3,
  expectedStatus: 200,
  enabled: true,
};

export default function Dashboard() {
  const [services, setServices] = useState<Service[]>([]);
  const [incidents, setIncidents] = useState<Incident[]>([]);
  const [loading, setLoading] = useState(true);
  const [showForm, setShowForm] = useState(false);
  const [form, setForm] = useState(emptyForm);
  const [error, setError] = useState('');
  const [infrastructure, setInfrastructure] = useState<InfrastructureOverview | null>(null);
  const [infrastructureError, setInfrastructureError] = useState('');
  const refresh = async () => {
    try {
      const [s, i] = await Promise.all([
        apiFetch('/api/v1/services'),
        apiFetch('/api/v1/incidents'),
      ]);
      setServices((await s.json()).data);
      setIncidents((await i.json()).data);
    } catch {
      setError('Unable to reach the NEXUS API.');
    } finally {
      setLoading(false);
    }
  };
  const refreshInfrastructure = async () => {
    try {
      const response = await apiFetch('/api/v1/infrastructure/overview');
      if (!response.ok) throw new Error('Infrastructure endpoint unavailable');
      const body: { data: InfrastructureOverview } = await response.json();
      setInfrastructure(body.data);
      setInfrastructureError('');
    } catch {
      setInfrastructureError('Infrastructure data could not be loaded.');
    }
  };
  useEffect(() => {
    void refresh();
    void refreshInfrastructure();
    const timer = window.setInterval(() => void refreshInfrastructure(), 30_000);
    return () => window.clearInterval(timer);
  }, []);
  const healthy = useMemo(
    () => services.filter((service) => service.lastStatus === 'healthy').length,
    [services],
  );
  const save = async (event: React.FormEvent) => {
    event.preventDefault();
    setError('');
    const response = await apiFetch('/api/v1/services', {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify(form),
    });
    if (!response.ok) {
      const body = await response.json();
      setError(body.error?.message ?? 'Could not save service.');
      return;
    }
    setShowForm(false);
    setForm(emptyForm);
    await refresh();
  };
  return (
    <main className="shell">
      <header className="header">
        <div>
          <div className="eyebrow">Private operations control plane</div>
          <h1>NEXUS</h1>
          <p className="muted">Live service health from explicitly configured checks.</p>
        </div>
        <button className="button" onClick={() => setShowForm(true)}>
          + Add service
        </button>
      </header>
      <section className="summary">
        <div className="card">
          <div className="muted">Configured services</div>
          <div className="metric">{services.length}</div>
        </div>
        <div className="card">
          <div className="muted">Healthy now</div>
          <div className="metric good">{healthy}</div>
        </div>
        <div className="card">
          <div className="muted">Open incidents</div>
          <div className={`metric ${incidents.length ? 'bad' : 'good'}`}>{incidents.length}</div>
        </div>
      </section>
      <ServiceTopology />
      <NetworkObservability />
      <BackupVisibility />
      <section className="section">
        <div className="topline">
          <h2>Service inventory</h2>
          <span className="muted">
            {loading ? 'Loading observations…' : 'Worker checks run on schedule'}
          </span>
        </div>
        {services.length ? (
          <div className="grid">
            {services.map((service) => (
              <Link href={`/services/${service.id}`} className="card service" key={service.id}>
                <div className="topline">
                  <strong>{service.name}</strong>
                  <span className={`status ${service.lastStatus ?? ''}`}>
                    <i className="dot" />
                    {service.lastStatus ?? 'pending'}
                  </span>
                </div>
                <div className="url">{service.url}</div>
                <div className="muted">
                  {service.lastCheckedAt
                    ? `Last check ${new Date(service.lastCheckedAt).toLocaleString()}`
                    : 'Awaiting first check'}
                </div>
              </Link>
            ))}
          </div>
        ) : (
          <div className="empty">
            No service is configured yet. Add a test endpoint that you explicitly control.
          </div>
        )}
      </section>
      <section className="section">
        <div className="topline">
          <h2>Infrastructure</h2>
          <span className="muted">
            {!infrastructure
              ? 'Loading collector data…'
              : !infrastructure.host
                ? 'No host sample'
                : infrastructure.stale
                  ? 'Host metrics are stale'
                  : infrastructure.available
                    ? 'Read-only host metrics'
                    : 'Host collector unavailable'}
          </span>
        </div>
        {infrastructureError ? (
          <div className="empty">{infrastructureError}</div>
        ) : !infrastructure ? (
          <div className="empty">Loading host metrics and Docker inventory…</div>
        ) : !infrastructure.host ? (
          <div className="empty">
            No host collector has reported yet. Configure the optional, read-only collector on the
            monitored Ubuntu host.
          </div>
        ) : (
          <>
            <div className="summary infra-summary">
              <div className="card">
                <div className="muted">CPU</div>
                <div className="metric">
                  {infrastructure.host.cpuPercent ?? '—'}
                  {infrastructure.host.cpuPercent !== null && '%'}
                </div>
              </div>
              <div className="card">
                <div className="muted">Memory available</div>
                <div className="metric">
                  {formatBytes(infrastructure.host.memoryAvailableBytes)}{' '}
                  <small>/ {formatBytes(infrastructure.host.memoryTotalBytes)}</small>
                </div>
              </div>
              <div className="card">
                <div className="muted">Disk available</div>
                <div className="metric">
                  {formatBytes(infrastructure.host.diskAvailableBytes)}{' '}
                  <small>/ {formatBytes(infrastructure.host.diskTotalBytes)}</small>
                </div>
              </div>
              <div className="card">
                <div className="muted">Host uptime</div>
                <div className="metric">{formatDuration(infrastructure.host.uptimeSeconds)}</div>
              </div>
              <div className="card">
                <div className="muted">Network received</div>
                <div className="metric">{formatBytes(infrastructure.host.networkRxBytes)}</div>
                <small className="muted">Aggregate non-loopback bytes</small>
              </div>
              <div className="card">
                <div className="muted">Network sent</div>
                <div className="metric">{formatBytes(infrastructure.host.networkTxBytes)}</div>
                <small className="muted">Aggregate non-loopback bytes</small>
              </div>
            </div>
            <div className="topline">
              <h3>Docker inventory</h3>
              <span className="muted">
                {!infrastructure.dockerAvailable
                  ? 'Docker inventory unavailable'
                  : `${infrastructure.containers.length} containers`}
              </span>
            </div>
            {!infrastructure.dockerAvailable ? (
              <div className="empty">
                Docker inventory is unavailable. Host metrics may still be current; the dashboard
                retries automatically.
              </div>
            ) : infrastructure.containers.length ? (
              <div className="container-list">
                {infrastructure.containers.map((container) => (
                  <div className="card container-row" key={container.containerId}>
                    <strong>{container.name}</strong>
                    <span
                      className={`status ${
                        container.state === 'running' &&
                        (container.health === null || container.health === 'healthy')
                          ? 'healthy'
                          : 'unhealthy'
                      }`}
                    >
                      <i className="dot" />
                      {container.health ?? container.state}
                    </span>
                    <span className="muted">
                      {container.image} · restarts {container.restartCount} · {container.status} ·{' '}
                      {container.startedAt
                        ? container.state === 'running'
                          ? `up ${formatElapsed(container.startedAt)}`
                          : `last started ${formatElapsed(container.startedAt)} ago`
                        : 'uptime unavailable'}
                    </span>
                  </div>
                ))}
              </div>
            ) : (
              <div className="empty">The collector reported no containers.</div>
            )}
          </>
        )}
      </section>
      <section className="section">
        <h2>Incidents</h2>
        {incidents.length ? (
          <div className="grid">
            {incidents.map((incident) => (
              <div className="card" key={incident.id}>
                <span className="status unhealthy">
                  <i className="dot" />
                  open
                </span>
                <p>Service #{incident.serviceId}</p>
                <span className="muted">Opened {new Date(incident.openedAt).toLocaleString()}</span>
              </div>
            ))}
          </div>
        ) : (
          <div className="empty">No open incidents.</div>
        )}
      </section>
      {showForm && (
        <div className="modal">
          <form className="card form" onSubmit={save}>
            <div className="topline">
              <h2>Add monitored service</h2>
              <button type="button" className="button" onClick={() => setShowForm(false)}>
                Close
              </button>
            </div>
            <p className="muted">Only enter an HTTP(S) endpoint you intend NEXUS to probe.</p>
            <div className="fields">
              <label>
                Name
                <input
                  required
                  value={form.name}
                  onChange={(e) => setForm({ ...form, name: e.target.value })}
                />
              </label>
              <label>
                Health URL
                <input
                  required
                  type="url"
                  placeholder="https://status.example.internal/health"
                  value={form.url}
                  onChange={(e) => setForm({ ...form, url: e.target.value })}
                />
              </label>
              <label>
                Description
                <input
                  value={form.description}
                  onChange={(e) => setForm({ ...form, description: e.target.value })}
                />
              </label>
            </div>
            {error && <p className="error">{error}</p>}
            <div className="actions">
              <button className="button" type="submit">
                Save service
              </button>
            </div>
          </form>
        </div>
      )}
    </main>
  );
}

function formatBytes(value: number) {
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let amount = value;
  let unit = 0;
  while (amount >= 1024 && unit < units.length - 1) {
    amount /= 1024;
    unit += 1;
  }
  return `${amount.toFixed(amount >= 10 || unit === 0 ? 0 : 1)} ${units[unit]}`;
}

function formatDuration(seconds: number) {
  const days = Math.floor(seconds / 86_400);
  const hours = Math.floor((seconds % 86_400) / 3_600);
  const minutes = Math.floor((seconds % 3_600) / 60);
  return [days && `${days}d`, hours && `${hours}h`, `${minutes}m`].filter(Boolean).join(' ');
}

function formatElapsed(startedAt: string) {
  return formatDuration(Math.max(0, Math.floor((Date.now() - Date.parse(startedAt)) / 1000)));
}
