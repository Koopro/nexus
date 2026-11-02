import { timingSafeEqual } from 'node:crypto';
import Fastify, { type FastifyInstance } from 'fastify';
import type { Writable } from 'node:stream';
import { ZodError, z } from 'zod';
import {
  acknowledgementSchema,
  incidentListQuerySchema,
  incidentPageSchema,
  incidentResolutionSchema,
  incidentSchema,
  notificationHistorySchema,
  notificationListQuerySchema,
  NEXUS_VERSION,
  operationsOverviewSchema,
  serviceUpdateSchema,
  systemStatusSchema,
  backupJobInputSchema,
  backupJobUpdateSchema,
  backupReportInputSchema,
  backupInventorySchema,
  infrastructureOverviewSchema,
  networkOverviewSchema,
  networkTargetInputSchema,
  networkTargetUpdateSchema,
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
  BackupError,
  backupNotificationSummary,
  backupOverview,
  createLogicalService,
  createServiceDependency,
  createServiceResourceMapping,
  createBackupJob,
  createService,
  databaseErrorCode,
  deleteService,
  driverError,
  deleteLogicalService,
  deleteServiceDependency,
  deleteServiceResourceMapping,
  getIncident,
  getService,
  getLogicalService,
  getServiceTopology,
  listIncidents,
  latestHostMetrics,
  listComponentHealth,
  listDockerContainers,
  listNotifications,
  notificationSummary,
  operationsOverview,
  resolveIncident,
  serviceStatus,
  storageStatus,
  updateService,
  listLogicalServices,
  listServiceResourceMappings,
  listBackupAttempts,
  listBackupJobs,
  NetworkTargetError,
  createNetworkTarget,
  deleteNetworkTarget,
  getNetworkTarget,
  listNetworkObservations,
  networkOverview,
  networkTargetIncidents,
  updateNetworkTarget,
  listServices,
  serviceHistory,
  getBackupJob,
  ingestBackupReport,
  TopologyError,
  updateLogicalService,
  updateServiceDependency,
  updateServiceResourceMapping,
  updateBackupJob,
  type Database,
} from '@nexus/database';
import { ADMIN_SESSION_TTL_SECONDS, createAdminAuth } from './auth.js';

const logicalServiceIdSchema = z.coerce.number().int().positive().max(2_147_483_647);
const backupIdSchema = z.coerce.number().int().positive().max(2_147_483_647);
const backupSlugSchema = z
  .string()
  .regex(/^[a-z0-9]+(?:-[a-z0-9]+)*$/)
  .max(100);

/** A response that breaks its contract is a server fault, unlike invalid client input. */
function respond<T>(schema: z.ZodType<T>, value: unknown): T {
  const result = schema.safeParse(value);
  if (!result.success)
    throw new Error(
      `Response contract violated: ${result.error.issues
        .map((issue) => `${issue.path.join('.')}: ${issue.code}`)
        .slice(0, 5)
        .join(', ')}`,
    );
  return result.data;
}

