'use client';

import { useCallback, useEffect, useMemo, useState } from 'react';
import { apiFetch } from './api-client';

type TargetStatus = 'healthy' | 'degraded' | 'unreachable' | 'unknown' | 'stale' | 'disabled';
type Target = {
  id: number;
  name: string;
  targetType: string;
  checkType: 'http' | 'tcp' | 'dns';
  host: string;
  url: string | null;
  port: number | null;
  resolver: string | null;
  expectedStatus: number | null;
  description: string;
  tags: string[];
  location: string | null;
  logicalServiceId: number | null;
  parentTargetId: number | null;
  enabled: boolean;
  intervalSeconds: number;
  timeoutMs: number;
  staleAfterSeconds: number;
  failureThreshold: number;
  recoveryThreshold: number;
  consecutiveFailures: number;
  consecutiveSuccesses: number;
  lastStatus: 'healthy' | 'degraded' | 'unreachable' | null;
  lastCheckedAt: string | null;
  lastLatencyMs: number | null;
  status: TargetStatus;
  stale: boolean;
  logicalService: { id: number; slug: string; name: string } | null;
  parent: { id: number; name: string } | null;
};
type Observation = {
  id: number;
  status: 'healthy' | 'degraded' | 'unreachable';
  latencyMs: number | null;
  statusCode: number | null;
  errorCode: string | null;
  observedAt: string;
};
type Incident = {
  id: number;
  state: string;
  openedAt: string;
  resolvedAt: string | null;
  resolvedReason: string | null;
};
type Service = { id: number; slug: string; name: string };
type TargetForm = {
  name: string;
  targetType: string;
  checkType: 'http' | 'tcp' | 'dns';
  host: string;
  url: string;
  port: string;
  resolver: string;
  expectedStatus: string;
  description: string;
  tags: string;
  location: string;
  logicalServiceId: string;
  parentTargetId: string;
  intervalSeconds: string;
  timeoutMs: string;
  staleAfterSeconds: string;
  failureThreshold: string;
  recoveryThreshold: string;
  enabled: boolean;
};

const blankForm: TargetForm = {
  name: '',
  targetType: 'network_device',
  checkType: 'tcp',
  host: '',
  url: '',
  port: '443',
  resolver: '',
  expectedStatus: '200',
  description: '',
  tags: '',
  location: '',
  logicalServiceId: '',
  parentTargetId: '',
  intervalSeconds: '60',
  timeoutMs: '3000',
  staleAfterSeconds: '180',
  failureThreshold: '3',
  recoveryThreshold: '1',
  enabled: true,
};

const targetKinds = [
  ['network_device', 'Network device'],
  ['host', 'Host or server'],
  ['gateway', 'Gateway'],
  ['dns_resolver', 'DNS resolver'],
  ['tcp_service', 'TCP service'],
  ['http_endpoint', 'HTTP(S) endpoint'],
];

function formatTime(value: string | null) {
  return value ? new Date(value).toLocaleString() : 'Never';
}

function statusLabel(status: TargetStatus) {
  return status.replace('_', ' ');
}

function formFromTarget(target: Target): TargetForm {
  return {
    name: target.name,
    targetType: target.targetType,
    checkType: target.checkType,
    host: target.host,
    url: target.url ?? '',
    port: target.port?.toString() ?? '',
    resolver: target.resolver ?? '',
    expectedStatus: target.expectedStatus?.toString() ?? '',
    description: target.description,
    tags: target.tags.join(', '),
    location: target.location ?? '',
    logicalServiceId: target.logicalServiceId?.toString() ?? '',
    parentTargetId: target.parentTargetId?.toString() ?? '',
    intervalSeconds: target.intervalSeconds.toString(),
    timeoutMs: target.timeoutMs.toString(),
    staleAfterSeconds: target.staleAfterSeconds.toString(),
    failureThreshold: target.failureThreshold.toString(),
    recoveryThreshold: target.recoveryThreshold.toString(),
    enabled: target.enabled,
  };
}

