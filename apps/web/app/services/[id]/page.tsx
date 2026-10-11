'use client';
import Link from 'next/link';
import { useEffect, useState } from 'react';
import { apiFetch } from '../../api-client';

type Detail = {
  id: number;
  name: string;
  url: string;
  lastStatus: string | null;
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
  const [detail, setDetail] = useState<Detail | null>(null);
  const [message, setMessage] = useState('Loading service history…');
  useEffect(() => {
    void params.then(({ id }) =>
      apiFetch(`/api/v1/services/${id}`)
        .then(async (response) => {
          if (!response.ok) throw new Error('Service not found');
          return response.json();
        })
        .then((body) => {
          setDetail(body.data);
          setMessage('');
        })
        .catch((error: Error) => setMessage(error.message)),
    );
  }, [params]);
  if (!detail)
    return (
      <main className="shell">
        <Link className="muted" href="/">
          ← NEXUS dashboard
        </Link>
        <p>{message}</p>
      </main>
    );
  return (
    <main className="shell">
      <Link className="muted" href="/">
        ← NEXUS dashboard
      </Link>
      <div className="header">
        <div>
          <div className="eyebrow">Service detail</div>
          <h1>{detail.name}</h1>
          <p className="muted">{detail.url}</p>
        </div>
        <span className={`status ${detail.lastStatus ?? ''}`}>
          <i className="dot" />
          {detail.lastStatus ?? 'pending'}
        </span>
      </div>
      <section className="section">
        <h2>Recent health history</h2>
        {detail.history.length ? (
          <div className="card">
            {detail.history.map((item) => (
              <div
                className="topline"
                style={{ padding: '12px 0', borderBottom: '1px solid #243044' }}
                key={item.id}
              >
                <span className={`status ${item.status}`}>
                  <i className="dot" />
                  {item.status}
                </span>
                <span className="muted">
                  HTTP {item.statusCode ?? '—'} · {item.latencyMs ?? '—'} ms ·{' '}
                  {new Date(item.observedAt).toLocaleString()}
                </span>
              </div>
            ))}
          </div>
        ) : (
          <div className="empty">No observations have been recorded yet.</div>
        )}
      </section>
    </main>
  );
}
