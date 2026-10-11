'use client';

import { useCallback, useEffect, useMemo, useState } from 'react';
import { apiFetch } from './api-client';

type BackupAttempt = {
  id: number;
  attemptKey: string;
  status: 'running' | 'success' | 'failure';
  startedAt: string;
  completedAt: string | null;
  durationSeconds: number | null;
  sizeBytes: number | null;
  summary: string | null;
  observedAt: string;
};
type BackupJob = {
  id: number;
  slug: string;
  name: string;
  description: string;
  logicalServiceId: number | null;
  expectedIntervalSeconds: number | null;
  gracePeriodSeconds: number;
  runningTimeoutSeconds: number | null;
  staleAfterSeconds: number;
  enabled: boolean;
  lastAttemptAt: string | null;
  lastSuccessAt: string | null;
  status: 'success' | 'failure' | 'running' | 'unknown' | 'stale' | 'overdue';
  logicalService: { id: number; slug: string; name: string } | null;
  activeConditions: Array<{ kind: string; openedAt: string | null }>;
  latestAttempt: BackupAttempt | null;
};
type BackupData = {
  notifications: {
    configured: boolean;
    serverUrl: string;
    topicConfigured: boolean;
    authenticationConfigured: boolean;
  };
  notificationDelivery: {
    pending: number;
    retrying: number;
    unconfigured: number;
    failed: number;
  };
  jobs: BackupJob[];
};
type LogicalService = { id: number; name: string; slug: string };

type JobForm = {
  slug: string;
  name: string;
  description: string;
  logicalServiceId: string;
  intervalMinutes: string;
  graceMinutes: string;
  runningTimeoutMinutes: string;
  staleMinutes: string;
  enabled: boolean;
};

const emptyForm: JobForm = {
  slug: '',
  name: '',
  description: '',
  logicalServiceId: '',
  intervalMinutes: '',
  graceMinutes: '60',
  runningTimeoutMinutes: '',
  staleMinutes: '1440',
  enabled: true,
};

