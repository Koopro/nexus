import { and, eq, inArray, sql } from 'drizzle-orm';
import type {
  LogicalServiceInput,
  LogicalServiceUpdate,
  ServiceDependencyInput,
  ServiceDependencyUpdate,
  ServiceResourceInput,
  ServiceResourceUpdate,
  Topology,
} from '@nexus/contracts';
import type { Database } from './index.js';
import * as schema from './schema.js';

export class TopologyError extends Error {
  constructor(
    message: string,
    readonly code: string,
    readonly statusCode: number,
  ) {
    super(message);
    this.name = 'TopologyError';
  }
}

export type DependencyPair = { sourceServiceId: number; targetServiceId: number };

export function createsDependencyCycle(
  sourceServiceId: number,
  targetServiceId: number,
  dependencies: DependencyPair[],
): boolean {
  if (sourceServiceId === targetServiceId) return true;
  const outgoing = new Map<number, number[]>();
  for (const dependency of dependencies) {
    const edges = outgoing.get(dependency.sourceServiceId) ?? [];
    edges.push(dependency.targetServiceId);
    outgoing.set(dependency.sourceServiceId, edges);
  }
  const pending = [targetServiceId];
  const visited = new Set<number>();
  while (pending.length) {
    const current = pending.pop()!;
    if (current === sourceServiceId) return true;
    if (visited.has(current)) continue;
    visited.add(current);
    pending.push(...(outgoing.get(current) ?? []));
  }
  return false;
}

function missingService() {
  return new TopologyError('Logical service not found', 'NOT_FOUND', 404);
}

async function requireFreshResource(db: Database, resourceKey: string, maxAgeSeconds: number) {
  const host = await db.query.hostMetrics.findFirst({
    orderBy: [sql`${schema.hostMetrics.observedAt} DESC`],
  });
  if (!host)
    throw new TopologyError(
      'No infrastructure inventory has been reported',
      'INVENTORY_MISSING',
      409,
    );
  if (Date.now() - host.observedAt.getTime() > maxAgeSeconds * 1000)
    throw new TopologyError('Infrastructure inventory is stale', 'INVENTORY_STALE', 409);
  if (!host.dockerAvailable)
    throw new TopologyError('Docker inventory is unavailable', 'INVENTORY_UNAVAILABLE', 409);
  const resource = await db.query.dockerContainers.findFirst({
    where: eq(schema.dockerContainers.resourceKey, resourceKey),
  });
  if (!resource)
    throw new TopologyError(
      'Resource key is not present in the current Docker inventory',
      'RESOURCE_NOT_FOUND',
      404,
    );
  return resource;
}

export async function listLogicalServices(db: Database) {
  return db.query.logicalServices.findMany({
    orderBy: [schema.logicalServices.name],
  });
}

export async function getLogicalService(db: Database, id: number) {
  return db.query.logicalServices.findFirst({
    where: eq(schema.logicalServices.id, id),
  });
}

export async function createLogicalService(db: Database, input: LogicalServiceInput) {
  const [service] = await db.insert(schema.logicalServices).values(input).returning();
  return service;
}

export async function updateLogicalService(db: Database, id: number, input: LogicalServiceUpdate) {
  return db.transaction(async (tx) => {
    const [service] = await tx
      .update(schema.logicalServices)
      .set({ ...input, updatedAt: new Date() })
      .where(eq(schema.logicalServices.id, id))
      .returning();
    return service;
  });
}

export async function deleteLogicalService(db: Database, id: number) {
  const [service] = await db
    .delete(schema.logicalServices)
    .where(eq(schema.logicalServices.id, id))
    .returning({ id: schema.logicalServices.id });
  return service;
}

export async function listServiceResourceMappings(db: Database, serviceId: number) {
  return db.query.serviceResourceMappings.findMany({
    where: eq(schema.serviceResourceMappings.logicalServiceId, serviceId),
    orderBy: [schema.serviceResourceMappings.id],
  });
}

export async function createServiceResourceMapping(
  db: Database,
  serviceId: number,
  input: ServiceResourceInput,
  maxAgeSeconds: number,
) {
  return db.transaction(async (tx) => {
    const service = await tx.query.logicalServices.findFirst({
      where: eq(schema.logicalServices.id, serviceId),
    });
    if (!service) throw missingService();
    await requireFreshResource(tx as Database, input.resourceKey, maxAgeSeconds);
    const [mapping] = await tx
      .insert(schema.serviceResourceMappings)
      .values({ logicalServiceId: serviceId, resourceType: 'docker_container', ...input })
      .returning();
    return mapping;
  });
}

