'use client';

import { useCallback, useEffect, useMemo, useState } from 'react';
import type { InfrastructureOverview, Topology } from '@nexus/contracts';
import { apiFetch } from './api-client';

type ServiceForm = {
  slug: string;
  name: string;
  description: string;
  category: string;
  tags: string;
  environment: string;
  endpoint: string;
  enabled: boolean;
};

const blankForm: ServiceForm = {
  slug: '',
  name: '',
  description: '',
  category: '',
  tags: '',
  environment: '',
  endpoint: '',
  enabled: true,
};

export default function ServiceTopology() {
  const [topology, setTopology] = useState<Topology | null>(null);
  const [inventory, setInventory] = useState<InfrastructureOverview | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [mutationError, setMutationError] = useState('');
  const [busy, setBusy] = useState(false);
  const [selectedId, setSelectedId] = useState<number | null>(null);
  const [showCreate, setShowCreate] = useState(false);
  const [editing, setEditing] = useState(false);
  const [form, setForm] = useState<ServiceForm>(blankForm);
  const [resourceKey, setResourceKey] = useState('');
  const [dependsOnId, setDependsOnId] = useState('');

  const refresh = useCallback(async () => {
    try {
      const [topologyResponse, inventoryResponse] = await Promise.all([
        apiFetch('/api/v1/topology'),
        apiFetch('/api/v1/infrastructure/overview'),
      ]);
      if (!topologyResponse.ok) throw new Error(await responseMessage(topologyResponse));
      const topologyBody: { data: Topology } = await topologyResponse.json();
      setTopology(topologyBody.data);
      if (inventoryResponse.ok) {
        const inventoryBody: { data: InfrastructureOverview } = await inventoryResponse.json();
        setInventory(inventoryBody.data);
      } else {
        setInventory(null);
      }
      setError('');
      setSelectedId((previous) =>
        previous !== null && topologyBody.data.services.some((item) => item.id === previous)
          ? previous
          : (topologyBody.data.services[0]?.id ?? null),
      );
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : 'Unable to load service topology.');
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void refresh();
    const timer = window.setInterval(() => void refresh(), 30_000);
    return () => window.clearInterval(timer);
  }, [refresh]);

  const selected = topology?.services.find((service) => service.id === selectedId) ?? null;
  const options = useMemo(() => {
    const groups = new Map<string, InfrastructureOverview['containers']>();
    for (const container of inventory?.containers ?? []) {
      const group = groups.get(container.resourceKey) ?? [];
      group.push(container);
      groups.set(container.resourceKey, group);
    }
    return [...groups.entries()].map(([key, containers]) => ({
      key,
      label:
        containers.length > 1
          ? `${containers[0]?.name} (${containers.length} observed containers)`
          : `${containers[0]?.name} — ${containers[0]?.image}`,
    }));
  }, [inventory]);

  const mutate = async (path: string, method: string, body?: unknown) => {
    setBusy(true);
    setMutationError('');
    try {
      const response = await apiFetch(path, {
        method,
        headers: body === undefined ? undefined : { 'content-type': 'application/json' },
        body: body === undefined ? undefined : JSON.stringify(body),
      });
      if (!response.ok) throw new Error(await responseMessage(response));
      await refresh();
      return true;
    } catch (cause) {
      setMutationError(cause instanceof Error ? cause.message : 'The change could not be saved.');
      return false;
    } finally {
      setBusy(false);
    }
  };

  const saveService = async (event: React.FormEvent) => {
    event.preventDefault();
    const body = {
      slug: form.slug,
      name: form.name,
      description: form.description,
      category: form.category || null,
      tags: form.tags
        .split(',')
        .map((tag) => tag.trim())
        .filter(Boolean),
      environment: form.environment || null,
      endpoint: form.endpoint || null,
      enabled: form.enabled,
    };
    if (editing && selected) {
      if (await mutate(`/api/v1/logical-services/${selected.id}`, 'PATCH', body)) setEditing(false);
    } else {
      setBusy(true);
      setMutationError('');
      try {
        const response = await apiFetch('/api/v1/logical-services', {
          method: 'POST',
          headers: { 'content-type': 'application/json' },
          body: JSON.stringify(body),
        });
        if (!response.ok) throw new Error(await responseMessage(response));
        const result: { data: { id: number } } = await response.json();
        await refresh();
        setSelectedId(result.data.id);
        setShowCreate(false);
        setForm(blankForm);
      } catch (cause) {
        setMutationError(
          cause instanceof Error ? cause.message : 'The service could not be saved.',
        );
      } finally {
        setBusy(false);
      }
    }
  };

  const beginEdit = () => {
    if (!selected) return;
    setForm({
      slug: selected.slug,
      name: selected.name,
      description: selected.description,
      category: selected.category ?? '',
      tags: selected.tags.join(', '),
      environment: selected.environment ?? '',
      endpoint: selected.endpoint ?? '',
      enabled: selected.enabled,
    });
    setEditing(true);
    setShowCreate(false);
    setMutationError('');
  };

  const serviceForm = (title: string) => (
    <form className="topology-form card" onSubmit={saveService}>
      <div className="topline">
        <h3>{title}</h3>
        <button
          type="button"
          className="button secondary"
          onClick={() => {
            setShowCreate(false);
            setEditing(false);
            setMutationError('');
          }}
        >
          Cancel
        </button>
      </div>
      <div className="topology-form-grid">
        <label>
          Display name
          <input
            required
            maxLength={120}
            value={form.name}
            onChange={(event) => {
              const name = event.target.value;
              setForm((current) => ({
                ...current,
                name,
                ...(showCreate ? { slug: slugify(name) } : {}),
              }));
            }}
          />
        </label>
        <label>
          Stable slug
          <input
            required
            maxLength={100}
            pattern="[a-z0-9]+(-[a-z0-9]+)*"
            value={form.slug}
            onChange={(event) => setForm({ ...form, slug: event.target.value })}
          />
        </label>
        <label>
          Category
          <input
            maxLength={80}
            value={form.category}
            onChange={(event) => setForm({ ...form, category: event.target.value })}
          />
        </label>
        <label>
          Environment
          <input
            maxLength={80}
            value={form.environment}
            onChange={(event) => setForm({ ...form, environment: event.target.value })}
          />
        </label>
        <label>
          Tags (comma separated)
          <input
            value={form.tags}
            onChange={(event) => setForm({ ...form, tags: event.target.value })}
          />
        </label>
        <label>
          Informational endpoint (not probed)
          <input
            type="url"
            placeholder="Optional private or public URL"
            value={form.endpoint}
            onChange={(event) => setForm({ ...form, endpoint: event.target.value })}
          />
        </label>
        <label className="topology-wide">
          Description
          <textarea
            maxLength={1000}
            rows={2}
            value={form.description}
            onChange={(event) => setForm({ ...form, description: event.target.value })}
          />
        </label>
      </div>
      <label className="checkbox-label">
        <input
          type="checkbox"
          checked={form.enabled}
          onChange={(event) => setForm({ ...form, enabled: event.target.checked })}
        />
        Enabled
      </label>
      <button className="button" type="submit" disabled={busy}>
        {busy ? 'Saving…' : 'Save service'}
      </button>
    </form>
  );

  return (
    <section
      id="service-topology"
      className="section topology-section"
      aria-labelledby="topology-heading"
    >
      <div className="topline topology-heading">
        <div>
          <h2 id="topology-heading">Service topology</h2>
          <p className="muted">
            Configured relationships only. An arrow means the source service depends on its target;
            it does not prove runtime connectivity.
          </p>
        </div>
        <button
          className="button"
          onClick={() => {
            setForm(blankForm);
            setShowCreate(true);
            setEditing(false);
            setMutationError('');
          }}
        >
          + Add logical service
        </button>
      </div>
      {error ? (
        <div className="empty error-panel" role="alert">
          {error}
          <button className="button secondary" onClick={() => void refresh()}>
            Retry
          </button>
        </div>
      ) : loading ? (
        <div className="empty" role="status">
          Loading service topology…
        </div>
      ) : !topology ? (
        <div className="empty">Topology data is unavailable.</div>
      ) : (
        <>
          <div className="topology-inventory-status">
            Docker inventory:{' '}
            <StatusBadge
              status={inventory?.dockerAvailable ? 'observed' : topology.inventory.status}
            />
            {topology.inventory.observedAt
              ? ` · last host sample ${new Date(topology.inventory.observedAt).toLocaleString()}`
              : ' · no inventory sample reported'}
          </div>
          {mutationError && (
            <p className="error" role="alert">
              {mutationError}
            </p>
          )}
          {showCreate && serviceForm('Create logical service')}
          {editing && serviceForm('Edit logical service')}
          {topology.services.length ? (
            <>
              <TopologyGraph topology={topology} selectedId={selectedId} onSelect={setSelectedId} />
              <details className="topology-list">
                <summary>Accessible service and dependency list</summary>
                <div className="topology-table-wrap">
                  <table>
                    <thead>
                      <tr>
                        <th>Service</th>
                        <th>Status</th>
                        <th>Configured dependencies</th>
                        <th>Mapped resources</th>
                      </tr>
                    </thead>
                    <tbody>
                      {topology.services.map((service) => (
                        <tr key={service.id}>
                          <td>
                            <button
                              className="text-button"
                              onClick={() => setSelectedId(service.id)}
                            >
                              {service.name}
                            </button>
                            <div className="muted">{service.slug}</div>
                          </td>
                          <td>
                            <StatusBadge status={service.status} />
                          </td>
                          <td>
                            {service.dependencies.length
                              ? service.dependencies
                                  .map(
                                    (dependency) =>
                                      topology.services.find(
                                        (item) => item.id === dependency.dependsOnServiceId,
                                      )?.name ?? `#${dependency.dependsOnServiceId}`,
                                  )
                                  .join(', ')
                              : 'None configured'}
                          </td>
                          <td>{service.resources.length}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </details>
              {selected && (
                <ServiceInspector
                  service={selected}
                  services={topology.services}
                  resourceOptions={options}
                  selectedResourceKey={resourceKey}
                  selectedDependencyId={dependsOnId}
                  busy={busy}
                  onResourceChange={setResourceKey}
                  onDependencyChange={setDependsOnId}
                  onEdit={beginEdit}
                  onDeleteService={async () => {
                    if (
                      window.confirm(
                        `Delete ${selected.name}? Its configured mappings and dependencies will also be removed.`,
                      )
                    ) {
                      if (await mutate(`/api/v1/logical-services/${selected.id}`, 'DELETE')) {
                        setEditing(false);
                      }
                    }
                  }}
                  onAddResource={async (event) => {
                    event.preventDefault();
                    if (!resourceKey) return;
                    if (
                      await mutate(`/api/v1/logical-services/${selected.id}/resources`, 'POST', {
                        resourceKey,
                        description: '',
                      })
                    )
                      setResourceKey('');
                  }}
                  onUpdateResource={async (mappingId, nextKey) => {
                    await mutate(
                      `/api/v1/logical-services/${selected.id}/resources/${mappingId}`,
                      'PATCH',
                      { resourceKey: nextKey },
                    );
                  }}
                  onDeleteResource={async (mappingId) => {
                    if (window.confirm('Remove this configured resource mapping?'))
                      await mutate(
                        `/api/v1/logical-services/${selected.id}/resources/${mappingId}`,
                        'DELETE',
                      );
                  }}
                  onAddDependency={async (event) => {
                    event.preventDefault();
                    if (!dependsOnId) return;
                    if (
                      await mutate(`/api/v1/logical-services/${selected.id}/dependencies`, 'POST', {
                        dependsOnServiceId: Number(dependsOnId),
                        type: 'depends_on',
                        description: '',
                      })
                    )
                      setDependsOnId('');
                  }}
                  onUpdateDependency={async (dependencyId, dependsOnServiceId) => {
                    await mutate(
                      `/api/v1/logical-services/${selected.id}/dependencies/${dependencyId}`,
                      'PATCH',
                      { dependsOnServiceId },
                    );
                  }}
                  onDeleteDependency={async (dependencyId) => {
                    if (window.confirm('Remove this configured dependency?'))
                      await mutate(
                        `/api/v1/logical-services/${selected.id}/dependencies/${dependencyId}`,
                        'DELETE',
                      );
                  }}
                />
              )}
            </>
          ) : (
            <div className="empty">
              No logical services are configured. Add an operator-defined service to begin mapping
              resources and dependencies.
            </div>
          )}
        </>
      )}
    </section>
  );
}

function TopologyGraph({
  topology,
  selectedId,
  onSelect,
}: {
  topology: Topology;
  selectedId: number | null;
  onSelect: (id: number) => void;
}) {
  const { nodes, edges, width, height } = useMemo(() => layoutTopology(topology), [topology]);
  if (!nodes.length) return null;
  return (
    <>
      <div className="topology-legend">
        <span>Node border and label show current derived resource status.</span>
        <span>Arrows are configured “depends on” relationships.</span>
        <span>Use Tab and Enter to select a service node.</span>
      </div>
      <div className="topology-canvas" role="group" aria-label="Service dependency graph">
        <svg
          viewBox={`0 0 ${width} ${height}`}
          width={width}
          height={height}
          role="group"
          aria-labelledby="topology-svg-title topology-svg-description"
        >
          <title id="topology-svg-title">Configured service dependencies</title>
          <desc id="topology-svg-description">
            Directed arrows point from a service to the service it depends on. Statuses are derived
            from the latest mapped Docker observations and may be unknown or stale.
          </desc>
          <defs>
            <marker
              id="dependency-arrow"
              viewBox="0 0 10 10"
              refX="8"
              refY="5"
              markerWidth="7"
              markerHeight="7"
              orient="auto-start-reverse"
            >
              <path d="M 0 0 L 10 5 L 0 10 z" fill="#93a2b8" />
            </marker>
          </defs>
          {edges.map((edge) => (
            <g key={edge.id} className="topology-edge">
              <path d={edge.path} markerEnd="url(#dependency-arrow)" />
              <text x={edge.labelX} y={edge.labelY}>
                {edge.type.replaceAll('_', ' ')}
              </text>
            </g>
          ))}
          {nodes.map(({ service, x, y }) => (
            <g
              key={service.id}
              className={`topology-node status-${service.status}${selectedId === service.id ? ' selected' : ''}`}
              role="button"
              tabIndex={0}
              aria-label={`${service.name}, status ${service.status}, ${service.resources.length} mapped resources`}
              aria-pressed={selectedId === service.id}
              onClick={() => onSelect(service.id)}
              onKeyDown={(event) => {
                if (event.key === 'Enter' || event.key === ' ') {
                  event.preventDefault();
                  onSelect(service.id);
                }
              }}
            >
              <rect x={x - 92} y={y - 34} width="184" height="68" rx="12" />
              <text className="topology-node-name" x={x} y={y - 4}>
                {truncate(service.name, 24)}
              </text>
              <text className="topology-node-status" x={x} y={y + 17}>
                {service.status} · {service.resources.length} mapped
              </text>
            </g>
          ))}
        </svg>
      </div>
    </>
  );
}

function layoutTopology(topology: Topology) {
  const services = topology.services;
  const serviceById = new Map(services.map((service) => [service.id, service]));
  const levelCache = new Map<number, number>();
  const levelOf = (id: number, trail = new Set<number>()): number => {
    const cached = levelCache.get(id);
    if (cached !== undefined) return cached;
    if (trail.has(id)) return 0;
    const nextTrail = new Set(trail).add(id);
    const dependencies = serviceById.get(id)?.dependencies ?? [];
    const level = dependencies.length
      ? Math.max(
          ...dependencies.map(
            (dependency) => levelOf(dependency.dependsOnServiceId, nextTrail) + 1,
          ),
        )
      : 0;
    levelCache.set(id, level);
    return level;
  };
  const byLevel = new Map<number, Topology['services'][number][]>();
  for (const service of services) {
    const level = levelOf(service.id);
    const group = byLevel.get(level) ?? [];
    group.push(service);
    byLevel.set(level, group);
  }
  for (const group of byLevel.values())
    group.sort((left, right) => left.name.localeCompare(right.name));
  const levels = [...byLevel.keys()].sort((a, b) => a - b);
  const positions = new Map<number, { x: number; y: number; level: number }>();
  let rows = 1;
  for (const level of levels) {
    const group = byLevel.get(level) ?? [];
    rows = Math.max(rows, group.length);
    group.forEach((service, index) =>
      positions.set(service.id, { x: 130 + level * 300, y: 78 + index * 126, level }),
    );
  }
  const edges = topology.dependencies.flatMap((dependency) => {
    const source = positions.get(dependency.sourceServiceId);
    const target = positions.get(dependency.targetServiceId);
    if (!source || !target) return [];
    const startX = source.x - 94;
    const endX = target.x + 94;
    return [
      {
        ...dependency,
        path: `M ${startX} ${source.y} C ${startX - 48} ${source.y}, ${endX + 48} ${target.y}, ${endX} ${target.y}`,
        labelX: (startX + endX) / 2,
        labelY: (source.y + target.y) / 2 - 8,
      },
    ];
  });
  return {
    nodes: services.map((service) => ({
      service,
      ...(positions.get(service.id) ?? { x: 130, y: 78 }),
    })),
    edges,
    width: Math.max(300, (Math.max(0, ...levels) + 1) * 300),
    height: 104 + rows * 126,
  };
}

function ServiceInspector({
  service,
  services,
  resourceOptions,
  selectedResourceKey,
  selectedDependencyId,
  busy,
  onResourceChange,
  onDependencyChange,
  onEdit,
  onDeleteService,
  onAddResource,
  onUpdateResource,
  onDeleteResource,
  onAddDependency,
  onUpdateDependency,
  onDeleteDependency,
}: {
  service: Topology['services'][number];
  services: Topology['services'];
  resourceOptions: { key: string; label: string }[];
  selectedResourceKey: string;
  selectedDependencyId: string;
  busy: boolean;
  onResourceChange: (key: string) => void;
  onDependencyChange: (id: string) => void;
  onEdit: () => void;
  onDeleteService: () => void;
  onAddResource: (event: React.FormEvent) => void;
  onUpdateResource: (mappingId: number, key: string) => void;
  onDeleteResource: (mappingId: number) => void;
  onAddDependency: (event: React.FormEvent) => void;
  onUpdateDependency: (dependencyId: number, targetId: number) => void;
  onDeleteDependency: (dependencyId: number) => void;
}) {
  const [resourceEdits, setResourceEdits] = useState<Record<number, string>>({});
  const targets = services.filter((candidate) => candidate.id !== service.id);
  return (
    <aside className="card service-inspector" aria-labelledby="selected-service-heading">
      <div className="topline">
        <div>
          <div className="eyebrow">Selected logical service</div>
          <h3 id="selected-service-heading">{service.name}</h3>
        </div>
        <StatusBadge status={service.status} />
      </div>
      <p>{service.description || 'No description provided.'}</p>
      <div className="service-metadata">
        <span>Slug: {service.slug}</span>
        {service.category && <span>Category: {service.category}</span>}
        {service.environment && <span>Environment: {service.environment}</span>}
        {service.tags.length > 0 && <span>Tags: {service.tags.join(', ')}</span>}
        {service.endpoint && <span>Informational endpoint: {service.endpoint}</span>}
      </div>
      <div className="actions inspector-actions">
        <button className="button secondary" onClick={onEdit}>
          Edit service
        </button>
        <button className="button danger-button" onClick={onDeleteService}>
          Delete service
        </button>
      </div>
      <section className="inspector-section">
        <h4>Configured resource mappings</h4>
        <p className="muted">
          Mapping keys are operator-selected. Docker Compose project/service labels provide a
          recreation-stable key; other containers use their exact ID and need remapping after
          recreation.
        </p>
        {service.resources.length ? (
          <ul className="mapping-list">
            {service.resources.map((mapping) => {
              const editKey = resourceEdits[mapping.id] ?? mapping.resourceKey;
              return (
                <li key={mapping.id} className="mapping-item">
                  <div>
                    <code>{mapping.resourceKey}</code>
                    <StatusBadge status={mapping.observationStatus} />
                    {mapping.containers.map((container) => (
                      <div className="mapping-container" key={container.containerId}>
                        <strong>{container.name}</strong> · {container.image} ·{' '}
                        {container.health ?? container.state}
                        <span className="muted">
                          {' '}
                          · observed {new Date(container.observedAt).toLocaleString()}
                        </span>
                      </div>
                    ))}
                    {!mapping.containers.length && (
                      <div className="muted">No current container matches this mapping.</div>
                    )}
                  </div>
                  <div className="mapping-controls">
                    <select
                      aria-label={`Replace resource mapping ${mapping.resourceKey}`}
                      value={editKey}
                      onChange={(event) =>
                        setResourceEdits({ ...resourceEdits, [mapping.id]: event.target.value })
                      }
                    >
                      <option value={mapping.resourceKey}>Current mapping</option>
                      {resourceOptions
                        .filter((option) => option.key !== mapping.resourceKey)
                        .map((option) => (
                          <option key={option.key} value={option.key}>
                            {option.label}
                          </option>
                        ))}
                    </select>
                    <button
                      className="button secondary"
                      disabled={busy || editKey === mapping.resourceKey}
                      onClick={() => onUpdateResource(mapping.id, editKey)}
                    >
                      Replace
                    </button>
                    <button
                      className="button danger-button"
                      disabled={busy}
                      aria-label="Remove resource mapping"
                      onClick={() => onDeleteResource(mapping.id)}
                    >
                      Remove
                    </button>
                  </div>
                </li>
              );
            })}
          </ul>
        ) : (
          <p className="muted">No resources mapped.</p>
        )}
        <form className="inline-config-form" onSubmit={onAddResource}>
          <label>
            Observed Docker resource
            <select
              required
              value={selectedResourceKey}
              onChange={(event) => onResourceChange(event.target.value)}
              disabled={busy || !resourceOptions.length}
            >
              <option value="">Select a current inventory resource</option>
              {resourceOptions.map((option) => (
                <option key={option.key} value={option.key}>
                  {option.label} — {option.key}
                </option>
              ))}
            </select>
          </label>
          <button className="button" type="submit" disabled={busy || !selectedResourceKey}>
            Map resource
          </button>
        </form>
        {resourceOptions.length === 0 && (
          <p className="muted">No fresh Docker inventory is available to create a mapping.</p>
        )}
      </section>
      <section className="inspector-section">
        <h4>Configured dependencies</h4>
        <p className="muted">
          “{service.name} depends on target” is operator documentation, not a runtime-verified link.
        </p>
        {service.dependencies.length ? (
          <ul className="dependency-list">
            {service.dependencies.map((dependency) => {
              const target = services.find((item) => item.id === dependency.dependsOnServiceId);
              return (
                <li key={dependency.id}>
                  <span>
                    Depends on{' '}
                    <strong>{target?.name ?? `#${dependency.dependsOnServiceId}`}</strong>
                    {dependency.description && ` — ${dependency.description}`}
                  </span>
                  <div className="mapping-controls">
                    <select
                      aria-label={`Change dependency target for ${service.name}`}
                      value={dependency.dependsOnServiceId}
                      onChange={(event) =>
                        onUpdateDependency(dependency.id, Number(event.target.value))
                      }
                    >
                      <option value={dependency.dependsOnServiceId}>
                        {target?.name ?? `#${dependency.dependsOnServiceId}`}
                      </option>
                      {targets
                        .filter((item) => item.id !== dependency.dependsOnServiceId)
                        .map((item) => (
                          <option key={item.id} value={item.id}>
                            {item.name}
                          </option>
                        ))}
                    </select>
                    <button
                      className="button danger-button"
                      disabled={busy}
                      aria-label="Remove dependency"
                      onClick={() => onDeleteDependency(dependency.id)}
                    >
                      Remove
                    </button>
                  </div>
                </li>
              );
            })}
          </ul>
        ) : (
          <p className="muted">No dependencies configured.</p>
        )}
        {targets.length > 0 && (
          <form className="inline-config-form" onSubmit={onAddDependency}>
            <label>
              This service depends on
              <select
                required
                value={selectedDependencyId}
                onChange={(event) => onDependencyChange(event.target.value)}
                disabled={busy}
              >
                <option value="">Select a logical service</option>
                {targets
                  .filter(
                    (target) =>
                      !service.dependencies.some(
                        (dependency) => dependency.dependsOnServiceId === target.id,
                      ),
                  )
                  .map((target) => (
                    <option key={target.id} value={target.id}>
                      {target.name}
                    </option>
                  ))}
              </select>
            </label>
            <button className="button" type="submit" disabled={busy || !selectedDependencyId}>
              Add dependency
            </button>
          </form>
        )}
      </section>
    </aside>
  );
}

function StatusBadge({ status }: { status: string }) {
  return <span className={`topology-status status-${status}`}>{status}</span>;
}

function slugify(value: string) {
  return value
    .normalize('NFKD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-|-$/g, '')
    .slice(0, 100);
}

function truncate(value: string, length: number) {
  return value.length > length ? `${value.slice(0, length - 1)}…` : value;
}

async function responseMessage(response: Response) {
  try {
    const body: { error?: { message?: string } } = await response.json();
    return body.error?.message ?? `Request failed (${response.status})`;
  } catch {
    return `Request failed (${response.status})`;
  }
}
