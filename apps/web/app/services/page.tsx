'use client';

import Link from 'next/link';
import { useState } from 'react';
import type { ServiceStatus } from '@nexus/contracts';
import { apiSend, usePolledData } from '../api-client';
import { DataState, PageHeader, StatusBadge, formatAge } from '../ui';
import ServiceForm, { emptyServiceForm, type ServiceFormValues } from './service-form';

type Service = {
  id: number;
  name: string;
  description: string;
  url: string;
  status: ServiceStatus;
  lastCheckedAt: string | null;
  consecutiveFailures: number;
};

export default function ServicesPage() {
  const { data, error, loading, refresh } = usePolledData<Service[]>('/api/v1/services');
  const [showForm, setShowForm] = useState(false);

  const create = async (values: ServiceFormValues) => {
    const failure = await apiSend('/api/v1/services', 'POST', values);
    if (!failure) {
      setShowForm(false);
      await refresh();
    }
    return failure;
  };

  return (
    <>
      <PageHeader
        title="Services"
        description="HTTP health checks you have configured."
        actions={
          <button className="button" onClick={() => setShowForm(true)}>
            Add service
          </button>
        }
      />
      <DataState
        loading={loading}
        error={error}
        hasData={Boolean(data?.length)}
        empty="No service is configured yet. Add an endpoint that you control."
      >
        <div className="table-wrap">
          <table>
            <thead>
              <tr>
                <th scope="col">Service</th>
                <th scope="col">Status</th>
                <th scope="col">Endpoint</th>
                <th scope="col">Last check</th>
              </tr>
            </thead>
            <tbody>
              {data?.map((service) => (
                <tr key={service.id}>
                  <td>
                    <Link href={`/services/${service.id}`}>{service.name}</Link>
                  </td>
                  <td>
                    <StatusBadge status={service.status} />
                  </td>
                  <td className="url">{service.url}</td>
                  <td>{formatAge(service.lastCheckedAt)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </DataState>
      {showForm && (
        <div className="modal">
          <ServiceForm
            title="Add monitored service"
            initial={emptyServiceForm}
            onSubmit={create}
            onClose={() => setShowForm(false)}
          />
        </div>
      )}
    </>
  );
}
