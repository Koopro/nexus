'use client';

import type { SystemStatus } from '@nexus/contracts';
import { usePolledData } from '../api-client';
import { DataState, PageHeader, StatusBadge, formatAge, formatTime } from '../ui';

export default function SettingsPage() {
  const { data, error, loading } = usePolledData<SystemStatus>('/api/v1/system/status');
  return (
    <>
      <PageHeader
        title="Settings"
        description="Read-only system status. Configuration lives in the deployment environment."
      />
      <DataState loading={loading} error={error} hasData={Boolean(data)}>
        {data && (
          <>
            <section className="section" aria-labelledby="components-heading">
              <h2 id="components-heading">Monitoring components</h2>
              <div className="table-wrap">
                <table>
                  <thead>
                    <tr>
                      <th scope="col">Component</th>
                      <th scope="col">Status</th>
                      <th scope="col">Last success</th>
                      <th scope="col">Failures in a row</th>
                      <th scope="col">Last error</th>
                    </tr>
                  </thead>
                  <tbody>
                    {data.components.map((component) => (
                      <tr key={component.component}>
                        <td>{component.label}</td>
                        <td>
                          <StatusBadge status={component.status} />
                        </td>
                        <td>{formatAge(component.lastSuccessAt)}</td>
                        <td>{component.consecutiveFailures}</td>
                        <td>{component.lastError ?? '—'}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </section>
            <div className="split">
              <section className="card" aria-labelledby="configuration-heading">
                <h2 id="configuration-heading">Configuration</h2>
                <dl className="facts">
                  <div>
                    <dt>Version</dt>
                    <dd>{data.version}</dd>
                  </div>
                  <div>
                    <dt>Migrations applied</dt>
                    <dd>
                      {data.migrations.applied} (latest{' '}
                      {formatTime(data.migrations.latestAppliedAt)})
                    </dd>
                  </div>
                  <div>
                    <dt>ntfy</dt>
                    <dd>
                      {data.notifications.configured
                        ? `Configured for ${data.notifications.serverUrl}`
                        : 'Not configured'}
                      {data.notifications.authenticationConfigured ? ', authenticated' : ''}
                    </dd>
                  </div>
                  <div>
                    <dt>Backup reporting</dt>
                    <dd>{data.backupReporting.configured ? 'Token configured' : 'Disabled'}</dd>
                  </div>
                  <div>
                    <dt>Session length</dt>
                    <dd>{data.session.ttlSeconds / 3_600} hours</dd>
                  </div>
                  <div>
                    <dt>Secure cookies</dt>
                    <dd>{data.session.cookieSecure ? 'On' : 'Off (loopback HTTP)'}</dd>
                  </div>
                  <div>
                    <dt>Infrastructure freshness limit</dt>
                    <dd>{data.infrastructure.maxAgeSeconds} seconds</dd>
                  </div>
                </dl>
              </section>
              <section className="card" aria-labelledby="storage-heading">
                <h2 id="storage-heading">Storage (estimated rows)</h2>
                <dl className="facts">
                  {data.storage.map((table) => (
                    <div key={table.table}>
                      <dt>{table.table}</dt>
                      <dd>{table.estimatedRows.toLocaleString()}</dd>
                    </div>
                  ))}
                </dl>
              </section>
            </div>
          </>
        )}
      </DataState>
    </>
  );
}
