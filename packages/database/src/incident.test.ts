import { describe, expect, it } from 'vitest';
import { healthTransition } from './incident.js';

describe('healthTransition', () => {
  it('opens one incident after the configured failure threshold', () => {
    const beforeThreshold = healthTransition({
      status: 'unhealthy',
      previousFailures: 1,
      failureThreshold: 3,
      hasOpenIncident: false,
    });
    const thresholdReached = healthTransition({
      status: 'unhealthy',
      previousFailures: 2,
      failureThreshold: 3,
      hasOpenIncident: false,
    });
    const continuedOutage = healthTransition({
      status: 'unhealthy',
      previousFailures: 3,
      failureThreshold: 3,
      hasOpenIncident: true,
    });
    expect(beforeThreshold.event).toBeUndefined();
    expect(thresholdReached).toMatchObject({ consecutiveFailures: 3, event: 'opened' });
    expect(continuedOutage.event).toBeUndefined();
  });
  it('resolves the open incident on recovery', () => {
    expect(
      healthTransition({
        status: 'healthy',
        previousFailures: 4,
        failureThreshold: 3,
        hasOpenIncident: true,
      }),
    ).toEqual({ consecutiveFailures: 0, event: 'resolved' });
  });
});
