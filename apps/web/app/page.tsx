'use client';
import { useEffect, useMemo, useState } from 'react';
import Link from 'next/link';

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
  const refresh = async () => {
    try {
      const [s, i] = await Promise.all([fetch('/api/v1/services'), fetch('/api/v1/incidents')]);
      setServices((await s.json()).data);
      setIncidents((await i.json()).data);
    } catch {
      setError('Unable to reach the NEXUS API.');
    } finally {
      setLoading(false);
    }
  };
  useEffect(() => {
    void refresh();
  }, []);
  const healthy = useMemo(
    () => services.filter((service) => service.lastStatus === 'healthy').length,
    [services],
  );
  const save = async (event: React.FormEvent) => {
    event.preventDefault();
    setError('');
    const response = await fetch('/api/v1/services', {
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
