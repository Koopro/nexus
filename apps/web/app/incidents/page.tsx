'use client';

import { Suspense, useCallback, useEffect, useState } from 'react';
import { useRouter, useSearchParams } from 'next/navigation';
import type { Incident } from '@nexus/contracts';
import { apiFetch, apiSend, responseError } from '../api-client';
import { DataState, PageHeader, StatusBadge, formatAge, formatTime } from '../ui';

type StateFilter = 'open' | 'resolved' | 'all';
const pageSize = 50;
const subjectLabels: Record<Incident['subject']['type'], string> = {
  service: 'HTTP check',
  network_target: 'Network target',
  backup_job: 'Backup job',
  logical_service: 'Logical service',
  component: 'Monitoring component',
};
const resolutionLabels: Record<string, string> = {
  recovered: 'Recovered',
  operator: 'Resolved by operator',
  monitoring_disabled: 'Monitoring disabled; recovery was not verified',
};

export default function IncidentsPage() {
  return (
    <Suspense>
      <Incidents />
    </Suspense>
  );
}

function Incidents() {
  const router = useRouter();
  const selectedId = Number(useSearchParams().get('id')) || null;
  const [state, setState] = useState<StateFilter>('open');
  const [severity, setSeverity] = useState('');
  const [incidents, setIncidents] = useState<Incident[]>([]);
  const [nextBefore, setNextBefore] = useState<number | null>(null);
  const [selected, setSelected] = useState<Incident | null>(null);
  const [error, setError] = useState('');
  const [loading, setLoading] = useState(true);

  const load = useCallback(
    async (before?: number) => {
      const query = new URLSearchParams({ state, limit: String(pageSize) });
      if (severity) query.set('severity', severity);
      if (before) query.set('before', String(before));
      try {
        const response = await apiFetch(`/api/v1/incidents?${query}`);
        if (!response.ok) throw new Error(await responseError(response, 'Incidents unavailable.'));
        const body = (await response.json()) as { data: Incident[]; nextBefore: number | null };
        setIncidents((current) => (before ? [...current, ...body.data] : body.data));
        setNextBefore(body.nextBefore);
        setError('');
      } catch (cause) {
        setError(cause instanceof Error ? cause.message : 'Incidents unavailable.');
      } finally {
        setLoading(false);
      }
    },
    [state, severity],
  );

  const loadSelected = useCallback(async () => {
    if (!selectedId) return setSelected(null);
    try {
      const response = await apiFetch(`/api/v1/incidents/${selectedId}`);
      if (!response.ok) return setSelected(null);
      setSelected(((await response.json()) as { data: Incident }).data);
    } catch {
      setSelected(null);
    }
  }, [selectedId]);

  useEffect(() => {
    void load();
    const timer = window.setInterval(() => void load(), 30_000);
    return () => window.clearInterval(timer);
  }, [load]);

  useEffect(() => {
    void loadSelected();
  }, [loadSelected]);

  const refresh = async () => {
    await Promise.all([load(), loadSelected()]);
  };

  return (
    <>
      <PageHeader title="Incidents" description="Every monitoring fault, from all modules." />
      <div className="filters">
        <label>
          State
          <select value={state} onChange={(event) => setState(event.target.value as StateFilter)}>
            <option value="open">Open</option>
            <option value="resolved">Resolved</option>
            <option value="all">All</option>
          </select>
        </label>
        <label>
          Severity
          <select value={severity} onChange={(event) => setSeverity(event.target.value)}>
            <option value="">All</option>
            <option value="critical">Critical</option>
            <option value="warning">Warning</option>
          </select>
        </label>
      </div>
      <div className="master-detail">
        <DataState
          loading={loading}
          error={error}
          hasData={incidents.length > 0}
          empty={state === 'open' ? 'No open incidents.' : 'No incidents match this filter.'}
        >
          <div className="table-wrap">
            <table>
              <thead>
                <tr>
                  <th scope="col">Severity</th>
                  <th scope="col">Incident</th>
                  <th scope="col">State</th>
                  <th scope="col">Opened</th>
                </tr>
              </thead>
              <tbody>
                {incidents.map((incident) => (
                  <tr key={incident.id} aria-selected={incident.id === selectedId}>
                    <td>
                      <StatusBadge status={incident.severity} />
                    </td>
                    <td>
                      <button
                        className="link-button"
                        onClick={() => router.replace(`/incidents?id=${incident.id}`)}
                      >
                        {incident.title}
                      </button>
                    </td>
                    <td>
                      {incident.state === 'open' && incident.acknowledgedAt
                        ? 'acknowledged'
                        : incident.state}
                    </td>
                    <td>{formatAge(incident.openedAt)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          {nextBefore && (
            <button className="button secondary" onClick={() => void load(nextBefore)}>
              Load older incidents
            </button>
          )}
        </DataState>
        {selected && <IncidentDetail incident={selected} onChange={refresh} />}
      </div>
    </>
  );
}

function IncidentDetail({
  incident,
  onChange,
}: {
  incident: Incident;
  onChange: () => Promise<void>;
}) {
  const [note, setNote] = useState('');
  const [message, setMessage] = useState('');
  const [busy, setBusy] = useState(false);

  const act = async (action: 'acknowledge' | 'resolve') => {
    setBusy(true);
    const failure = await apiSend(`/api/v1/incidents/${incident.id}/${action}`, 'POST', {
      actor: 'administrator',
      ...(note.trim() ? { note: note.trim() } : {}),
    });
    setMessage(failure);
    setBusy(false);
    if (!failure) setNote('');
    await onChange();
  };

  return (
    <aside className="card detail-panel" aria-labelledby="incident-title">
      <StatusBadge status={incident.severity} />
      <h2 id="incident-title">{incident.title}</h2>
      <dl className="facts">
        <div>
          <dt>Source</dt>
          <dd>
            {subjectLabels[incident.subject.type]}: {incident.subject.name}
          </dd>
        </div>
        <div>
          <dt>Opened</dt>
          <dd>{formatTime(incident.openedAt)}</dd>
        </div>
        <div>
          <dt>Acknowledged</dt>
          <dd>
            {incident.acknowledgedAt
              ? `${formatTime(incident.acknowledgedAt)} by ${incident.acknowledgedBy}`
              : 'No'}
          </dd>
        </div>
        {incident.acknowledgementNote && (
          <div>
            <dt>Note</dt>
            <dd>{incident.acknowledgementNote}</dd>
          </div>
        )}
        <div>
          <dt>Resolved</dt>
          <dd>
            {incident.resolvedAt
              ? `${formatTime(incident.resolvedAt)}. ${
                  resolutionLabels[incident.resolvedReason ?? ''] ?? incident.resolvedReason
                }`
              : 'Open'}
          </dd>
        </div>
        <div>
          <dt>Service</dt>
          <dd>{incident.logicalService?.name ?? 'Not linked to a logical service'}</dd>
        </div>
        <div>
          <dt>Configured dependents</dt>
          <dd>
            {incident.affectedServices.length
              ? incident.affectedServices.map((service) => service.name).join(', ')
              : 'None configured'}
          </dd>
        </div>
      </dl>
      <h3>Notifications</h3>
      {incident.notifications.length ? (
        <ul className="row-list compact">
          {incident.notifications.map((notification) => (
            <li key={notification.id} className="row-static">
              <StatusBadge status={notification.state} />
              <span>{notification.eventType.replaceAll('_', ' ')}</span>
              <small className="muted">
                {notification.attempts} attempt{notification.attempts === 1 ? '' : 's'}
              </small>
            </li>
          ))}
        </ul>
      ) : (
        <p className="muted">No notification was queued for this incident.</p>
      )}
      {incident.state === 'open' && (
        <div className="fields">
          <label>
            Note (optional)
            <textarea
              value={note}
              maxLength={500}
              rows={2}
              onChange={(event) => setNote(event.target.value)}
            />
          </label>
          {message && (
            <p className="error" role="alert">
              {message}
            </p>
          )}
          <div className="actions">
            {!incident.acknowledgedAt && (
              <button className="button" disabled={busy} onClick={() => void act('acknowledge')}>
                Acknowledge
              </button>
            )}
            <button
              className="button secondary"
              disabled={busy}
              onClick={() => void act('resolve')}
            >
              Resolve
            </button>
          </div>
          <p className="muted small">
            If the fault persists, monitoring opens a new incident at the next check.
          </p>
        </div>
      )}
    </aside>
  );
}