export async function updateServiceResourceMapping(
  db: Database,
  serviceId: number,
  mappingId: number,
  input: ServiceResourceUpdate,
  maxAgeSeconds: number,
) {
  return db.transaction(async (tx) => {
    const existing = await tx.query.serviceResourceMappings.findFirst({
      where: and(
        eq(schema.serviceResourceMappings.id, mappingId),
        eq(schema.serviceResourceMappings.logicalServiceId, serviceId),
      ),
    });
    if (!existing) return undefined;
    if (input.resourceKey)
      await requireFreshResource(tx as Database, input.resourceKey, maxAgeSeconds);
    const [mapping] = await tx
      .update(schema.serviceResourceMappings)
      .set({ ...input, updatedAt: new Date() })
      .where(eq(schema.serviceResourceMappings.id, mappingId))
      .returning();
    return mapping;
  });
}

export async function deleteServiceResourceMapping(
  db: Database,
  serviceId: number,
  mappingId: number,
) {
  const [mapping] = await db
    .delete(schema.serviceResourceMappings)
    .where(
      and(
        eq(schema.serviceResourceMappings.id, mappingId),
        eq(schema.serviceResourceMappings.logicalServiceId, serviceId),
      ),
    )
    .returning({ id: schema.serviceResourceMappings.id });
  return mapping;
}

export async function createServiceDependency(
  db: Database,
  sourceServiceId: number,
  input: ServiceDependencyInput,
) {
  return db.transaction(async (tx) => {
    await tx.execute(sql`SELECT pg_advisory_xact_lock(2147483000, 42)`);
    if (sourceServiceId === input.dependsOnServiceId)
      throw new TopologyError('A service cannot depend on itself', 'SELF_DEPENDENCY', 400);
    const services = await tx.query.logicalServices.findMany({
      where: inArray(schema.logicalServices.id, [sourceServiceId, input.dependsOnServiceId]),
    });
    if (services.length !== new Set([sourceServiceId, input.dependsOnServiceId]).size)
      throw missingService();
    const dependencies = await tx.query.serviceDependencies.findMany({
      columns: { sourceServiceId: true, targetServiceId: true },
    });
    if (createsDependencyCycle(sourceServiceId, input.dependsOnServiceId, dependencies)) {
      throw new TopologyError('Dependency would create a cycle', 'DEPENDENCY_CYCLE', 409);
    }
    const [dependency] = await tx
      .insert(schema.serviceDependencies)
      .values({
        sourceServiceId,
        targetServiceId: input.dependsOnServiceId,
        type: input.type,
        description: input.description,
      })
      .returning();
    return dependency;
  });
}

export async function updateServiceDependency(
  db: Database,
  serviceId: number,
  dependencyId: number,
  input: ServiceDependencyUpdate,
) {
  return db.transaction(async (tx) => {
    await tx.execute(sql`SELECT pg_advisory_xact_lock(2147483000, 42)`);
    const existing = await tx.query.serviceDependencies.findFirst({
      where: and(
        eq(schema.serviceDependencies.id, dependencyId),
        eq(schema.serviceDependencies.sourceServiceId, serviceId),
      ),
    });
    if (!existing) return undefined;
    const targetServiceId = input.dependsOnServiceId ?? existing.targetServiceId;
    if (input.dependsOnServiceId !== undefined) {
      if (targetServiceId === serviceId)
        throw new TopologyError('A service cannot depend on itself', 'SELF_DEPENDENCY', 400);
      const target = await tx.query.logicalServices.findFirst({
        where: eq(schema.logicalServices.id, targetServiceId),
      });
      if (!target) throw missingService();
      const dependencies = await tx.query.serviceDependencies.findMany({
        columns: { sourceServiceId: true, targetServiceId: true },
        where: sql`${schema.serviceDependencies.id} <> ${dependencyId}`,
      });
      if (createsDependencyCycle(serviceId, targetServiceId, dependencies))
        throw new TopologyError('Dependency would create a cycle', 'DEPENDENCY_CYCLE', 409);
    }
    const [updated] = await tx
      .update(schema.serviceDependencies)
      .set({
        targetServiceId,
        ...(input.type === undefined ? {} : { type: input.type }),
        ...(input.description === undefined ? {} : { description: input.description }),
      })
      .where(eq(schema.serviceDependencies.id, dependencyId))
      .returning();
    return updated;
  });
}

export async function deleteServiceDependency(
  db: Database,
  serviceId: number,
  dependencyId: number,
) {
  const [dependency] = await db
    .delete(schema.serviceDependencies)
    .where(
      and(
        eq(schema.serviceDependencies.id, dependencyId),
        eq(schema.serviceDependencies.sourceServiceId, serviceId),
      ),
    )
    .returning({ id: schema.serviceDependencies.id });
  return dependency;
}

