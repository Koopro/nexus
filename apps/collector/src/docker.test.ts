import { describe, expect, it } from 'vitest';
import { listDockerContainers } from './docker.js';

describe('Docker inventory', () => {
  it('maps list and inspect responses into read-only inventory data', async () => {
    const request = async <T>(path: string) =>
      (path.startsWith('/containers/json')
        ? [
            {
              Id: 'abc123',
              Names: ['/demo'],
              Image: 'nginx:latest',
              State: 'running',
              Status: 'Up 5 minutes',
            },
          ]
        : {
            State: {
              Health: { Status: 'healthy' },
              StartedAt: '2026-10-11T10:00:00.000Z',
            },
            RestartCount: 2,
          }) as T;
    await expect(listDockerContainers(request)).resolves.toEqual([
      {
        containerId: 'abc123',
        name: 'demo',
        image: 'nginx:latest',
        state: 'running',
        health: 'healthy',
        restartCount: 2,
        startedAt: '2026-10-11T10:00:00.000Z',
        status: 'Up 5 minutes',
      },
    ]);
  });
});
