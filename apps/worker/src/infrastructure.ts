import { request as httpRequest } from 'node:http';
import { collectorSnapshotSchema } from '@nexus/contracts';

const COLLECTOR_TIMEOUT_MS = 30_000;
const MAX_SNAPSHOT_BYTES = 8 * 1024 * 1024;

/** Reads a snapshot over the host collector's Unix socket, which needs no network route. */
export function fetchCollectorSocket(socketPath: string, token: string) {
  return new Promise<unknown>((resolve, reject) => {
    const request = httpRequest(
      {
        socketPath,
        path: '/v1/snapshot',
        method: 'GET',
        headers: { authorization: `Bearer ${token}` },
        timeout: COLLECTOR_TIMEOUT_MS,
      },
      (response) => {
        let body = '';
        response.setEncoding('utf8');
        response.on('data', (chunk: string) => {
          body += chunk;
          if (Buffer.byteLength(body) > MAX_SNAPSHOT_BYTES)
            request.destroy(new Error('COLLECTOR_RESPONSE_TOO_LARGE'));
        });
        response.on('error', reject);
        response.on('end', () => {
          if (response.statusCode !== 200)
            return reject(new Error(`COLLECTOR_HTTP_${response.statusCode}`));
          try {
            resolve(JSON.parse(body));
          } catch {
            reject(new Error('COLLECTOR_INVALID_RESPONSE'));
          }
        });
      },
    );
    request.setTimeout(COLLECTOR_TIMEOUT_MS, () => request.destroy(new Error('COLLECTOR_TIMEOUT')));
    request.on('error', reject);
    request.end();
  });
}

export async function collectInfrastructure(
  config: { url?: string; token?: string },
  persist: (snapshot: ReturnType<typeof collectorSnapshotSchema.parse>) => Promise<void>,
  fetcher: typeof fetch = fetch,
  fetchSocket: typeof fetchCollectorSocket = fetchCollectorSocket,
) {
  if (!config.url) return { attempted: false as const };
  if (!config.token)
    throw new Error('NEXUS_COLLECTOR_TOKEN is required when a collector URL is set');
  if (config.url.startsWith('unix:')) {
    const socketPath = new URL(config.url).pathname;
    const snapshot = withWorkerClock(
      collectorSnapshotSchema.parse(await fetchSocket(socketPath, config.token)),
    );
    await persist(snapshot);
    return { attempted: true as const, snapshot };
  }
  const collectorUrl = new URL(config.url);
  const localHost =
    collectorUrl.hostname === 'localhost' ||
    /^127(?:\.\d{1,3}){3}$/.test(collectorUrl.hostname) ||
    collectorUrl.hostname === '[::1]';
  if (
    !['http:', 'https:'].includes(collectorUrl.protocol) ||
    collectorUrl.username ||
    collectorUrl.password ||
    collectorUrl.search ||
    collectorUrl.hash ||
    (collectorUrl.protocol === 'http:' && !localHost) ||
    (collectorUrl.pathname !== '/' && collectorUrl.pathname !== '')
  ) {
    throw new Error(
      'NEXUS_COLLECTOR_URL must use HTTPS (or local HTTP) with no credentials, path, query, or fragment',
    );
  }
  collectorUrl.pathname = '/v1/snapshot';
  const response = await fetcher(collectorUrl, {
    headers: { authorization: `Bearer ${config.token}` },
    redirect: 'error',
    signal: AbortSignal.timeout(30_000),
  });
  if (!response.ok) throw new Error(`Infrastructure collector returned ${response.status}`);
  const snapshot = withWorkerClock(collectorSnapshotSchema.parse(await response.json()));
  await persist(snapshot);
  return { attempted: true as const, snapshot };
}

/** A host clock ahead of the worker must not keep old samples looking fresh. */
function withWorkerClock<T extends { collectedAt: string }>(snapshot: T, now = new Date()): T {
  return new Date(snapshot.collectedAt) > now
    ? { ...snapshot, collectedAt: now.toISOString() }
    : snapshot;
}