function resourceHealth(container: {
  state: string;
  health: string | null;
}): Topology['services'][number]['status'] {
  if (container.state === 'running') {
    if (container.health === 'unhealthy') return 'unhealthy';
    if (container.health === 'starting') return 'degraded';
    if (container.health === 'healthy') return 'healthy';
    return 'unknown';
  }
  if (container.state === 'paused' || container.state === 'restarting') return 'degraded';
  if (container.state === 'exited' || container.state === 'dead') return 'unhealthy';
  return 'unknown';
}

export async function getServiceTopology(db: Database, maxAgeSeconds: number): Promise<Topology> {
  const [host, services, mappings, dependencies, containers] = await Promise.all([
    db.query.hostMetrics.findFirst({
      orderBy: [sql`${schema.hostMetrics.observedAt} DESC`],
    }),
    db.query.logicalServices.findMany({ orderBy: [schema.logicalServices.name] }),
    db.query.serviceResourceMappings.findMany({ orderBy: [schema.serviceResourceMappings.id] }),
    db.query.serviceDependencies.findMany({ orderBy: [schema.serviceDependencies.id] }),
    db.query.dockerContainers.findMany({ orderBy: [schema.dockerContainers.name] }),
  ]);
  const inventoryStatus: Topology['inventory']['status'] = !host
    ? 'missing'
    : Date.now() - host.observedAt.getTime() > maxAgeSeconds * 1000
      ? 'stale'
      : host.dockerAvailable
        ? 'available'
        : 'unavailable';
  const containersByKey = new Map<string, typeof containers>();
  for (const container of containers) {
    const items = containersByKey.get(container.resourceKey) ?? [];
    items.push(container);
    containersByKey.set(container.resourceKey, items);
  }
  const mappingsByService = new Map<number, typeof mappings>();
  for (const mapping of mappings) {
    const items = mappingsByService.get(mapping.logicalServiceId) ?? [];
    items.push(mapping);
    mappingsByService.set(mapping.logicalServiceId, items);
  }
  const dependenciesByService = new Map<number, typeof dependencies>();
  for (const dependency of dependencies) {
    const items = dependenciesByService.get(dependency.sourceServiceId) ?? [];
    items.push(dependency);
    dependenciesByService.set(dependency.sourceServiceId, items);
  }
  const topologyServices: Topology['services'] = services.map((service) => {
    const serviceMappings = mappingsByService.get(service.id) ?? [];
    const resources: Topology['services'][number]['resources'] = serviceMappings.map((mapping) => {
      const observed = containersByKey.get(mapping.resourceKey) ?? [];
      const observationStatus =
        inventoryStatus === 'available'
          ? observed.length
            ? 'observed'
            : 'missing'
          : inventoryStatus === 'stale' || inventoryStatus === 'unavailable'
            ? inventoryStatus
            : 'unknown';
      return {
        id: mapping.id,
        resourceKey: mapping.resourceKey,
        description: mapping.description,
        observationStatus,
        containers: observed.map((container) => ({
          containerId: container.containerId,
          resourceKey: container.resourceKey,
          name: container.name,
          image: container.image,
          state: container.state,
          health: container.health,
          restartCount: container.restartCount,
          startedAt: container.startedAt?.toISOString() ?? null,
          status: container.status,
          firstSeenAt: container.firstSeenAt.toISOString(),
          observedAt: container.observedAt.toISOString(),
        })),
      };
    });
    let status: Topology['services'][number]['status'] = 'unknown';
    if (!service.enabled) {
      status = 'unknown';
    } else if (serviceMappings.length && inventoryStatus === 'stale') {
      status = 'stale';
    } else if (serviceMappings.length && inventoryStatus === 'unavailable') {
      status = 'unavailable';
    } else if (serviceMappings.length && inventoryStatus === 'missing') {
      status = 'unknown';
    } else {
      const states = resources.flatMap((resource) => resource.containers.map(resourceHealth));
      if (states.includes('unhealthy')) status = 'unhealthy';
      // A mapped resource absent from fresh inventory is a real fault, not an unknown.
      else if (
        states.includes('degraded') ||
        resources.some((resource) => resource.observationStatus === 'missing')
      )
        status = 'degraded';
      else if (
        states.length &&
        states.every((state) => state === 'healthy') &&
        resources.every((resource) => resource.observationStatus === 'observed')
      )
        status = 'healthy';
    }
    return {
      ...service,
      status,
      resources,
      dependencies: (dependenciesByService.get(service.id) ?? []).map((dependency) => ({
        id: dependency.id,
        dependsOnServiceId: dependency.targetServiceId,
        type: dependency.type,
        description: dependency.description,
      })),
    };
  });
  return {
    inventory: {
      status: inventoryStatus,
      observedAt: host?.observedAt.toISOString() ?? null,
    },
    services: topologyServices,
    dependencies: dependencies.map((dependency) => ({
      id: dependency.id,
      sourceServiceId: dependency.sourceServiceId,
      targetServiceId: dependency.targetServiceId,
      type: dependency.type,
      description: dependency.description,
    })),
  };
}
