import { describe, expect, it } from 'vitest';
import { deriveOverallHealth } from './overview.js';
import { dependentServiceIds } from './incidents.js';
import { serviceStatus } from './index.js';
import { backupConditionStates } from './backups.js';
import { retentionPolicyFromEnvironment } from './retention.js';

const healthy = {
  worker: 'ok',
  collector: 'ok',
  incidents: { critical: 0, warning: 0 },
  monitored: 5,
  withoutCurrentData: 0,
  faulted: 0,
  failedNotifications: 0,
} as const;

describe('overall health', () => {
  it('claims operational only with a live worker and current healthy results', () => {
    expect(deriveOverallHealth(healthy).state).toBe('operational');
    expect(deriveOverallHealth(healthy).reasons).toEqual([]);
  });

  it('never reports healthy when the worker is silent', () => {
    for (const worker of ['stale', 'missing'] as const) {
      const result = deriveOverallHealth({ ...healthy, worker });
      expect(result.state).toBe('unknown');
      expect(result.reasons.join(' ')).toMatch(/worker/i);
    }
  });

  it('keeps stale or missing results out of the healthy total', () => {
    const result = deriveOverallHealth({ ...healthy, withoutCurrentData: 2 });
    expect(result.state).toBe('unknown');
    expect(result.reasons).toContain('2 checks without current data');
  });

  it('does not report an empty installation as healthy', () => {
    expect(deriveOverallHealth({ ...healthy, monitored: 0, collector: 'unconfigured' }).state).toBe(
      'unknown',
    );
  });

  it('lets critical incidents outrank a silent worker', () => {
    expect(
      deriveOverallHealth({
        ...healthy,
        worker: 'stale',
        incidents: { critical: 1, warning: 0 },
      }).state,
    ).toBe('critical');
  });

  it('reports degraded for warnings, sub-threshold faults, and failed delivery', () => {
    expect(deriveOverallHealth({ ...healthy, incidents: { critical: 0, warning: 1 } }).state).toBe(
      'degraded',
    );
    expect(deriveOverallHealth({ ...healthy, faulted: 1 }).state).toBe('degraded');
    expect(deriveOverallHealth({ ...healthy, failedNotifications: 1 }).state).toBe('degraded');
    expect(deriveOverallHealth({ ...healthy, collector: 'failing' }).state).toBe('degraded');
  });
});

describe('service status freshness', () => {
  const now = new Date('2026-11-02T12:00:00.000Z');
  const service = {
    enabled: true,
    lastStatus: 'healthy',
    lastCheckedAt: new Date('2026-11-02T11:59:30.000Z'),
    intervalSeconds: 60,
  };

  it('stops presenting an old healthy result as healthy', () => {
    expect(serviceStatus(service, now)).toBe('healthy');
    expect(
      serviceStatus({ ...service, lastCheckedAt: new Date('2026-11-02T11:56:00.000Z') }, now),
    ).toBe('stale');
  });

  it('separates pending and disabled from healthy', () => {
    expect(serviceStatus({ ...service, lastCheckedAt: null, lastStatus: null }, now)).toBe(
      'pending',
    );
    expect(serviceStatus({ ...service, enabled: false }, now)).toBe('disabled');
  });
});

describe('affected services', () => {
  it('follows dependents transitively and terminates on any graph', () => {
    const edges = [
      { sourceServiceId: 2, targetServiceId: 1 },
      { sourceServiceId: 3, targetServiceId: 2 },
      { sourceServiceId: 4, targetServiceId: 9 },
    ];
    expect(dependentServiceIds(1, edges).sort()).toEqual([2, 3]);
    expect(dependentServiceIds(3, edges)).toEqual([]);
    expect(
      dependentServiceIds(1, [
        { sourceServiceId: 1, targetServiceId: 2 },
        { sourceServiceId: 2, targetServiceId: 1 },
      ]),
    ).toEqual([2]);
  });
});

describe('backup failure recovery semantics', () => {
  const job = {
    enabled: true,
    expectedIntervalSeconds: null,
    gracePeriodSeconds: 0,
    runningTimeoutSeconds: null,
    staleAfterSeconds: 86_400,
    observedAt: new Date('2026-11-02T10:00:00.000Z'),
    lastSuccessAt: null,
  };
  const failed = {
    status: 'failure' as const,
    startedAt: new Date('2026-11-02T08:00:00.000Z'),
    completedAt: new Date('2026-11-02T08:05:00.000Z'),
  };
  const running = {
    status: 'running' as const,
    startedAt: new Date('2026-11-02T09:00:00.000Z'),
    completedAt: null,
  };
  const succeeded = {
    status: 'success' as const,
    startedAt: new Date('2026-11-02T09:00:00.000Z'),
    completedAt: new Date('2026-11-02T09:05:00.000Z'),
  };
  const now = new Date('2026-11-02T10:00:00.000Z');

  it('keeps a failure active while the next run is only in progress', () => {
    expect(backupConditionStates(job, [running, failed], now)).toContain('failure');
  });

  it('clears the failure only when a later run succeeds', () => {
    expect(backupConditionStates(job, [succeeded, failed], now)).not.toContain('failure');
  });
});

describe('retention configuration', () => {
  it('uses defaults for absent or invalid values and allows 0 to disable', () => {
    expect(retentionPolicyFromEnvironment({}).observationDays).toBe(30);
    expect(
      retentionPolicyFromEnvironment({ NEXUS_RETENTION_OBSERVATION_DAYS: 'soon' }).observationDays,
    ).toBe(30);
    expect(
      retentionPolicyFromEnvironment({ NEXUS_RETENTION_OBSERVATION_DAYS: '-1' }).observationDays,
    ).toBe(30);
    expect(
      retentionPolicyFromEnvironment({ NEXUS_RETENTION_INCIDENT_DAYS: '0' }).incidentDays,
    ).toBe(0);
  });
});
