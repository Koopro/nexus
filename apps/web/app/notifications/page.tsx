'use client';

import { useState } from 'react';
import type { NotificationHistory } from '@nexus/contracts';
import { usePolledData } from '../api-client';
import { DataState, PageHeader, StatusBadge, formatTime } from '../ui';

export default function NotificationsPage() {
  const [state, setState] = useState('');
  const { data, error, loading } = usePolledData<NotificationHistory>(
    `/api/v1/notifications?limit=100${state ? `&state=${state}` : ''}`,
  );
  return (
    <>
      <PageHeader
        title="Notifications"
        description="Delivery history for every alert NEXUS has queued."
      />
      <DataState loading={loading} error={error} hasData={Boolean(data)}>
        {data && (
          <>
            {!data.configuration.configured && (
              <p className="notice tone-warn">
                ntfy is not configured. Events are kept and sent once a server and topic are set.
              </p>
            )}
            <section className="summary-row" aria-label="Delivery summary">
              {Object.entries(data.summary).map(([name, count]) => (
                <div className="card" key={name}>
                  <div className="muted">{name}</div>
                  <div className="metric">{count}</div>
                </div>
              ))}
            </section>
            <div className="filters">
              <label>
                State
                <select value={state} onChange={(event) => setState(event.target.value)}>
                  <option value="">All</option>
                  {Object.keys(data.summary).map((name) => (
                    <option key={name} value={name}>
                      {name}
                    </option>
                  ))}
                </select>
              </label>
            </div>
            {data.records.length ? (
              <div className="table-wrap">
                <table>
                  <thead>
                    <tr>
                      <th scope="col">State</th>
                      <th scope="col">Notification</th>
                      <th scope="col">Attempts</th>
                      <th scope="col">Queued</th>
                      <th scope="col">Sent</th>
                    </tr>
                  </thead>
                  <tbody>
                    {data.records.map((record) => (
                      <tr key={record.id}>
                        <td>
                          <StatusBadge status={record.state} />
                        </td>
                        <td>
                          {record.title}
                          {record.lastError && (
                            <small className="muted block">{record.lastError}</small>
                          )}
                        </td>
                        <td>{record.attempts} of 5</td>
                        <td>{formatTime(record.createdAt)}</td>
                        <td>{record.sentAt ? formatTime(record.sentAt) : '—'}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            ) : (
              <div className="empty">No notifications match this filter.</div>
            )}
          </>
        )}
      </DataState>
    </>
  );
}
