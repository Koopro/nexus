import { describe, expect, it } from 'vitest';
import { backupConditionStates, sanitizeBackupSummary } from './backups.js';

describe('backup condition evaluation', () => {
  const baseJob = {
    enabled: true,
    expectedIntervalSeconds: 3600,
    gracePeriodSeconds: 600,
    runningTimeoutSeconds: 1800,
    staleAfterSeconds: 7200,
    observedAt: new Date('2026-10-11T10:00:00.000Z'),
    lastSuccessAt: new Date('2026-10-11T09:30:00.000Z'),
  };

  it('keeps jobs without reports unknown and does not infer overdue without history', () => {
    expect(backupConditionStates(baseJob, [], new Date('2026-10-11T12:00:00.000Z'))).toEqual(
      new Set(),
    );
    expect(
      backupConditionStates(
        { ...baseJob, expectedIntervalSeconds: null, lastSuccessAt: null },
        [
          {
            status: 'failure',
            startedAt: new Date('2026-10-01T00:00:00.000Z'),
            completedAt: new Date('2026-10-01T00:01:00.000Z'),
          },
        ],
        new Date('2026-10-11T12:00:00.000Z'),
      ),
    ).not.toContain('overdue');
  });

  it('distinguishes failure, overdue, stale and running-timeout conditions', () => {
    const failed = {
      status: 'failure' as const,
      startedAt: new Date('2026-10-11T08:00:00.000Z'),
      completedAt: new Date('2026-10-11T08:10:00.000Z'),
    };
    expect(backupConditionStates(baseJob, [failed], new Date('2026-10-11T10:00:00.000Z'))).toEqual(
      new Set(['failure']),
    );
    expect(
      backupConditionStates(
        {
          ...baseJob,
          lastSuccessAt: null,
          observedAt: new Date('2026-10-11T01:00:00.000Z'),
        },
        [failed],
        new Date('2026-10-11T10:00:00.000Z'),
      ),
    ).toEqual(new Set(['failure', 'overdue', 'stale']));
    expect(
      backupConditionStates(
        { ...baseJob, expectedIntervalSeconds: null, runningTimeoutSeconds: 60 },
        [
          {
            status: 'running',
            startedAt: new Date('2026-10-11T08:00:00.000Z'),
            completedAt: null,
          },
        ],
        new Date('2026-10-11T10:00:00.000Z'),
      ),
    ).toContain('running_timeout');
  });

  it('uses the last successful completion timestamp as the schedule baseline', () => {
    const attempt = {
      status: 'success' as const,
      startedAt: new Date('2026-10-11T09:00:00.000Z'),
      completedAt: new Date('2026-10-11T09:45:00.000Z'),
    };
    expect(
      backupConditionStates(
        { ...baseJob, lastSuccessAt: attempt.completedAt },
        [attempt],
        new Date('2026-10-11T10:30:00.000Z'),
      ),
    ).toEqual(new Set());
    expect(
      backupConditionStates(
        { ...baseJob, lastSuccessAt: attempt.completedAt },
        [attempt],
        new Date('2026-10-11T11:00:01.000Z'),
      ),
    ).toContain('overdue');
  });

  it('sanitizes paths, URLs, credentials and control characters from summaries', () => {
    expect(
      sanitizeBackupSummary(
        'Failed /srv/backups/snapshot.tar https://user:secret@example.invalid token=not-real\u0000 retry',
      ),
    ).toBe('Failed [redacted path] [redacted URL] [redacted] retry');
    expect(sanitizeBackupSummary('  \u0000  ')).toBeNull();
    expect(sanitizeBackupSummary('ordinary '.repeat(40))).toHaveLength(300);
  });
});
