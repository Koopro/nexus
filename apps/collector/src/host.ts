import { readFile, statfs } from 'node:fs/promises';
import type { CollectorSnapshot } from '@nexus/contracts';

type HostMetrics = CollectorSnapshot['host'];
type CpuTimes = { idle: number; total: number };
type SystemReader = {
  readFile: (path: string, encoding: BufferEncoding) => Promise<string>;
  statfs: (
    path: string,
  ) => Promise<{ bsize: number | bigint; blocks: number | bigint; bavail: number | bigint }>;
};

export function parseCpuTimes(value: string): CpuTimes {
  const line = value.split('\n').find((item) => /^cpu\s/.test(item));
  const fields = line?.trim().split(/\s+/).slice(1).map(Number) ?? [];
  if (fields.length < 5 || fields.some((field) => !Number.isFinite(field) || field < 0)) {
    throw new Error('Host CPU counters are missing or invalid');
  }
  const accountedFields = fields.slice(0, 8);
  const total = accountedFields.reduce((sum, field) => sum + field, 0);
  return { idle: (accountedFields[3] ?? 0) + (accountedFields[4] ?? 0), total };
}

export function parseMemInfo(value: string) {
  const values = Object.fromEntries(
    value.split('\n').flatMap((line) => {
      const match = /^(MemTotal|MemAvailable):\s+(\d+)/.exec(line);
      return match ? [[match[1], Number(match[2]) * 1024]] : [];
    }),
  );
  const total = values.MemTotal;
  const available = values.MemAvailable;
  if (
    typeof total !== 'number' ||
    typeof available !== 'number' ||
    !Number.isFinite(total) ||
    !Number.isFinite(available) ||
    total <= 0 ||
    available < 0 ||
    available > total
  ) {
    throw new Error('Host memory metrics are missing or invalid');
  }
  return { total, available };
}

export function parseNetworkBytes(value: string) {
  return value.split('\n').reduce(
    (totals, line) => {
      const match = /^\s*([^:]+):\s*(.+)$/.exec(line);
      if (!match || match[1].trim() === 'lo') return totals;
      const fields = match[2].trim().split(/\s+/).map(Number);
      if (fields.length < 9 || !Number.isFinite(fields[0]) || !Number.isFinite(fields[8])) {
        throw new Error(`Host network counters are invalid for interface ${match[1].trim()}`);
      }
      return { rx: totals.rx + (fields[0] ?? 0), tx: totals.tx + (fields[8] ?? 0) };
    },
    { rx: 0, tx: 0 },
  );
}

export function createHostMetricCollector(system: SystemReader = { readFile, statfs }) {
  let previousCpu: CpuTimes | undefined;
  return async (): Promise<HostMetrics> => {
    const [cpu, memInfo, uptime, network, disk] = await Promise.all([
      system.readFile('/proc/stat', 'utf8'),
      system.readFile('/proc/meminfo', 'utf8'),
      system.readFile('/proc/uptime', 'utf8'),
      system.readFile('/proc/net/dev', 'utf8'),
      system.statfs('/'),
    ]);
    const currentCpu = parseCpuTimes(cpu);
    const totalDelta = currentCpu.total - (previousCpu?.total ?? currentCpu.total);
    const idleDelta = currentCpu.idle - (previousCpu?.idle ?? currentCpu.idle);
    const cpuPercent =
      previousCpu && totalDelta > 0
        ? Math.max(0, Math.min(100, Math.round(((totalDelta - idleDelta) / totalDelta) * 100)))
        : null;
    previousCpu = currentCpu;
    const memory = parseMemInfo(memInfo);
    const traffic = parseNetworkBytes(network);
    const blockSize = Number(disk.bsize);
    const diskTotalBytes = blockSize * Number(disk.blocks);
    const diskAvailableBytes = blockSize * Number(disk.bavail);
    const uptimeSeconds = Number(uptime.trim().split(/\s+/)[0]);
    if (
      !Number.isFinite(blockSize) ||
      blockSize <= 0 ||
      !Number.isFinite(diskTotalBytes) ||
      !Number.isFinite(diskAvailableBytes) ||
      diskTotalBytes < 0 ||
      diskAvailableBytes < 0 ||
      diskAvailableBytes > diskTotalBytes
    ) {
      throw new Error('Host disk metrics are invalid');
    }
    if (!Number.isFinite(uptimeSeconds) || uptimeSeconds < 0)
      throw new Error('Host uptime is missing or invalid');
    return {
      cpuPercent,
      memoryTotalBytes: memory.total,
      memoryAvailableBytes: memory.available,
      diskTotalBytes,
      diskAvailableBytes,
      uptimeSeconds: Math.floor(uptimeSeconds),
      networkRxBytes: traffic.rx,
      networkTxBytes: traffic.tx,
    };
  };
}
