import { describe, expect, it } from 'vitest';
import {
  backupJobUpdateSchema,
  logicalServiceUpdateSchema,
  networkTargetUpdateSchema,
} from './index.js';

describe('partial updates', () => {
  it('leaves fields the caller omitted out of the update', () => {
    expect(backupJobUpdateSchema.parse({ name: 'Renamed' })).toEqual({ name: 'Renamed' });
    expect(logicalServiceUpdateSchema.parse({ name: 'Renamed' })).toEqual({ name: 'Renamed' });
    expect(networkTargetUpdateSchema.parse({ enabled: false })).toEqual({ enabled: false });
  });

  it('rejects an empty update', () => {
    expect(backupJobUpdateSchema.safeParse({}).success).toBe(false);
    expect(logicalServiceUpdateSchema.safeParse({}).success).toBe(false);
    expect(networkTargetUpdateSchema.safeParse({}).success).toBe(false);
  });

  it('keeps field validation and explicit nulls', () => {
    expect(backupJobUpdateSchema.safeParse({ gracePeriodSeconds: -1 }).success).toBe(false);
    expect(backupJobUpdateSchema.parse({ expectedIntervalSeconds: null })).toEqual({
      expectedIntervalSeconds: null,
    });
    expect(networkTargetUpdateSchema.safeParse({ unknownField: 1 }).success).toBe(false);
  });
});
