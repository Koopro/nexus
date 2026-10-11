import { describe, expect, it } from 'vitest';
import { logicalServiceInputSchema, serviceInputSchema } from './index.js';

describe('logical service URL validation', () => {
  it('accepts credential-free HTTP(S) endpoints', () => {
    expect(
      serviceInputSchema.safeParse({
        name: 'Example',
        url: 'https://example.test/health',
      }).success,
    ).toBe(true);
  });

  it('rejects URLs with embedded credentials', () => {
    expect(
      serviceInputSchema.safeParse({
        name: 'Example',
        url: 'https://operator:fake-password@example.test/health',
      }).success,
    ).toBe(false);
  });

  it('rejects embedded credentials in informational logical-service endpoints', () => {
    expect(
      logicalServiceInputSchema.safeParse({
        slug: 'private-service',
        name: 'Private service',
        endpoint: 'https://operator:fake-password@example.test/',
      }).success,
    ).toBe(false);
  });
});