async function responseError(response: Response) {
  try {
    const body = await response.json();
    return body?.error?.message ?? 'Network request failed.';
  } catch {
    return 'Network request failed.';
  }
}

export default function NetworkObservability() {
  const [targets, setTargets] = useState<Target[]>([]);
  const [services, setServices] = useState<Service[]>([]);
  const [observations, setObservations] = useState<Observation[]>([]);
  const [incidents, setIncidents] = useState<Incident[]>([]);
  const [selectedId, setSelectedId] = useState<number | null>(null);
  const [filter, setFilter] = useState('');
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [saveError, setSaveError] = useState('');
  const [busy, setBusy] = useState(false);
  const [form, setForm] = useState<TargetForm>(blankForm);
  const [formMode, setFormMode] = useState<'create' | 'edit' | null>(null);

  const refresh = useCallback(async () => {
    try {
      const [networkResponse, serviceResponse] = await Promise.all([
        apiFetch('/api/v1/network/overview'),
        apiFetch('/api/v1/logical-services'),
      ]);
      if (!networkResponse.ok) throw new Error(await responseError(networkResponse));
      const body: { data: { targets: Target[]; telemetry: object } } = await networkResponse.json();
      setTargets(body.data.targets);
      if (serviceResponse.ok) {
        const serviceBody: { data: Service[] } = await serviceResponse.json();
        setServices(serviceBody.data);
      }
      const nextId =
        selectedId !== null && body.data.targets.some((item) => item.id === selectedId)
          ? selectedId
          : (body.data.targets[0]?.id ?? null);
      setSelectedId(nextId);
      if (nextId === null) {
        setObservations([]);
        setIncidents([]);
      } else {
        const [historyResponse, incidentResponse] = await Promise.all([
          apiFetch(`/api/v1/network/targets/${nextId}/observations`),
          apiFetch(`/api/v1/network/targets/${nextId}/incidents`),
        ]);
        if (!historyResponse.ok) throw new Error(await responseError(historyResponse));
        if (!incidentResponse.ok) throw new Error(await responseError(incidentResponse));
        const historyBody: { data: Observation[] } = await historyResponse.json();
        const incidentBody: { data: Incident[] } = await incidentResponse.json();
        setObservations(historyBody.data);
        setIncidents(incidentBody.data);
      }
      setError('');
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Network data could not be loaded.');
    } finally {
      setLoading(false);
    }
  }, [selectedId]);

  useEffect(() => {
    void refresh();
    const timer = window.setInterval(() => void refresh(), 30_000);
    return () => window.clearInterval(timer);
  }, [refresh]);

  const selected = targets.find((target) => target.id === selectedId) ?? null;
  const counts = useMemo(() => {
    const result: Record<TargetStatus, number> = {
      healthy: 0,
      degraded: 0,
      unreachable: 0,
      unknown: 0,
      stale: 0,
      disabled: 0,
    };
    for (const target of targets) result[target.status] += 1;
    return result;
  }, [targets]);
  const filteredTargets = useMemo(() => {
    const query = filter.trim().toLowerCase();
    return targets.filter(
      (target) =>
        !query ||
        [target.name, target.host, target.targetType, target.location, target.logicalService?.name]
          .filter(Boolean)
          .some((value) => value!.toLowerCase().includes(query)),
    );
  }, [targets, filter]);

  const openCreate = () => {
    setForm(blankForm);
    setFormMode('create');
    setSaveError('');
  };

  const openEdit = () => {
    if (!selected) return;
    setForm(formFromTarget(selected));
    setFormMode('edit');
    setSaveError('');
  };

  const save = async (event: React.FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setSaveError('');
    const body = {
      name: form.name,
      targetType: form.targetType,
      checkType: form.checkType,
      host: form.host,
      url: form.checkType === 'http' ? form.url : null,
      port: form.checkType === 'tcp' ? Number(form.port) : null,
      resolver: form.checkType === 'dns' && form.resolver ? form.resolver : null,
      expectedStatus: form.checkType === 'http' ? Number(form.expectedStatus) : null,
      description: form.description,
      tags: form.tags
        .split(',')
        .map((tag) => tag.trim())
        .filter(Boolean),
      location: form.location || null,
      logicalServiceId: form.logicalServiceId ? Number(form.logicalServiceId) : null,
      parentTargetId: form.parentTargetId ? Number(form.parentTargetId) : null,
      intervalSeconds: Number(form.intervalSeconds),
      timeoutMs: Number(form.timeoutMs),
      staleAfterSeconds: Number(form.staleAfterSeconds),
      failureThreshold: Number(form.failureThreshold),
      recoveryThreshold: Number(form.recoveryThreshold),
      enabled: form.enabled,
    };
    try {
      const response = await apiFetch(
        formMode === 'edit' && selected
          ? `/api/v1/network/targets/${selected.id}`
          : '/api/v1/network/targets',
        {
          method: formMode === 'edit' ? 'PATCH' : 'POST',
          headers: { 'content-type': 'application/json' },
          body: JSON.stringify(body),
        },
      );
      if (!response.ok) throw new Error(await responseError(response));
      const result: { data: { id: number } } = await response.json();
      setSelectedId(result.data.id);
      setFormMode(null);
      await refresh();
    } catch (cause) {
      setSaveError(cause instanceof Error ? cause.message : 'Target could not be saved.');
    } finally {
      setBusy(false);
    }
  };

  const removeSelected = async () => {
    if (!selected || !window.confirm(`Delete ${selected.name} and its observation history?`))
      return;
    setBusy(true);
    try {
      const response = await apiFetch(`/api/v1/network/targets/${selected.id}`, {
        method: 'DELETE',
      });
      if (!response.ok) throw new Error(await responseError(response));
      setSelectedId(null);
      await refresh();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Target could not be deleted.');
    } finally {
      setBusy(false);
    }
  };

  const toggleEnabled = async () => {
    if (!selected) return;
    setBusy(true);
    try {
      const response = await apiFetch(`/api/v1/network/targets/${selected.id}`, {
        method: 'PATCH',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ enabled: !selected.enabled }),
      });
      if (!response.ok) throw new Error(await responseError(response));
      await refresh();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Target state could not be changed.');
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="section network-section" aria-labelledby="network-heading">
      <div className="topline">
        <div>
          <h2 id="network-heading">Network observability</h2>
          <p className="muted">
            Explicit, read-only HTTP(S), TCP-connectivity, and DNS checks. No discovery scans or
            device configuration.
          </p>
        </div>
        <button className="button" onClick={openCreate}>
          + Add network target
        </button>
      </div>
      {loading && !targets.length ? (
        <div className="empty" role="status">
          Loading network targets…
        </div>
      ) : error ? (
        <div className="empty error-panel" role="alert">
          {error}
          <button className="button secondary" onClick={() => void refresh()}>
            Retry
          </button>
        </div>
      ) : (
        <>
          <div className="network-counts" aria-label="Network target counts">
            {Object.entries(counts).map(([status, count]) => (
              <div className="card network-count" key={status}>
                <span className="muted">{status}</span>
                <strong>{count}</strong>
              </div>
            ))}
          </div>
          <div className="network-telemetry" role="status">
            Vendor telemetry: unsupported/unverified. ICMP: unsupported. Reachability checks do not
            report link speed, Wi-Fi clients, signal quality, WAN capacity, or physical topology.
          </div>
          {formMode && (
            <form className="card network-form" onSubmit={save}>
              <div className="topline">
                <h3>{formMode === 'create' ? 'Configure target' : `Edit ${selected?.name}`}</h3>
                <button
                  className="button secondary"
                  type="button"
                  onClick={() => setFormMode(null)}
                >
                  Cancel
                </button>
              </div>
              <div className="network-form-grid">
                <label>
                  Display name
                  <input
                    required
                    maxLength={120}
                    value={form.name}
                    onChange={(event) => setForm({ ...form, name: event.target.value })}
                  />
                </label>
                <label>
                  Target type
                  <select
                    value={form.targetType}
                    onChange={(event) => setForm({ ...form, targetType: event.target.value })}
                  >
                    {targetKinds.map(([value, label]) => (
                      <option value={value} key={value}>
                        {label}
                      </option>
                    ))}
                  </select>
                </label>
                <label>
                  Check type
                  <select
                    value={form.checkType}
                    onChange={(event) =>
                      setForm({ ...form, checkType: event.target.value as TargetForm['checkType'] })
                    }
                  >
                    <option value="tcp">TCP connection only</option>
                    <option value="http">HTTP(S) HEAD</option>
                    <option value="dns">DNS resolution</option>
                  </select>
                </label>
                <label>
                  Hostname or IP address
                  <input
                    required
                    maxLength={253}
                    autoComplete="off"
                    value={form.host}
                    onChange={(event) => setForm({ ...form, host: event.target.value })}
                  />
                </label>
                {form.checkType === 'tcp' && (
                  <label>
                    TCP port
                    <input
                      required
                      type="number"
                      min="1"
                      max="65535"
                      value={form.port}
                      onChange={(event) => setForm({ ...form, port: event.target.value })}
                    />
                  </label>
                )}
                {form.checkType === 'http' && (
                  <>
                    <label>
                      Explicit HTTP(S) URL (no credentials/query/fragment)
                      <input
                        required
                        type="url"
                        maxLength={512}
                        placeholder="https://host.example/status"
                        value={form.url}
                        onChange={(event) => setForm({ ...form, url: event.target.value })}
                      />
                    </label>
                    <label>
                      Expected HTTP status
                      <input
                        required
                        type="number"
                        min="100"
                        max="599"
                        value={form.expectedStatus}
                        onChange={(event) =>
                          setForm({ ...form, expectedStatus: event.target.value })
                        }
                      />
                    </label>
                  </>
                )}
                {form.checkType === 'dns' && (
                  <label>
                    DNS resolver IP (blank uses system resolver)
                    <input
                      maxLength={45}
                      value={form.resolver}
                      onChange={(event) => setForm({ ...form, resolver: event.target.value })}
                    />
                  </label>
                )}
                <label>
                  Description
                  <input
                    maxLength={500}
                    value={form.description}
                    onChange={(event) => setForm({ ...form, description: event.target.value })}
                  />
                </label>
                <label>
                  Tags (comma separated)
                  <input
                    maxLength={200}
                    value={form.tags}
                    onChange={(event) => setForm({ ...form, tags: event.target.value })}
                  />
                </label>
                <label>
                  Location
                  <input
                    maxLength={120}
                    value={form.location}
                    onChange={(event) => setForm({ ...form, location: event.target.value })}
                  />
                </label>
                <label>
                  Associated logical service
                  <select
                    value={form.logicalServiceId}
                    onChange={(event) => setForm({ ...form, logicalServiceId: event.target.value })}
                  >
                    <option value="">None</option>
                    {services.map((service) => (
                      <option key={service.id} value={service.id}>
                        {service.name}
                      </option>
                    ))}
                  </select>
                </label>
                <label>
                  Configured grouping parent (not a dependency)
                  <select
                    value={form.parentTargetId}
                    onChange={(event) => setForm({ ...form, parentTargetId: event.target.value })}
                  >
                    <option value="">None</option>
                    {targets
                      .filter((target) => target.id !== selected?.id)
                      .map((target) => (
                        <option key={target.id} value={target.id}>
                          {target.name}
                        </option>
                      ))}
                  </select>
                </label>
                <label>
                  Check interval (seconds; 30–86400)
                  <input
                    required
                    type="number"
                    min="30"
                    max="86400"
                    value={form.intervalSeconds}
                    onChange={(event) => setForm({ ...form, intervalSeconds: event.target.value })}
                  />
                </label>
                <label>
                  Timeout (ms; 250–30000)
                  <input
                    required
                    type="number"
                    min="250"
                    max="30000"
                    value={form.timeoutMs}
                    onChange={(event) => setForm({ ...form, timeoutMs: event.target.value })}
                  />
                </label>
                <label>
                  Mark stale after (seconds)
                  <input
                    required
                    type="number"
                    min="60"
                    max="604800"
                    value={form.staleAfterSeconds}
                    onChange={(event) =>
                      setForm({ ...form, staleAfterSeconds: event.target.value })
                    }
                  />
                </label>
                <label>
                  Failure threshold
                  <input
                    required
                    type="number"
                    min="1"
                    max="10"
                    value={form.failureThreshold}
                    onChange={(event) => setForm({ ...form, failureThreshold: event.target.value })}
                  />
                </label>
                <label>
                  Recovery threshold
                  <input
                    required
                    type="number"
                    min="1"
                    max="10"
                    value={form.recoveryThreshold}
                    onChange={(event) =>
                      setForm({ ...form, recoveryThreshold: event.target.value })
                    }
                  />
                </label>
              </div>
              {formMode === 'edit' && (
                <label className="backup-enabled">
                  <input
                    type="checkbox"
                    checked={form.enabled}
                    onChange={(event) => setForm({ ...form, enabled: event.target.checked })}
                  />
                  Monitor this target
                </label>
              )}
              {saveError && (
                <p className="error" role="alert">
                  {saveError}
                </p>
              )}
              <button className="button" type="submit" disabled={busy}>
                {busy ? 'Saving…' : 'Save target'}
              </button>
            </form>
          )}
          {!targets.length ? (
            <div className="empty">
              No network targets are configured. Add only a specific endpoint you intend to monitor;
              network ranges and discovery scans are not supported.
            </div>
          ) : (
            <div className="network-layout">
              <div className="network-list-panel">
                <label className="network-filter">
                  Filter targets
                  <input
                    type="search"
                    value={filter}
                    onChange={(event) => setFilter(event.target.value)}
                    placeholder="Name, host, service, location"
                  />
                </label>
                <div className="network-target-list" role="table" aria-label="Network targets">
                  <div className="network-table-head" role="row">
                    <span role="columnheader">Target</span>
                    <span role="columnheader">State</span>
                    <span role="columnheader">Latency</span>
                    <span role="columnheader">Last check</span>
                  </div>
                  {filteredTargets.map((target) => (
                    <button
                      className={`network-target-row${target.id === selectedId ? ' selected' : ''}`}
                      role="row"
                      key={target.id}
                      onClick={() => setSelectedId(target.id)}
                      aria-pressed={target.id === selectedId}
                    >
                      <span>
                        <strong>{target.name}</strong>
                        <small>
                          {target.checkType.toUpperCase()} · {target.host}
                          {target.port ? `:${target.port}` : ''}
                        </small>
                      </span>
                      <span className={`network-state ${target.status}`}>
                        {statusLabel(target.status)}
                      </span>
                      <span>
                        {target.lastLatencyMs === null ? '—' : `${target.lastLatencyMs} ms`}
                      </span>
                      <span>{formatTime(target.lastCheckedAt)}</span>
                    </button>
                  ))}
                  {!filteredTargets.length && (
                    <div className="empty">No targets match the filter.</div>
                  )}
                </div>
              </div>
              {selected && (
                <article className="card network-detail">
                  <div className="topline">
                    <div>
                      <h3>{selected.name}</h3>
                      <span className={`network-state ${selected.status}`}>
                        {statusLabel(selected.status)}
                      </span>
                    </div>
                    <div className="network-actions">
                      <button className="button secondary" onClick={openEdit}>
                        Edit
                      </button>
                      <button
                        className="button secondary"
                        disabled={busy}
                        onClick={() => void toggleEnabled()}
                      >
                        {selected.enabled ? 'Disable' : 'Enable'}
                      </button>
                      <button
                        className="button danger-button"
                        disabled={busy}
                        onClick={() => void removeSelected()}
                      >
                        Delete
                      </button>
                    </div>
                  </div>
                  <dl className="network-detail-grid">
                    <div>
                      <dt>Target type</dt>
                      <dd>{selected.targetType.replaceAll('_', ' ')}</dd>
                    </div>
                    <div>
                      <dt>Check type</dt>
                      <dd>
                        {selected.checkType.toUpperCase()}
                        {selected.checkType === 'http'
                          ? ` · expects ${selected.expectedStatus}`
                          : ''}
                      </dd>
                    </div>
                    <div>
                      <dt>Last observation</dt>
                      <dd>
                        {formatTime(selected.lastCheckedAt)}
                        {selected.stale ? ' · stale' : ''}
                      </dd>
                    </div>
                    <div>
                      <dt>Latency</dt>
                      <dd>
                        {selected.lastLatencyMs === null
                          ? 'Unavailable'
                          : `${selected.lastLatencyMs} ms`}
                      </dd>
                    </div>
                    <div>
                      <dt>Failure streak</dt>
                      <dd>
                        {selected.consecutiveFailures} / {selected.failureThreshold}
                      </dd>
                    </div>
                    <div>
                      <dt>Recovery threshold</dt>
                      <dd>{selected.recoveryThreshold} consecutive successes</dd>
                    </div>
                    <div>
                      <dt>Location</dt>
                      <dd>{selected.location ?? 'Not configured'}</dd>
                    </div>
                    <div>
                      <dt>Configured grouping</dt>
                      <dd>{selected.parent?.name ?? 'None'}</dd>
                    </div>
                    <div>
                      <dt>Associated service</dt>
                      <dd>
                        {selected.logicalService ? (
                          <a href="#service-topology">{selected.logicalService.name}</a>
                        ) : (
                          'None'
                        )}
                      </dd>
                    </div>
                  </dl>
                  {selected.description && <p>{selected.description}</p>}
                  {selected.status === 'unknown' && (
                    <p className="muted">No probe result has been recorded yet.</p>
                  )}
                  {selected.status === 'stale' && (
                    <p className="error">
                      The last observation exceeds this target’s configured freshness limit.
                    </p>
                  )}
                  <h4>Recent observations</h4>
                  {!observations.length ? (
                    <div className="empty">No observations recorded.</div>
                  ) : (
                    <div className="network-history">
                      {observations.map((item) => (
                        <div className="network-history-row" key={item.id}>
                          <span className={`network-state ${item.status}`}>{item.status}</span>
                          <span>{formatTime(item.observedAt)}</span>
                          <span>{item.latencyMs === null ? '—' : `${item.latencyMs} ms`}</span>
                          <span>{item.statusCode ?? item.errorCode ?? '—'}</span>
                        </div>
                      ))}
                    </div>
                  )}
                  <h4>Incidents</h4>
                  {!incidents.length ? (
                    <p className="muted">No network incidents recorded.</p>
                  ) : (
                    <ul className="network-incidents">
                      {incidents.map((incident) => (
                        <li key={incident.id}>
                          Incident #{incident.id} · {incident.state} · opened{' '}
                          {formatTime(incident.openedAt)}
                          {incident.resolvedAt
                            ? ` · resolved ${formatTime(incident.resolvedAt)} (${incident.resolvedReason ?? 'resolved'})`
                            : ''}
                        </li>
                      ))}
                    </ul>
                  )}
                </article>
              )}
            </div>
          )}
        </>
      )}
    </section>
  );
}
