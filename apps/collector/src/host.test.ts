import { describe, expect, it } from 'vitest';
import {
  createHostMetricCollector,
  parseCpuTimes,
  parseMemInfo,
  parseNetworkBytes,
} from './host.js';

describe('host metrics', () => {
  it('parses Linux proc values without using host-specific paths', () => {
    expect(parseCpuTimes('cpu  10 0 10 70 10 0 0 0 0 0\n')).toEqual({ total: 100, idle: 80 });
    expect(parseMemInfo('MemTotal:       100 kB\nMemAvailable:   25 kB\n')).toEqual({
      total: 102400,
      available: 25600,
    });
    expect(
      parseNetworkBytes(
        'Inter-| Receive\n  eth0: 12 0 0 0 0 0 0 0 34 0\n    lo: 99 0 0 0 0 0 0 0 99 0\n',
      ),
    ).toEqual({ rx: 12, tx: 34 });
  });
  it('calculates CPU usage after an initial sample', async () => {
    let stats = ['cpu  10 0 10 70 10 0 0 0 0 0\n', 'cpu  20 0 20 120 20 0 0 0 0 0\n'];
    const collector = createHostMetricCollector({
      readFile: async (path) =>
        path === '/proc/stat'
          ? stats.shift()!
          : path === '/proc/meminfo'
            ? 'MemTotal: 100 kB\nMemAvailable: 25 kB\n'
            : path === '/proc/uptime'
              ? '123.4 0'
              : 'eth0: 1 0 0 0 0 0 0 0 2 0',
      statfs: async () => ({ bsize: 100, blocks: 20, bavail: 5 }),
    });
    expect((await collector()).cpuPercent).toBeNull();
    expect((await collector()).cpuPercent).toBe(25);
  });
});
