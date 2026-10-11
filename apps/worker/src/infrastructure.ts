import { collectorSnapshotSchema } from '@nexus/contracts';

export async function collectInfrastructure(
  config: { url?: string; token?: string },
  persist: (snapshot: ReturnType<typeof collectorSnapshotSchema.parse>) => Promise<void>,
  fetcher: typeof fetch = fetch,
) {
  if (!config.url) return { attempted: false as const };
  if (!config.token)
    throw new Error('NEXUS_COLLECTOR_TOKEN is required when a collector URL is set');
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
  const snapshot = collectorSnapshotSchema.parse(await response.json());
  await persist(snapshot);
  return { attempted: true as const, snapshot };
}