export function buildApp(
  db: Database,
  readiness: () => Promise<void>,
  options: {
    adminPassword?: string;
    backupReportToken?: string;
    ingestReport?: typeof ingestBackupReport;
    reportsPerMinute?: number;
    logStream?: Writable;
  } = {},
): FastifyInstance {
  const adminPassword = options.adminPassword ?? process.env.NEXUS_ADMIN_PASSWORD;
  if (!adminPassword) throw new Error('NEXUS_ADMIN_PASSWORD is required');
  const adminAuth = createAdminAuth(adminPassword);
  const app = Fastify({
    logger: {
      level: process.env.LOG_LEVEL ?? 'info',
      redact: { paths: ['req.headers', 'req.body'], censor: '[REDACTED]' },
      ...(options.logStream ? { stream: options.logStream } : {}),
    },
    bodyLimit: 8 * 1024,
  });
  const backupReportToken = options.backupReportToken ?? process.env.NEXUS_BACKUP_REPORT_TOKEN;
  const ingestReport = options.ingestReport ?? ingestBackupReport;
  const reportLimit = options.reportsPerMinute ?? 60;
  const reportWindows = new Map<string, { start: number; count: number }>();
  const loginFailures = new Map<string, { count: number; resetAt: number; blockedUntil: number }>();
  app.addHook('onRequest', async (request, reply) => {
    const path = request.url.split('?')[0]!;
    if (
      path === '/healthz' ||
      path === '/readyz' ||
      path === '/api/v1/auth/session' ||
      path === '/api/v1/auth/login' ||
      /^\/api\/v1\/backup-reports\/[^/]+$/.test(path)
    )
      return;

    const cookies = parseCookies(request.headers.cookie);
    const session = adminAuth.verifySession(cookies.nexus_session);
    if (!session)
      return reply
        .header('cache-control', 'no-store')
        .status(401)
        .send({ error: { code: 'UNAUTHORIZED', message: 'Sign in to access NEXUS' } });

    if (!['GET', 'HEAD', 'OPTIONS'].includes(request.method)) {
      const csrfHeader = request.headers['x-nexus-csrf'];
      if (
        !adminAuth.verifyCsrf(
          session.csrfToken,
          cookies.nexus_csrf,
          typeof csrfHeader === 'string' ? csrfHeader : undefined,
        )
      )
        return reply
          .header('cache-control', 'no-store')
          .status(403)
          .send({ error: { code: 'CSRF_REJECTED', message: 'Request verification failed' } });
    }
  });
  app.setNotFoundHandler((_request, reply) =>
    reply.status(404).send({ error: { code: 'NOT_FOUND', message: 'Route not found' } }),
  );
  app.setErrorHandler((error, _request, reply) => {
    if (error instanceof ZodError)
      return reply.status(400).send({
        error: {
          code: 'VALIDATION_ERROR',
          message: 'Request validation failed',
          details: z.flattenError(error),
        },
      });
    if (error instanceof TopologyError)
      return reply.status(error.statusCode).send({
        error: { code: error.code, message: error.message },
      });
    if (error instanceof BackupError)
      return reply.status(error.statusCode).send({
        error: { code: error.code, message: error.message },
      });
    if (error instanceof NetworkTargetError)
      return reply.status(error.statusCode).send({
        error: { code: error.code, message: error.message },
      });
    if (typeof error === 'object' && error !== null && 'statusCode' in error) {
      const statusCode = (error as { statusCode?: unknown }).statusCode;
      if (statusCode === 413)
        return reply.status(413).send({
          error: { code: 'PAYLOAD_TOO_LARGE', message: 'Request body exceeds the allowed size' },
        });
      // Malformed JSON and unsupported media types are client errors, not server faults.
      if (typeof statusCode === 'number' && statusCode >= 400 && statusCode < 500)
        return reply.status(statusCode).send({
          error: { code: 'BAD_REQUEST', message: 'The request could not be processed' },
        });
    }
    const databaseCode = databaseErrorCode(error);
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
    app.log.error({ err: driverError(error) }, 'request failed');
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
  app.get('/api/v1/auth/session', async (request, reply) => {
    const session = adminAuth.verifySession(parseCookies(request.headers.cookie).nexus_session);
    reply.header('cache-control', 'no-store');
    return { data: { authenticated: Boolean(session) } };
  });
  app.post('/api/v1/auth/login', async (request, reply) => {
    const input = z
      .object({ password: z.string().max(256) })
      .strict()
      .parse(request.body);
    const now = Date.now();
    for (const [address, window] of loginFailures)
      if (window.resetAt <= now && window.blockedUntil <= now) loginFailures.delete(address);
    const address = request.ip;
    const current = loginFailures.get(address);
    if ((current?.blockedUntil ?? 0) > now || (!current && loginFailures.size >= 1024)) {
      reply.header('retry-after', '300').header('cache-control', 'no-store');
      return reply
        .status(429)
        .send({ error: { code: 'RATE_LIMITED', message: 'Sign-in is temporarily rate limited' } });
    }
    if (!adminAuth.verifyPassword(input.password)) {
      const next =
        current && current.resetAt > now
          ? current
          : { count: 0, resetAt: now + 60_000, blockedUntil: 0 };
      next.count += 1;
      if (next.count >= 10) next.blockedUntil = now + 5 * 60_000;
      loginFailures.set(address, next);
      request.log.warn({ failures: next.count }, 'administrator sign-in rejected');
      reply.header('cache-control', 'no-store');
      return reply.status(401).send({
        error: { code: 'UNAUTHORIZED', message: 'Sign-in credentials are invalid' },
      });
    }

    loginFailures.delete(address);
    request.log.info('administrator signed in');
    const session = adminAuth.createSession(now);
    const secure = process.env.NEXUS_COOKIE_SECURE === 'true' ? '; Secure' : '';
    const maxAge = String(session.expiresAt - Math.floor(now / 1000));
    reply
      .header('cache-control', 'no-store')
      .header('set-cookie', [
        `nexus_session=${session.token}; Path=/; HttpOnly; SameSite=Strict; Max-Age=${maxAge}${secure}`,
        `nexus_csrf=${session.csrfToken}; Path=/; SameSite=Strict; Max-Age=${maxAge}${secure}`,
      ]);
    return { data: { authenticated: true } };
  });
  app.post('/api/v1/auth/logout', async (request, reply) => {
    const sessionToken = parseCookies(request.headers.cookie).nexus_session!;
    if (!adminAuth.revokeSession(sessionToken))
      return reply
        .header('cache-control', 'no-store')
        .status(503)
        .send({ error: { code: 'SESSION_REVOCATION_UNAVAILABLE', message: 'Sign out failed' } });
    const secure = process.env.NEXUS_COOKIE_SECURE === 'true' ? '; Secure' : '';
    reply
      .header('cache-control', 'no-store')
      .header('set-cookie', [
        `nexus_session=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0${secure}`,
        `nexus_csrf=; Path=/; SameSite=Strict; Max-Age=0${secure}`,
      ]);
    return { data: { authenticated: false } };
  });
  app.get('/api/v1/overview', async () => ({
    data: respond(
      operationsOverviewSchema,
      await operationsOverview(db, maxInfrastructureAgeSeconds()),
    ),
  }));
  app.get('/api/v1/system/status', async () => {
    const [components, storage] = await Promise.all([listComponentHealth(db), storageStatus(db)]);
    return {
      data: respond(systemStatusSchema, {
        version: NEXUS_VERSION,
        ...storage,
        components,
        notifications: backupNtfyStatus(),
        backupReporting: {
          configured: Boolean(backupReportToken && Buffer.byteLength(backupReportToken) >= 32),
        },
        session: {
          cookieSecure: process.env.NEXUS_COOKIE_SECURE === 'true',
          ttlSeconds: ADMIN_SESSION_TTL_SECONDS,
        },
        infrastructure: { maxAgeSeconds: maxInfrastructureAgeSeconds() },
      }),
    };
  });
  app.get('/api/v1/services', async () => ({
    data: (await listServices(db)).map(servicePresentation),
  }));
  app.post('/api/v1/services', async (request, reply) => {
    const input = serviceInputSchema.parse(request.body);
    const service = await createService(db, input);
    return reply.status(201).send({ data: servicePresentation(service!) });
  });
  app.patch('/api/v1/services/:id', async (request, reply) => {
    const id = logicalServiceIdSchema.parse((request.params as { id: string }).id);
    const input = serviceUpdateSchema.parse(request.body);
    const service = await updateService(db, id, input);
    if (!service)
      return reply.status(404).send({ error: { code: 'NOT_FOUND', message: 'Service not found' } });
    return { data: servicePresentation(service) };
  });
  app.delete('/api/v1/services/:id', async (request, reply) => {
    const id = logicalServiceIdSchema.parse((request.params as { id: string }).id);
    if (!(await deleteService(db, id)))
      return reply.status(404).send({ error: { code: 'NOT_FOUND', message: 'Service not found' } });
    return { data: { deleted: true } };
  });
  app.get('/api/v1/services/:id', async (request, reply) => {
    const id = logicalServiceIdSchema.parse((request.params as { id: string }).id);
    const service = await getService(db, id);
    if (!service)
      return reply.status(404).send({ error: { code: 'NOT_FOUND', message: 'Service not found' } });
    return {
      data: {
        ...servicePresentation(service),
        history: (await serviceHistory(db, id)).map(redactObservationError),
      },
    };
  });
  app.get('/api/v1/logical-services', async () => ({
    data: (await listLogicalServices(db)).map(redactLogicalServiceEndpoint),
  }));
  app.post('/api/v1/logical-services', async (request, reply) => {
    const input = logicalServiceInputSchema.parse(request.body);
    const service = await createLogicalService(db, input);
    return reply.status(201).send({ data: redactLogicalServiceEndpoint(service) });
  });
  app.get('/api/v1/logical-services/:id', async (request, reply) => {
    const id = logicalServiceIdSchema.parse((request.params as { id: string }).id);
    const topology = await getServiceTopology(db, maxInfrastructureAgeSeconds());
    const service = topology.services.find((item) => item.id === id);
    if (!service)
      return reply
        .status(404)
        .send({ error: { code: 'NOT_FOUND', message: 'Logical service not found' } });
    return { data: redactLogicalServiceEndpoint(service) };
  });
  app.patch('/api/v1/logical-services/:id', async (request, reply) => {
    const id = logicalServiceIdSchema.parse((request.params as { id: string }).id);
    const input = logicalServiceUpdateSchema.parse(request.body);
    const service = await updateLogicalService(db, id, input);
    if (!service)
      return reply
        .status(404)
        .send({ error: { code: 'NOT_FOUND', message: 'Logical service not found' } });
    return { data: redactLogicalServiceEndpoint(service) };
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
    data: respond(
      topologySchema,
      redactTopologyEndpoints(await getServiceTopology(db, maxInfrastructureAgeSeconds())),
    ),
  }));
  app.get('/api/v1/network/overview', async () => ({
    data: respond(networkOverviewSchema, await networkOverview(db)),
  }));
  app.get('/api/v1/network/targets', async () => ({
    data: respond(networkOverviewSchema, await networkOverview(db)).targets,
  }));
  app.get('/api/v1/network/targets/:id', async (request, reply) => {
    const id = logicalServiceIdSchema.parse((request.params as { id: string }).id);
    const target = await getNetworkTarget(db, id);
    if (!target)
      return reply.status(404).send({
        error: { code: 'NETWORK_TARGET_NOT_FOUND', message: 'Network target not found' },
      });
    return { data: networkTargetResponse(target) };
  });
  app.post('/api/v1/network/targets', async (request, reply) => {
    const input = networkTargetInputSchema.parse(request.body);
    const target = await createNetworkTarget(db, input);
    return reply.status(201).send({ data: networkTargetResponse(target) });
  });
  app.patch('/api/v1/network/targets/:id', async (request, reply) => {
    const id = logicalServiceIdSchema.parse((request.params as { id: string }).id);
    const input = networkTargetUpdateSchema.parse(request.body);
    const target = await updateNetworkTarget(db, id, input);
    if (!target)
      return reply.status(404).send({
        error: { code: 'NETWORK_TARGET_NOT_FOUND', message: 'Network target not found' },
      });
    return { data: networkTargetResponse(target) };
  });
  app.delete('/api/v1/network/targets/:id', async (request, reply) => {
    const id = logicalServiceIdSchema.parse((request.params as { id: string }).id);
    const target = await deleteNetworkTarget(db, id);
    if (!target)
      return reply.status(404).send({
        error: { code: 'NETWORK_TARGET_NOT_FOUND', message: 'Network target not found' },
      });
    return { data: { deleted: true } };
  });
  app.get('/api/v1/network/targets/:id/observations', async (request, reply) => {
    const id = logicalServiceIdSchema.parse((request.params as { id: string }).id);
    if (!(await getNetworkTarget(db, id)))
      return reply.status(404).send({
        error: { code: 'NETWORK_TARGET_NOT_FOUND', message: 'Network target not found' },
      });
    const observations = await listNetworkObservations(db, id);
    return {
      data: observations.map((item) => ({ ...item, observedAt: item.observedAt.toISOString() })),
    };
  });
  app.get('/api/v1/network/targets/:id/incidents', async (request, reply) => {
    const id = logicalServiceIdSchema.parse((request.params as { id: string }).id);
    if (!(await getNetworkTarget(db, id)))
      return reply.status(404).send({
        error: { code: 'NETWORK_TARGET_NOT_FOUND', message: 'Network target not found' },
      });
    return { data: await networkTargetIncidents(db, id) };
  });
  app.get('/api/v1/backups', async () => ({
    data: respond(backupInventorySchema, {
      notifications: backupNtfyStatus(),
      notificationDelivery: await backupNotificationSummary(db),
      jobs: await backupOverview(db),
    }),
  }));
  app.get('/api/v1/backup-jobs', async () => ({ data: await listBackupJobs(db) }));
  app.post('/api/v1/backup-jobs', async (request, reply) => {
    const input = backupJobInputSchema.parse(request.body);
    const job = await createBackupJob(db, input);
    return reply.status(201).send({ data: job });
  });
  app.patch('/api/v1/backup-jobs/:id', async (request, reply) => {
    const id = backupIdSchema.parse((request.params as { id: string }).id);
    const input = backupJobUpdateSchema.parse(request.body);
    const job = await updateBackupJob(db, id, input);
    if (!job)
      return reply
        .status(404)
        .send({ error: { code: 'BACKUP_JOB_NOT_FOUND', message: 'Backup job not found' } });
    return { data: job };
  });
  app.get('/api/v1/backup-jobs/:id/attempts', async (request, reply) => {
    const id = backupIdSchema.parse((request.params as { id: string }).id);
    if (!(await getBackupJob(db, id)))
      return reply
        .status(404)
        .send({ error: { code: 'BACKUP_JOB_NOT_FOUND', message: 'Backup job not found' } });
    const attempts = await listBackupAttempts(db, id);
    return {
      data: attempts.map((attempt) => ({
        ...attempt,
        startedAt: attempt.startedAt.toISOString(),
        completedAt: attempt.completedAt?.toISOString() ?? null,
        observedAt: attempt.observedAt.toISOString(),
      })),
    };
  });
  app.post(
    '/api/v1/backup-reports/:slug',
    {
      bodyLimit: 8 * 1024,
      preHandler: async (request, reply) => {
        if (!backupReportToken || Buffer.byteLength(backupReportToken) < 32)
          return reply.status(503).send({
            error: {
              code: 'REPORTING_UNAVAILABLE',
              message:
                'Backup report ingestion is not configured with a sufficiently strong credential',
            },
          });
        const supplied = request.headers['x-nexus-backup-token'];
        if (
          typeof supplied !== 'string' ||
          Buffer.byteLength(supplied) !== Buffer.byteLength(backupReportToken) ||
          !timingSafeEqual(Buffer.from(supplied), Buffer.from(backupReportToken))
        )
          return reply.status(401).send({
            error: { code: 'UNAUTHORIZED', message: 'Backup reporting credentials are invalid' },
          });
        const now = Date.now();
        const key = request.ip;
        if (reportWindows.size > 10_000) {
          for (const [address, interval] of reportWindows)
            if (now - interval.start >= 60_000) reportWindows.delete(address);
        }
        const window = reportWindows.get(key);
        if (!window && reportWindows.size >= 10_000)
          return reply.status(429).send({
            error: {
              code: 'RATE_LIMITED',
              message: 'Backup report capacity is temporarily limited',
            },
          });
        if (!window || now - window.start >= 60_000)
          reportWindows.set(key, { start: now, count: 1 });
        else if (window.count >= reportLimit) {
          reply.header('retry-after', '60');
          return reply.status(429).send({
            error: { code: 'RATE_LIMITED', message: 'Backup report rate limit exceeded' },
          });
        } else window.count += 1;
      },
    },
    async (request, reply) => {
      const slug = backupSlugSchema.parse((request.params as { slug: string }).slug);
      const report = backupReportInputSchema.parse(request.body);
      const result = await ingestReport(db, slug, report);
      return reply.status(result.duplicate ? 200 : 202).send({ data: result });
    },
  );
  app.get('/api/v1/incidents', async (request) =>
    respond(
      incidentPageSchema,
      await listIncidents(db, incidentListQuerySchema.parse(request.query)),
    ),
  );
  app.get('/api/v1/incidents/:id', async (request, reply) => {
    const id = logicalServiceIdSchema.parse((request.params as { id: string }).id);
    const incident = await getIncident(db, id);
    if (!incident)
      return reply
        .status(404)
        .send({ error: { code: 'NOT_FOUND', message: 'Incident not found' } });
    return { data: respond(incidentSchema, incident) };
  });
  app.get('/api/v1/notifications', async (request) => {
    const query = notificationListQuerySchema.parse(request.query);
    const [page, summary] = await Promise.all([
      listNotifications(db, query),
      notificationSummary(db),
    ]);
    return {
      data: respond(notificationHistorySchema, {
        configuration: backupNtfyStatus(),
        summary,
        ...page,
      }),
    };
  });
  app.get('/api/v1/infrastructure/overview', async () => {
    const host = await latestHostMetrics(db);
    const maxAgeMs = maxInfrastructureAgeSeconds() * 1000;
    const stale = !host || Date.now() - host.observedAt.getTime() > maxAgeMs;
    const dockerAvailable = Boolean(host && !stale && host.dockerAvailable);
    const containers = dockerAvailable ? await listDockerContainers(db) : [];
    const data = respond(infrastructureOverviewSchema, {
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
    const id = logicalServiceIdSchema.parse((request.params as { id: string }).id);
    const input = acknowledgementSchema.parse(request.body ?? {});
    const incident = await acknowledgeIncident(db, id, input.actor, input.note);
    if (!incident)
      return reply
        .status(404)
        .send({ error: { code: 'NOT_FOUND', message: 'Open incident not found' } });
    return { data: incident };
  });
  app.post('/api/v1/incidents/:id/resolve', async (request, reply) => {
    const id = logicalServiceIdSchema.parse((request.params as { id: string }).id);
    const input = incidentResolutionSchema.parse(request.body ?? {});
    const incident = await resolveIncident(db, id, input.actor, input.note);
    if (!incident)
      return reply
        .status(404)
        .send({ error: { code: 'NOT_FOUND', message: 'Open incident not found' } });
    return { data: incident };
  });
  return app;
}

function maxInfrastructureAgeSeconds() {
  const configured = Number(process.env.NEXUS_INFRASTRUCTURE_MAX_AGE_SECONDS || 180);
  return Number.isInteger(configured) && configured >= 30 ? configured : 180;
}

function servicePresentation<T extends Parameters<typeof serviceStatus>[0] & { url: string }>(
  service: T,
) {
  return { ...redactServiceUrl(service), status: serviceStatus(service) };
}

function networkTargetResponse<T extends { checkStartedAt: unknown }>(target: T) {
  const { checkStartedAt: _checkStartedAt, ...publicTarget } = target;
  return publicTarget;
}

function parseCookies(header: string | undefined) {
  const result: Record<string, string> = {};
  for (const item of header?.split(';') ?? []) {
    const separator = item.indexOf('=');
    if (separator < 1) continue;
    const name = item.slice(0, separator).trim();
    if (name && !(name in result)) result[name] = item.slice(separator + 1).trim();
  }
  return result;
}

function redactServiceUrl<T extends { url: string }>(service: T): T {
  try {
    const url = new URL(service.url);
    url.username = '';
    url.password = '';
    url.search = '';
    url.hash = '';
    return { ...service, url: url.toString() };
  } catch {
    return { ...service, url: '[redacted invalid URL]' };
  }
}

function redactObservationError<T extends { errorMessage: string | null }>(observation: T): T {
  const errorMessage = observation.errorMessage;
  const safeError =
    errorMessage === 'Request timed out' ||
    /^Expected HTTP \d{3}, got \d{3}$/.test(errorMessage ?? '')
      ? errorMessage
      : errorMessage
        ? 'Request failed'
        : null;
  return { ...observation, errorMessage: safeError };
}

function redactLogicalServiceEndpoint<T extends { endpoint: string | null }>(service: T): T {
  if (!service.endpoint) return service;
  try {
    const endpoint = new URL(service.endpoint);
    endpoint.username = '';
    endpoint.password = '';
    endpoint.search = '';
    endpoint.hash = '';
    return { ...service, endpoint: endpoint.toString() };
  } catch {
    return { ...service, endpoint: '[redacted invalid URL]' };
  }
}

function redactTopologyEndpoints<T extends { services: Array<{ endpoint: string | null }> }>(
  topology: T,
): T {
  return { ...topology, services: topology.services.map(redactLogicalServiceEndpoint) };
}

function backupNtfyStatus() {
  const serverUrl = (
    process.env.NTFY_SERVER_URL ||
    process.env.NTFY_BASE_URL ||
    'https://ntfy.sh'
  ).replace(/\/+$/, '');
  let validServer = false;
  try {
    const parsed = new URL(serverUrl);
    validServer =
      ['http:', 'https:'].includes(parsed.protocol) &&
      !parsed.username &&
      !parsed.password &&
      !parsed.search &&
      !parsed.hash;
  } catch {
    validServer = false;
  }
  const topicConfigured = process.env.NTFY_CONFIGURED === 'true' || Boolean(process.env.NTFY_TOPIC);
  const authenticationConfigured =
    process.env.NTFY_AUTH_CONFIGURED === 'true' || Boolean(process.env.NTFY_TOKEN);
  return {
    configured: Boolean(topicConfigured && validServer),
    serverUrl: validServer ? new URL(serverUrl).origin : '',
    topicConfigured,
    authenticationConfigured,
  };
}
