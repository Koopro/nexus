import Fastify, { type FastifyInstance } from 'fastify';
import { ZodError, z } from 'zod';
import {
  acknowledgementSchema,
  infrastructureOverviewSchema,
  serviceInputSchema,
} from '@nexus/contracts';
import {
  acknowledgeIncident,
  createService,
  getService,
  listIncidents,
  latestHostMetrics,
  listDockerContainers,
  listServices,
  serviceHistory,
  type Database,
} from '@nexus/database';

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
