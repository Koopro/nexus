import { beforeEach, describe, expect, it, vi } from 'vitest';
import pino from 'pino';
import {
  dueNetworkTargets,
  dueServices,
  recordComponentResult,
  recordNetworkObservation,
  recordObservation,
  reconcileLogicalServiceIncidents,
  saveInfrastructureSnapshot,
} from '@nexus/database';
import { processNetworkChecks } from './network-checks.js';
import { createWorkerTasks } from './tasks.js';
import { collectInfrastructure } from './infrastructure.js';

vi.mock('@nexus/database', () => ({
  applyRetention: vi.fn(),
  driverError: (error: unknown) => error,
  claimBackupNotifications: vi.fn().mockResolvedValue([]),
  completeBackupNotification: vi.fn(),
  dueNetworkTargets: vi.fn(),
  dueServices: vi.fn(),
  evaluateBackupJobs: vi.fn(),
  recordComponentResult: vi.fn(),
  reconcileLogicalServiceIncidents: vi.fn(),
  recordNetworkObservation: vi.fn(),
  recordObservation: vi.fn(),
  retentionPolicyFromEnvironment: vi.fn(),
  saveInfrastructureSnapshot: vi.fn(),
}));
vi.mock('./infrastructure.js', () => ({ collectInfrastructure: vi.fn() }));
vi.mock('./check.js', () => ({
  checkHttp: vi.fn().mockResolvedValue({ status: 'healthy', latencyMs: 1 }),
}));

const db = {} as never;
const log = pino({ level: 'silent' });
const config = {
  intervalMs: 60_000,
  collector: { url: 'unix:///run/nexus-collector/collector.sock', token: 'x'.repeat(32) },
  maxInfrastructureAgeSeconds: 180,
};
const task = (name: string, overrides = config) =>
  createWorkerTasks(db, overrides, log, () => false, {}).find((item) => item.name === name)!;

describe('worker tasks', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('checks remaining services and reports the failure when one persist fails', async () => {
    vi.mocked(dueServices).mockResolvedValue([{ id: 1 }, { id: 2 }, { id: 3 }] as never);
    vi.mocked(recordObservation).mockImplementation(async (_db, id) => {
      if (id === 2) throw new Error('postgres://user:secret@db/nexus connection failed');
      return { service: undefined, event: undefined, consecutiveFailures: 0 };
    });
    await task('service-checks').run();
    expect(recordObservation).toHaveBeenCalledTimes(3);
    expect(recordComponentResult).toHaveBeenCalledWith(db, 'service-checks', {
      status: 'failing',
      error: 'TASK_FAILED',
    });
  });

  it('marks the collector unconfigured rather than failed or healthy', async () => {
    await task('collector', { ...config, collector: { url: undefined as never, token: '' } }).run();
    expect(recordComponentResult).toHaveBeenCalledWith(db, 'collector', { status: 'unconfigured' });
    expect(recordComponentResult).toHaveBeenCalledWith(db, 'docker', { status: 'unconfigured' });
  });

  it('records collector failure with a safe code and skips service reconciliation', async () => {
    vi.mocked(collectInfrastructure).mockRejectedValue(new Error('COLLECTOR_TIMEOUT'));
    await task('collector').run();
    expect(recordComponentResult).toHaveBeenCalledWith(db, 'collector', {
      status: 'failing',
      error: 'COLLECTOR_TIMEOUT',
    });
    expect(reconcileLogicalServiceIncidents).not.toHaveBeenCalled();
  });

  it('separates Docker failure from a working collector', async () => {
    vi.mocked(collectInfrastructure).mockImplementation(async (_config, persist) => {
      await persist({ docker: { available: false, containers: [] } } as never);
      return { attempted: false };
    });
    await task('collector').run();
    expect(saveInfrastructureSnapshot).toHaveBeenCalled();
    expect(recordComponentResult).toHaveBeenCalledWith(db, 'collector', { status: 'ok' });
    expect(recordComponentResult).toHaveBeenCalledWith(db, 'docker', {
      status: 'failing',
      error: 'DOCKER_UNAVAILABLE',
    });
    expect(reconcileLogicalServiceIncidents).not.toHaveBeenCalled();
  });
});

describe('network check processing', () => {
  const target = (id: number) => ({
    id,
    checkType: 'tcp',
    host: '192.168.1.10',
    url: null,
    port: 443,
    resolver: null,
    expectedStatus: null,
    timeoutMs: 100,
  });
  const result = { status: 'healthy', latencyMs: 1, statusCode: null, errorCode: null } as const;

  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('keeps probing later batches when a persist fails, then reports the failure', async () => {
    vi.mocked(dueNetworkTargets)
      .mockResolvedValueOnce([target(1), target(2)] as never)
      .mockResolvedValueOnce([target(3)] as never)
      .mockResolvedValueOnce([]);
    vi.mocked(recordNetworkObservation).mockImplementation(async (_db, id) => {
      if (id === 1) throw new Error('persist failed');
      return { event: undefined, consecutiveFailures: 0, consecutiveSuccesses: 1 };
    });
    await expect(processNetworkChecks(db, async () => result)).rejects.toThrow('1 target(s)');
    expect(recordNetworkObservation).toHaveBeenCalledTimes(3);
  });

  it('stops claiming new targets during shutdown', async () => {
    vi.mocked(dueNetworkTargets).mockResolvedValue([target(1)] as never);
    vi.mocked(recordNetworkObservation).mockResolvedValue({
      event: undefined,
      consecutiveFailures: 0,
      consecutiveSuccesses: 1,
    });
    let stopping = false;
    const check = vi.fn(async () => {
      stopping = true;
      return result;
    });
    await processNetworkChecks(
      db,
      check,
      new Date(),
      () => new Date(),
      () => stopping,
    );
    expect(dueNetworkTargets).toHaveBeenCalledTimes(1);
  });
});