export default function BackupVisibility() {
  const [data, setData] = useState<BackupData | null>(null);
  const [services, setServices] = useState<LogicalService[]>([]);
  const [history, setHistory] = useState<BackupAttempt[]>([]);
  const [selectedId, setSelectedId] = useState<number | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [saveError, setSaveError] = useState('');
  const [busy, setBusy] = useState(false);
  const [form, setForm] = useState<JobForm>(emptyForm);
  const [formMode, setFormMode] = useState<'create' | 'edit' | null>(null);

  const refresh = useCallback(async () => {
    try {
      const [backupResponse, serviceResponse] = await Promise.all([
        apiFetch('/api/v1/backups'),
        apiFetch('/api/v1/logical-services'),
      ]);
      if (!backupResponse.ok) throw new Error(await responseMessage(backupResponse));
      const backupBody: { data: BackupData } = await backupResponse.json();
      setData(backupBody.data);
      if (serviceResponse.ok) {
        const serviceBody: { data: LogicalService[] } = await serviceResponse.json();
        setServices(serviceBody.data);
      }
      setError('');
      const nextId =
        selectedId !== null && backupBody.data.jobs.some((job) => job.id === selectedId)
          ? selectedId
          : (backupBody.data.jobs[0]?.id ?? null);
      setSelectedId(nextId);
      if (nextId === null) setHistory([]);
      else {
        const historyResponse = await apiFetch(`/api/v1/backup-jobs/${nextId}/attempts`);
        if (!historyResponse.ok) throw new Error(await responseMessage(historyResponse));
        const historyBody: { data: BackupAttempt[] } = await historyResponse.json();
        setHistory(historyBody.data);
      }
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Backup data could not be loaded.');
    } finally {
      setLoading(false);
    }
  }, [selectedId]);

  useEffect(() => {
    void refresh();
    const timer = window.setInterval(() => void refresh(), 30_000);
    return () => window.clearInterval(timer);
  }, [refresh]);

  const selected = data?.jobs.find((job) => job.id === selectedId) ?? null;
  const counts = useMemo(() => {
    const result = { success: 0, failure: 0, running: 0, overdue: 0, stale: 0, unknown: 0 };
    for (const job of data?.jobs ?? []) result[job.status] += 1;
    return result;
  }, [data]);

  const openCreate = () => {
    setForm(emptyForm);
    setFormMode('create');
    setSaveError('');
  };

  const openEdit = () => {
    if (!selected) return;
    setForm({
      slug: selected.slug,
      name: selected.name,
      description: selected.description,
      logicalServiceId: selected.logicalServiceId?.toString() ?? '',
      intervalMinutes:
        selected.expectedIntervalSeconds === null
          ? ''
          : String(selected.expectedIntervalSeconds / 60),
      graceMinutes: String(selected.gracePeriodSeconds / 60),
      runningTimeoutMinutes:
        selected.runningTimeoutSeconds === null ? '' : String(selected.runningTimeoutSeconds / 60),
      staleMinutes: String(selected.staleAfterSeconds / 60),
      enabled: selected.enabled,
    });
    setFormMode('edit');
    setSaveError('');
  };

  const saveJob = async (event: React.FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setSaveError('');
    const seconds = (value: string) => (value === '' ? null : Number(value) * 60);
    const body = {
      slug: form.slug,
      name: form.name,
      description: form.description,
      logicalServiceId: form.logicalServiceId ? Number(form.logicalServiceId) : null,
      expectedIntervalSeconds: seconds(form.intervalMinutes),
      gracePeriodSeconds: Number(form.graceMinutes || 0) * 60,
      runningTimeoutSeconds: seconds(form.runningTimeoutMinutes),
      staleAfterSeconds: Number(form.staleMinutes || 1440) * 60,
      enabled: form.enabled,
    };
    try {
      const path =
        formMode === 'edit' && selected
          ? `/api/v1/backup-jobs/${selected.id}`
          : '/api/v1/backup-jobs';
      const response = await apiFetch(path, {
        method: formMode === 'edit' ? 'PATCH' : 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify(body),
      });
      if (!response.ok) throw new Error(await responseMessage(response));
      const responseBody: { data: { id?: number } } = await response.json();
      setFormMode(null);
      if (responseBody.data.id) setSelectedId(responseBody.data.id);
      await refresh();
    } catch (cause) {
      setSaveError(cause instanceof Error ? cause.message : 'Backup job could not be saved.');
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="section backup-section" aria-labelledby="backups-heading">
      <div className="topline">
        <div>
          <h2 id="backups-heading">Backup visibility</h2>
          <p className="muted">
            NEXUS records reports from existing backup workflows; it never runs backups.
          </p>
        </div>
        <button className="button" onClick={openCreate}>
          + Add backup job
        </button>
      </div>
      {loading && !data ? (
        <div className="empty" role="status">
          Loading backup inventory…
        </div>
      ) : error ? (
        <div className="empty error-panel" role="alert">
          {error}
          <button className="button secondary" onClick={() => void refresh()}>
            Retry
          </button>
        </div>
      ) : data ? (
        <>
          <div className="backup-summary" aria-label="Backup job counts">
            {Object.entries(counts).map(([status, count]) => (
              <div className="card backup-count" key={status}>
                <span className="muted">{status}</span>
                <strong>{count}</strong>
              </div>
            ))}
          </div>
          <div
            className={`backup-notifications ${data.notifications.configured ? 'configured' : ''}`}
          >
            <strong>ntfy: {data.notifications.configured ? 'configured' : 'not configured'}</strong>
            <span>
              {data.notifications.configured
                ? `Server ${data.notifications.serverUrl}; authentication ${data.notifications.authenticationConfigured ? 'configured' : 'not configured'}.`
                : 'Backup reports and monitoring work without notifications. Configure a topic and optional token in the worker environment.'}
            </span>
            <span>
              Delivery queue — pending {data.notificationDelivery.pending}, retrying{' '}
              {data.notificationDelivery.retrying}, unconfigured{' '}
              {data.notificationDelivery.unconfigured}, failed {data.notificationDelivery.failed}
            </span>
          </div>
          {formMode && (
            <form className="card backup-form" onSubmit={saveJob}>
              <div className="topline">
                <h3>{formMode === 'create' ? 'Configure backup job' : `Edit ${selected?.name}`}</h3>
                <button
                  className="button secondary"
                  type="button"
                  onClick={() => setFormMode(null)}
                >
                  Cancel
                </button>
              </div>
              <div className="backup-form-grid">
                <label>
                  Job name
                  <input
                    required
                    maxLength={120}
                    value={form.name}
                    onChange={(event) => {
                      const name = event.target.value;
                      setForm((current) => ({
                        ...current,
                        name,
                        ...(formMode === 'create' ? { slug: slugify(name) } : {}),
                      }));
                    }}
                  />
                </label>
                <label>
                  Stable job ID (slug)
                  <input
                    required
                    pattern="[a-z0-9]+(-[a-z0-9]+)*"
                    maxLength={100}
                    readOnly={formMode === 'edit'}
                    value={form.slug}
                    onChange={(event) => setForm({ ...form, slug: event.target.value })}
                  />
                </label>
                <label>
                  Description
                  <input
                    maxLength={500}
                    value={form.description}
                    onChange={(event) => setForm({ ...form, description: event.target.value })}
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
                  Expected interval (minutes; blank disables overdue detection)
                  <input
                    type="number"
                    min="1"
                    max="43200"
                    value={form.intervalMinutes}
                    onChange={(event) => setForm({ ...form, intervalMinutes: event.target.value })}
                  />
                </label>
                <label>
                  Grace period (minutes)
                  <input
                    type="number"
                    min="0"
                    max="43200"
                    value={form.graceMinutes}
                    onChange={(event) => setForm({ ...form, graceMinutes: event.target.value })}
                  />
                </label>
                <label>
                  Running timeout (minutes; blank disables)
                  <input
                    type="number"
                    min="1"
                    max="43200"
                    value={form.runningTimeoutMinutes}
                    onChange={(event) =>
                      setForm({ ...form, runningTimeoutMinutes: event.target.value })
                    }
                  />
                </label>
                <label>
                  Report stale after (minutes)
                  <input
                    required
                    type="number"
                    min="1"
                    max="129600"
                    value={form.staleMinutes}
                    onChange={(event) => setForm({ ...form, staleMinutes: event.target.value })}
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
                  Monitor this job
                </label>
              )}
              {saveError && (
                <p className="error" role="alert">
                  {saveError}
                </p>
              )}
              <button className="button" disabled={busy} type="submit">
                {busy ? 'Saving…' : 'Save backup job'}
              </button>
            </form>
          )}
          {!data.jobs.length ? (
            <div className="empty">
              No backup jobs are configured. Add a job only after identifying an existing workflow
              that can report its outcomes.
            </div>
          ) : (
            <div className="backup-layout">
              <div className="backup-job-list" aria-label="Backup jobs">
                {data.jobs.map((job) => (
                  <button
                    className={`card backup-job-card${job.id === selectedId ? ' selected' : ''}`}
                    key={job.id}
                    onClick={() => setSelectedId(job.id)}
                    aria-pressed={job.id === selectedId}
                  >
                    <span className="topline">
                      <strong>{job.name}</strong>
                      <StatusBadge status={job.status} />
                    </span>
                    <span className="muted">{job.slug}</span>
                    <span>Last success: {formatTime(job.lastSuccessAt)}</span>
                    <span>Last attempt: {formatTime(job.lastAttemptAt)}</span>
                  </button>
                ))}
              </div>
              {selected && (
                <div className="card backup-detail">
                  <div className="topline">
                    <div>
                      <h3>{selected.name}</h3>
                      <span className="muted">{selected.description || selected.slug}</span>
                    </div>
                    <button className="button secondary" onClick={openEdit}>
                      Edit settings
                    </button>
                  </div>
                  <div className="backup-detail-grid">
                    <span>Current state</span>
                    <StatusBadge status={selected.status} />
                    <span>Last attempt</span>
                    <span>{formatTime(selected.lastAttemptAt)}</span>
                    <span>Last successful backup</span>
                    <span>{formatTime(selected.lastSuccessAt)}</span>
                    <span>Expected interval</span>
                    <span>
                      {selected.expectedIntervalSeconds === null
                        ? 'Not configured'
                        : `${Math.round(selected.expectedIntervalSeconds / 60)} minutes + ${Math.round(selected.gracePeriodSeconds / 60)} minutes grace`}
                    </span>
                    <span>Latest result</span>
                    <span>{selected.latestAttempt?.summary ?? 'No reported attempt result'}</span>
                    <span>Active conditions</span>
                    <span>
                      {selected.activeConditions.length
                        ? selected.activeConditions.map((condition) => condition.kind).join(', ')
                        : 'None'}
                    </span>
                    <span>Associated service</span>
                    <span>
                      {selected.logicalService ? (
                        <a href="#service-topology">{selected.logicalService.name}</a>
                      ) : (
                        'None'
                      )}
                    </span>
                  </div>
                  <div className="backup-report-info">
                    <strong>Reporting endpoint</strong>
                    <code>POST /api/v1/backup-reports/{selected.slug}</code>
                    <span>
                      Requires the worker-configured <code>NEXUS_BACKUP_REPORT_TOKEN</code> in the{' '}
                      <code>X-Nexus-Backup-Token</code> header. NEXUS does not display or store that
                      credential.
                    </span>
                  </div>
                  <h4>Attempt history</h4>
                  {!history.length ? (
                    <p className="muted">No attempts have been reported; no history is inferred.</p>
                  ) : (
                    <div className="backup-history-wrap">
                      <table>
                        <thead>
                          <tr>
                            <th>Started</th>
                            <th>Result</th>
                            <th>Duration</th>
                            <th>Size</th>
                            <th>Summary</th>
                          </tr>
                        </thead>
                        <tbody>
                          {history.map((attempt) => (
                            <tr key={attempt.id}>
                              <td>{formatTime(attempt.startedAt)}</td>
                              <td>
                                <StatusBadge status={attempt.status} />
                              </td>
                              <td>
                                {attempt.durationSeconds === null
                                  ? '—'
                                  : `${attempt.durationSeconds}s`}
                              </td>
                              <td>{formatSize(attempt.sizeBytes)}</td>
                              <td>{attempt.summary ?? '—'}</td>
                            </tr>
                          ))}
                        </tbody>
                      </table>
                    </div>
                  )}
                </div>
              )}
            </div>
          )}
        </>
      ) : (
        <div className="empty">Backup data is unavailable.</div>
      )}
    </section>
  );
}

function StatusBadge({ status }: { status: string }) {
  return <span className={`backup-status backup-status-${status}`}>{status}</span>;
}

function formatTime(value: string | null) {
  return value ? new Date(value).toLocaleString() : 'Unknown';
}

function formatSize(value: number | null) {
  if (value === null) return '—';
  if (value < 1024) return `${value} B`;
  const units = ['KiB', 'MiB', 'GiB', 'TiB'];
  let size = value;
  let unit = -1;
  do {
    size /= 1024;
    unit += 1;
  } while (size >= 1024 && unit < units.length - 1);
  return `${size.toFixed(1)} ${units[unit]}`;
}

function slugify(value: string) {
  return value
    .toLowerCase()
    .trim()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-|-$/g, '')
    .slice(0, 100);
}

async function responseMessage(response: Response) {
  try {
    const body: { error?: { message?: string } } = await response.json();
    return body.error?.message ?? `Request failed (${response.status})`;
  } catch {
    return `Request failed (${response.status})`;
  }
}
