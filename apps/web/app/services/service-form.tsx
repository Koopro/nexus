'use client';

import { useState } from 'react';
import { usePolledData } from '../api-client';

export type ServiceFormValues = {
  name: string;
  url: string;
  description: string;
  intervalSeconds: number;
  failureThreshold: number;
  expectedStatus: number;
  enabled: boolean;
  logicalServiceId: number | null;
};

export const emptyServiceForm: ServiceFormValues = {
  name: '',
  url: '',
  description: '',
  intervalSeconds: 60,
  failureThreshold: 3,
  expectedStatus: 200,
  enabled: true,
  logicalServiceId: null,
};

export default function ServiceForm({
  title,
  initial,
  onSubmit,
  onClose,
}: {
  title: string;
  initial: ServiceFormValues;
  onSubmit: (values: ServiceFormValues) => Promise<string>;
  onClose: () => void;
}) {
  const [form, setForm] = useState(initial);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const logical = usePolledData<Array<{ id: number; name: string }>>(
    '/api/v1/logical-services',
    300_000,
  );

  const submit = async (event: React.FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(await onSubmit(form));
    setBusy(false);
  };

  return (
    <form className="card form" onSubmit={submit}>
      <div className="topline">
        <h2>{title}</h2>
        <button type="button" className="button secondary" onClick={onClose}>
          Close
        </button>
      </div>
      <p className="muted">
        Only enter an endpoint you intend NEXUS to probe. Loopback, link-local, Docker-internal
        addresses and administrative ports are refused.
      </p>
      <div className="fields">
        <label>
          Name
          <input
            required
            maxLength={120}
            value={form.name}
            onChange={(event) => setForm({ ...form, name: event.target.value })}
          />
        </label>
        <label>
          Health URL
          <input
            required
            type="url"
            placeholder="https://status.example.internal/health"
            value={form.url}
            onChange={(event) => setForm({ ...form, url: event.target.value })}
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
          Check every (seconds)
          <input
            required
            type="number"
            min={15}
            max={86_400}
            value={form.intervalSeconds}
            onChange={(event) => setForm({ ...form, intervalSeconds: Number(event.target.value) })}
          />
        </label>
        <label>
          Failures before an incident
          <input
            required
            type="number"
            min={1}
            max={20}
            value={form.failureThreshold}
            onChange={(event) => setForm({ ...form, failureThreshold: Number(event.target.value) })}
          />
        </label>
        <label>
          Expected HTTP status
          <input
            required
            type="number"
            min={100}
            max={599}
            value={form.expectedStatus}
            onChange={(event) => setForm({ ...form, expectedStatus: Number(event.target.value) })}
          />
        </label>
        <label>
          Logical service
          <select
            value={form.logicalServiceId ?? ''}
            onChange={(event) =>
              setForm({
                ...form,
                logicalServiceId: event.target.value ? Number(event.target.value) : null,
              })
            }
          >
            <option value="">None</option>
            {logical.data?.map((service) => (
              <option key={service.id} value={service.id}>
                {service.name}
              </option>
            ))}
          </select>
        </label>
      </div>
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
      <div className="actions">
        <button className="button" type="submit" disabled={busy}>
          Save service
        </button>
      </div>
    </form>
  );
}
