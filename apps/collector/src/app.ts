import Fastify from 'fastify';
import { collectorSnapshotSchema, type CollectorSnapshot } from '@nexus/contracts';
import { dockerSocketRequest, listDockerContainers } from './docker.js';
import { createHostMetricCollector } from './host.js';

type CollectorOptions = {
  token: string;
  dockerPath?: string;
  collectHost?: () => Promise<CollectorSnapshot['host']>;
  listContainers?: () => Promise<CollectorSnapshot['docker']['containers']>;
};

export function buildCollectorApp(options: CollectorOptions) {
  if (!options.token) throw new Error('NEXUS_COLLECTOR_TOKEN is required');
  const app = Fastify({ logger: { level: process.env.LOG_LEVEL ?? 'info' } });
  const collectHost = options.collectHost ?? createHostMetricCollector();
  const listContainers =
    options.listContainers ??
    (() => listDockerContainers(dockerSocketRequest(options.dockerPath ?? '/var/run/docker.sock')));

  app.get('/healthz', async () => ({ status: 'ok' }));
  app.get(
    '/v1/snapshot',
    {
      preHandler: async (request, reply) => {
        if (request.headers.authorization !== `Bearer ${options.token}`) {
          return reply
            .status(401)
            .send({ error: { code: 'UNAUTHORIZED', message: 'Collector authorization required' } });
        }
      },
    },
    async () => {
      const host = await collectHost();
      let docker: CollectorSnapshot['docker'] = { available: true, containers: [] };
      try {
        docker.containers = await listContainers();
      } catch (error) {
        docker.available = false;
        app.log.warn({ err: error }, 'docker inventory unavailable');
      }
      return collectorSnapshotSchema.parse({ collectedAt: new Date().toISOString(), host, docker });
    },
  );
  return app;
}
