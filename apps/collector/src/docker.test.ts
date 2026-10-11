import { describe, expect, it } from 'vitest';
import { listDockerContainers } from './docker.js';

describe('Docker inventory', () => {
  it('uses explicit Compose identity when present and falls back to the exact container ID', async () => {
    const request = async <T>(path: string) =>
      (path.startsWith('/containers/json')
        ? [
            {
              Id: 'a'.repeat(64),
              Names: ['/demo'],
              Image: 'nginx:latest',
              State: 'running',
              Status: 'Up 5 minutes',
              Labels: {
                'com.docker.compose.project': 'operator-project',
                'com.docker.compose.service': 'web',
                'com.example.operator-note': 'not-collected',
              },
            },
            {
              Id: 'b'.repeat(64),
              Names: ['/standalone'],
              Image: 'redis:stable',
              State: 'exited',
              Status: 'Exited (0)',
            },
          ]
        : {
            State: {
              ...(path.includes('a'.repeat(64)) ? { Health: { Status: 'healthy' } } : {}),
              StartedAt: '2026-10-11T10:00:00.000Z',
            },
            RestartCount: 2,
          }) as T;
    const inventory = await listDockerContainers(request);
    expect(inventory).toEqual([
      {
        containerId: 'a'.repeat(64),
        resourceKey: 'docker-compose:operator-project:web',
        name: 'demo',
        image: 'nginx:latest',
        state: 'running',
        health: 'healthy',
        restartCount: 2,
        startedAt: '2026-10-11T10:00:00.000Z',
        status: 'Up 5 minutes',
      },
      {
        containerId: 'b'.repeat(64),
        resourceKey: `docker-container:${'b'.repeat(64)}`,
        name: 'standalone',
        image: 'redis:stable',
        state: 'exited',
        health: null,
        restartCount: 2,
        startedAt: '2026-10-11T10:00:00.000Z',
        status: 'Exited (0)',
      },
    ]);
  });
});
