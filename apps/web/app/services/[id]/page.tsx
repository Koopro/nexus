'use client';

import Link from 'next/link';
import { use, useState } from 'react';
import { useRouter } from 'next/navigation';
import type { ServiceStatus } from '@nexus/contracts';
import { apiSend, usePolledData } from '../../api-client';
import { DataState, PageHeader, StatusBadge, formatTime } from '../../ui';
import ServiceForm, { type ServiceFormValues } from '../service-form';

type Detail = ServiceFormValues & {
  id: number;
  status: ServiceStatus;
  history: {
    id: number;
    status: string;
    statusCode: number | null;
    latencyMs: number | null;
    errorMessage: string | null;
    observedAt: string;
  }[];
};

export default function ServiceDetail({ params }: { params: Promise<{ id: string }> }) {
  const { id } = use(params);
  const router = useRouter();
  const { data, error, loading, refresh } = usePolledData<Detail>(`/api/v1/services/${id}`);
  const [editing, setEditing] = useState(false);
  const [message, setMessage] = useState('');

  const save = async (values: ServiceFormValues) => {
    // The API returns a redacted URL, so unchanged fields must not be written back.
    const changes = Object.fromEntries(
      Object.entries(values).filter(
        ([key, value]) => value !== data?.[key as keyof ServiceFormValues],
      ),
    );
    if (!Object.keys(changes).length) {
      setEditing(false);
      return '';
    }
    const failure = await apiSend(`/api/v1/services/${id}`, 'PATCH', changes);
    if (!failure) {
      setEditing(false);
      await refresh();
    }
    return failure;
  };

  const setEnabled = async (enabled: boolean) => {
    setMessage(await apiSend(`/api/v1/services/${id}`, 'PATCH', { enabled }));
    await refresh();
  };

  const remove = async () => {
    if (!window.confirm('Delete this service, its history, and its incidents?')) return;
    const failure = await apiSend(`/api/v1/services/${id}`, 'DELETE');
    if (failure) setMessage(failure);
    else router.push('/services');
  };

  return (
    <>
      <Link className="muted" href="/services">
        ← Services
      </Link>
      <DataState loading={loading} error={error} hasData={Boolean(data)}>
        {data && (
          <>
            <PageHeader
              title={data.name}
              description={data.url}
              actions={
                <>
                  <StatusBadge status={data.status} />
                  <button className="button secondary" onClick={() => setEditing(true)}>
                    Edit
                  </button>
                  <button
                    className="button secondary"
                    onClick={() => void setEnabled(!data.enabled)}
                  >
                    {data.enabled ? 'Disable' : 'Enable'}
                  </button>
                  <button className="button danger" onClick={() => void remove()}>
                    Delete
                  </button>
                </>
              }
            />
            {message && (
              <p className="error" role="alert">
                {message}
              </p>
            )}
            <section className="section" aria-labelledby="history-heading">
              <h2 id="history-heading">Recent health history</h2>
              {data.history.length ? (
                <div className="table-wrap">
                  <table>
                    <thead>
                      <tr>
                        <th scope="col">Status</th>
                        <th scope="col">HTTP</th>
                        <th scope="col">Latency</th>
                        <th scope="col">Detail</th>
                        <th scope="col">Observed</th>
                      </tr>
                    </thead>
                    <tbody>
                      {data.history.map((item) => (
                        <tr key={item.id}>
                          <td>
                            <StatusBadge status={item.status} />
                          </td>
                          <td>{item.statusCode ?? '—'}</td>
                          <td>{item.latencyMs === null ? '—' : `${item.latencyMs} ms`}</td>
                          <td>{item.errorMessage ?? '—'}</td>
                          <td>{formatTime(item.observedAt)}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              ) : (
                <div className="empty">No observations have been recorded yet.</div>
              )}
            </section>
            {editing && (
              <div className="modal">
                <ServiceForm
                  title={`Edit ${data.name}`}
                  initial={{
                    name: data.name,
                    url: data.url,
                    description: data.description,
                    intervalSeconds: data.intervalSeconds,
                    failureThreshold: data.failureThreshold,
                    expectedStatus: data.expectedStatus,
                    enabled: data.enabled,
                    logicalServiceId: data.logicalServiceId,
                  }}
                  onSubmit={save}
                  onClose={() => setEditing(false)}
                />
              </div>
            )}
          </>
        )}
      </DataState>
    </>
  );
}
