import http from 'node:http';
import type { CollectorSnapshot } from '@nexus/contracts';

type DockerContainer = CollectorSnapshot['docker']['containers'][number];
type DockerRequest = <T>(path: string) => Promise<T>;
type DockerListItem = {
  Id: string;
  Names?: string[];
  Image?: string;
  Labels?: Record<string, string>;
  State?: string;
  Status?: string;
};
type DockerInspect = {
  RestartCount?: number;
  State?: { Health?: { Status?: string }; StartedAt?: string };
};

export function dockerSocketRequest(socketPath: string): DockerRequest {
  return <T>(path: string) => {
    if (path !== '/containers/json?all=1' && !/^\/containers\/[a-f0-9]{64}\/json$/i.test(path)) {
      return Promise.reject(new Error('Docker API path is not permitted'));
    }
    return new Promise<T>((resolve, reject) => {
      const request = http.request({ socketPath, path, method: 'GET' }, (response) => {
        let body = '';
        let bodyBytes = 0;
        response.setEncoding('utf8');
        response.on('error', reject);
        response.on('data', (chunk: string) => {
          bodyBytes += Buffer.byteLength(chunk);
          if (bodyBytes > 5 * 1024 * 1024) {
            request.destroy(new Error('Docker API response exceeded 5 MiB'));
            return;
          }
          body += chunk;
        });
        response.on('end', () => {
          if ((response.statusCode ?? 500) >= 300)
            return reject(new Error(`Docker API returned ${response.statusCode}`));
          try {
            resolve(JSON.parse(body) as T);
          } catch {
            reject(new Error('Docker API returned invalid JSON'));
          }
        });
      });
      request.setTimeout(5_000, () => request.destroy(new Error('Docker API request timed out')));
      request.on('error', reject);
      request.end();
    });
  };
}

export async function listDockerContainers(request: DockerRequest): Promise<DockerContainer[]> {
  const containers = await request<DockerListItem[]>('/containers/json?all=1');
  if (!Array.isArray(containers)) throw new Error('Docker API returned an invalid container list');
  const results: DockerContainer[] = [];
  for (let offset = 0; offset < containers.length; offset += 8) {
    const batch = containers.slice(offset, offset + 8);
    results.push(
      ...(await Promise.all(
        batch.map(async (container) => {
          if (!container.Id) throw new Error('Docker API returned a container without an ID');
          const inspect = await request<DockerInspect>(
            `/containers/${encodeURIComponent(container.Id)}/json`,
          );
          const startedAt = inspect.State?.StartedAt;
          const composeProject = container.Labels?.['com.docker.compose.project'];
          const composeService = container.Labels?.['com.docker.compose.service'];
          const resourceKey =
            composeProject && composeService
              ? `docker-compose:${encodeURIComponent(composeProject)}:${encodeURIComponent(composeService)}`
              : `docker-container:${container.Id}`;
          return {
            containerId: container.Id,
            resourceKey,
            name: container.Names?.[0]?.replace(/^\//, '') || container.Id.slice(0, 12),
            image: container.Image ?? 'unknown',
            state: container.State ?? 'unknown',
            health: inspect.State?.Health?.Status ?? null,
            restartCount: inspect.RestartCount ?? 0,
            startedAt: startedAt && !startedAt.startsWith('0001-01-01') ? startedAt : null,
            status: container.Status ?? container.State ?? 'unknown',
          };
        }),
      )),
    );
  }
  return results;
}
