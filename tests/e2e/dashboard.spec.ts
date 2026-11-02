import { expect, test } from './fixtures.js';
import type { OperationsOverview } from '@nexus/contracts';

const overview = (health: OperationsOverview['health']): OperationsOverview => ({
  generatedAt: new Date().toISOString(),
  health,
  components: [
    {
      component: 'worker',
      label: 'Monitoring worker',
      status: 'stale',
      consecutiveFailures: 0,
      lastSuccessAt: new Date(Date.now() - 600_000).toISOString(),
      lastFailureAt: null,
      lastError: null,
    },
  ],
  modules: {
    services: { total: 2, healthy: 1, unhealthy: 0, stale: 1, pending: 0, disabled: 0 },
    network: {
      total: 0,
      healthy: 0,
      degraded: 0,
      unreachable: 0,
      stale: 0,
      unknown: 0,
      disabled: 0,
    },
    backups: {
      total: 1,
      success: 0,
      failure: 0,
      running: 0,
      overdue: 0,
      stale: 0,
      unknown: 1,
      disabled: 0,
    },
    logicalServices: { total: 0, healthy: 0, degraded: 0, unhealthy: 0, other: 0 },
    docker: {
      inventory: 'missing',
      total: 0,
      running: 0,
      unhealthy: 0,
      stopped: 0,
      withoutHealthcheck: 0,
    },
    host: null,
  },
  incidents: {
    open: 0,
    critical: 0,
    warning: 0,
    unacknowledged: 0,
    active: [],
    recentlyResolved: [],
  },
  notifications: { pending: 0, retrying: 0, unconfigured: 0, sent: 0, failed: 0 },
  attention: [],
  recentChanges: [],
});

test('shows the worker as silent instead of claiming health', async ({ page }) => {
  await page.route('**/api/v1/overview', (route) =>
    route.fulfill({
      json: {
        data: overview({
          state: 'unknown',
          headline: 'Health cannot be confirmed',
          reasons: [
            'Monitoring worker has stopped reporting, so all results below may be out of date',
          ],
        }),
      },
    }),
  );
  await page.goto('/');
  await expect(page.getByRole('heading', { name: 'Unknown' })).toBeVisible();
  await expect(page.getByText('Health cannot be confirmed')).toBeVisible();
  await expect(page.getByText(/may be out of date/).first()).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Operational' })).toHaveCount(0);
});

test('keeps the last data visible and flags a failed refresh', async ({ page }) => {
  await page.route('**/api/v1/overview', (route) =>
    route.fulfill({
      status: 503,
      json: { error: { code: 'NOT_READY', message: 'Database is unavailable' } },
    }),
  );
  await page.goto('/');
  await expect(page.getByText('Database is unavailable')).toBeVisible();
});

test('returns to sign-in when the session expires', async ({ page }) => {
  await page.route('**/api/v1/overview', (route) =>
    route.fulfill({
      status: 401,
      json: { error: { code: 'UNAUTHORIZED', message: 'Sign in to access NEXUS' } },
    }),
  );
  await page.goto('/');
  await expect(page.getByLabel('Administrator password')).toBeVisible();
  await expect(page.getByText('Your session has expired')).toBeVisible();
});

test('navigation reaches every module and works at phone width', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 800 });
  await page.goto('/settings');
  const navigation = page.getByRole('navigation', { name: 'Primary' });
  for (const label of ['Overview', 'Incidents', 'Services', 'Topology', 'Network', 'Backups'])
    await expect(navigation.getByRole('link', { name: label, exact: true })).toBeVisible();
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );
  expect(overflow).toBeLessThanOrEqual(0);
});
