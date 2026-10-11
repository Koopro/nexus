import Fastify, { type FastifyInstance } from 'fastify';
import { ZodError, z } from 'zod';
import {
  acknowledgementSchema,
  infrastructureOverviewSchema,
  logicalServiceInputSchema,
  logicalServiceUpdateSchema,
  serviceDependencyInputSchema,
  serviceDependencyUpdateSchema,
  serviceResourceInputSchema,
  serviceResourceUpdateSchema,
  serviceInputSchema,
  topologySchema,
} from '@nexus/contracts';
import {
  acknowledgeIncident,
  createLogicalService,
  createServiceDependency,
  createServiceResourceMapping,
  createService,
  deleteLogicalService,
  deleteServiceDependency,
  deleteServiceResourceMapping,
  getService,
  getLogicalService,
  getServiceTopology,
  listIncidents,
  latestHostMetrics,
  listDockerContainers,
  listLogicalServices,
  listServiceResourceMappings,
  listServices,
  serviceHistory,
  TopologyError,
  updateLogicalService,
  updateServiceDependency,
  updateServiceResourceMapping,
  type Database,
} from '@nexus/database';

const logicalServiceIdSchema = z.coerce.number().int().positive().max(2_147_483_647);

export function buildApp(db: Database, readiness: () => Promise<void>): FastifyInstance {
  const app = Fastify({ logger: { level: process.env.LOG_LEVEL ?? 'info' } });
  app.setErrorHandler((error, _request, reply) => {
    if (error instanceof ZodError)
      return reply.status(400).send({
        error: {
          code: 'VALIDATION_ERROR',
          message: 'Request validation failed',
          details: error.flatten(),
        },
      });
    if (error instanceof TopologyError)
      return reply.status(error.statusCode).send({
        error: { code: error.code, message: error.message },
      });
    const databaseCode =
      typeof error === 'object' && error !== null && 'code' in error
        ? (error as { code?: unknown }).code
        : undefined;
    if (databaseCode === '23505')
      return reply
        .status(409)
        .send({ error: { code: 'CONFLICT', message: 'A matching record already exists' } });
    if (databaseCode === '23503')
      return reply
        .status(404)
        .send({ error: { code: 'NOT_FOUND', message: 'A referenced record does not exist' } });
    if (databaseCode === '23514')
      return reply.status(400).send({
        error: { code: 'VALIDATION_ERROR', message: 'A database constraint was violated' },
      });
    app.log.error(error);
    return reply
      .status(500)
      .send({ error: { code: 'INTERNAL_ERROR', message: 'Unexpected server error' } });
  });
  app.get('/healthz', async () => ({ status: 'ok' }));
  app.get('/readyz', async (_request, reply) => {
    try {
      await readiness();
      return { status: 'ready' };
    } catch {
      return reply
        .status(503)
        .send({ error: { code: 'NOT_READY', message: 'Database is unavailable' } });
    }
  });
  app.get('/api/v1/services', async () => ({ data: await listServices(db) }));
  app.post('/api/v1/services', async (request, reply) => {
    const input = serviceInputSchema.parse(request.body);
    const service = await createService(db, input);
    return reply.status(201).send({ data: service });
  });
  app.get('/api/v1/services/:id', async (request, reply) => {
    const id = z.coerce
      .number()
      .int()
      .positive()
      .parse((request.params as { id: string }).id);
    const service = await getService(db, id);
    if (!service)
      return reply.status(404).send({ error: { code: 'NOT_FOUND', message: 'Service not found' } });
    return { data: { ...service, history: await serviceHistory(db, id) } };
  });
  app.get('/api/v1/logical-services', async () => ({
    data: await listLogicalServices(db),
  }));
  app.post('/api/v1/logical-services', async (request, reply) => {
    const input = logicalServiceInputSchema.parse(request.body);
    const service = await createLogicalService(db, input);
    return reply.status(201).send({ data: service });
  });
  app.get('/api/v1/logical-services/:id', async (request, reply) => {
    const id = logicalServiceIdSchema.parse((request.params as { id: string }).id);
    const topology = await getServiceTopology(db, maxInfrastructureAgeSeconds());
    const service = topology.services.find((item) => item.id === id);
    if (!service)
      return reply
        .status(404)
        .send({ error: { code: 'NOT_FOUND', message: 'Logical service not found' } });
    return { data: service };
  });
  app.patch('/api/v1/logical-services/:id', async (request, reply) => {
    const id = logicalServiceIdSchema.parse((request.params as { id: string }).id);
    const input = logicalServiceUpdateSchema.parse(request.body);
    const service = await updateLogicalService(db, id, input);
    if (!service)
      return reply
        .status(404)
        .send({ error: { code: 'NOT_FOUND', message: 'Logical service not found' } });
    return { data: service };
  });
  app.delete('/api/v1/logical-services/:id', async (request, reply) => {
    const id = logicalServiceIdSchema.parse((request.params as { id: string }).id);
    const service = await deleteLogicalService(db, id);
    if (!service)
      return reply
        .status(404)
        .send({ error: { code: 'NOT_FOUND', message: 'Logical service not found' } });
    return { data: { deleted: true } };
  });
  app.get('/api/v1/logical-services/:id/resources', async (request, reply) => {
    const id = logicalServiceIdSchema.parse((request.params as { id: string }).id);
    if (!(await getLogicalService(db, id)))
      return reply
        .status(404)
        .send({ error: { code: 'NOT_FOUND', message: 'Logical service not found' } });
    return { data: await listServiceResourceMappings(db, id) };
  });
  app.post('/api/v1/logical-services/:id/resources', async (request, reply) => {
    const id = logicalServiceIdSchema.parse((request.params as { id: string }).id);
    const input = serviceResourceInputSchema.parse(request.body);
    const mapping = await createServiceResourceMapping(
      db,
      id,
      input,
      maxInfrastructureAgeSeconds(),
    );
    return reply.status(201).send({ data: mapping });
  });
  app.patch('/api/v1/logical-services/:id/resources/:mappingId', async (request, reply) => {
    const params = request.params as { id: string; mappingId: string };
    const id = logicalServiceIdSchema.parse(params.id);
    const mappingId = logicalServiceIdSchema.parse(params.mappingId);
    const input = serviceResourceUpdateSchema.parse(request.body);
    const mapping = await updateServiceResourceMapping(
      db,
      id,
      mappingId,
      input,
      maxInfrastructureAgeSeconds(),
    );
    if (!mapping)
      return reply
        .status(404)
        .send({ error: { code: 'NOT_FOUND', message: 'Resource mapping not found' } });
    return { data: mapping };
  });
  app.delete('/api/v1/logical-services/:id/resources/:mappingId', async (request, reply) => {
    const params = request.params as { id: string; mappingId: string };
    const id = logicalServiceIdSchema.parse(params.id);
    const mappingId = logicalServiceIdSchema.parse(params.mappingId);
    const mapping = await deleteServiceResourceMapping(db, id, mappingId);
    if (!mapping)
      return reply
        .status(404)
        .send({ error: { code: 'NOT_FOUND', message: 'Resource mapping not found' } });
    return { data: { deleted: true } };
  });
  app.post('/api/v1/logical-services/:id/dependencies', async (request, reply) => {
    const id = logicalServiceIdSchema.parse((request.params as { id: string }).id);
    const input = serviceDependencyInputSchema.parse(request.body);
    const dependency = await createServiceDependency(db, id, input);
    return reply.status(201).send({ data: dependency });
  });
  app.patch('/api/v1/logical-services/:id/dependencies/:dependencyId', async (request, reply) => {
    const params = request.params as { id: string; dependencyId: string };
    const id = logicalServiceIdSchema.parse(params.id);
    const dependencyId = logicalServiceIdSchema.parse(params.dependencyId);
    const input = serviceDependencyUpdateSchema.parse(request.body);
    const dependency = await updateServiceDependency(db, id, dependencyId, input);
    if (!dependency)
      return reply
        .status(404)
        .send({ error: { code: 'NOT_FOUND', message: 'Dependency not found' } });
    return { data: dependency };
  });
  app.delete('/api/v1/logical-services/:id/dependencies/:dependencyId', async (request, reply) => {
    const params = request.params as { id: string; dependencyId: string };
    const id = logicalServiceIdSchema.parse(params.id);
    const dependencyId = logicalServiceIdSchema.parse(params.dependencyId);
    const dependency = await deleteServiceDependency(db, id, dependencyId);
    if (!dependency)
      return reply
        .status(404)
        .send({ error: { code: 'NOT_FOUND', message: 'Dependency not found' } });
    return { data: { deleted: true } };
  });
  app.get('/api/v1/topology', async () => ({
    data: topologySchema.parse(await getServiceTopology(db, maxInfrastructureAgeSeconds())),
  }));
  app.get('/api/v1/incidents', async () => ({ data: await listIncidents(db) }));
  app.get('/api/v1/infrastructure/overview', async () => {
    const host = await latestHostMetrics(db);
    const maxAgeMs = Number(process.env.NEXUS_INFRASTRUCTURE_MAX_AGE_SECONDS ?? 180) * 1000;
    const stale = !host || Date.now() - host.observedAt.getTime() > maxAgeMs;
    const dockerAvailable = Boolean(host && !stale && host.dockerAvailable);
    const containers = dockerAvailable ? await listDockerContainers(db) : [];
    const data = infrastructureOverviewSchema.parse({
      host: host ? { ...host, observedAt: host.observedAt.toISOString() } : null,
      containers: containers.map((container) => ({
        ...container,
        startedAt: container.startedAt?.toISOString() ?? null,
        firstSeenAt: container.firstSeenAt.toISOString(),
        observedAt: container.observedAt.toISOString(),
      })),
      dockerAvailable,
      available: Boolean(host) && !stale,
      stale,
    });
    return { data };
  });
  app.post('/api/v1/incidents/:id/acknowledge', async (request, reply) => {
    const id = z.coerce
      .number()
      .int()
      .positive()
      .parse((request.params as { id: string }).id);
    const input = acknowledgementSchema.parse(request.body ?? {});
    const incident = await acknowledgeIncident(db, id, input.actor, input.note);
    if (!incident)
      return reply
        .status(404)
        .send({ error: { code: 'NOT_FOUND', message: 'Open incident not found' } });
    return { data: incident };
  });
  return app;
}

function maxInfrastructureAgeSeconds() {
  return Number(process.env.NEXUS_INFRASTRUCTURE_MAX_AGE_SECONDS ?? 180);
}
