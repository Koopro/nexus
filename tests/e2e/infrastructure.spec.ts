import { expect, test } from '@playwright/test';

test('renders current host metrics and Docker inventory', async ({ page }) => {
  const now = new Date();
  await page.route('**/api/v1/services', (route) => route.fulfill({ json: { data: [] } }));
  await page.route('**/api/v1/incidents', (route) => route.fulfill({ json: { data: [] } }));
  await page.route('**/api/v1/infrastructure/overview', (route) =>
    route.fulfill({
      json: {
        data: {
          host: {
            id: 1,
            cpuPercent: 15,
            dockerAvailable: true,
            memoryTotalBytes: 1_073_741_824,
            memoryAvailableBytes: 536_870_912,
            diskTotalBytes: 2_147_483_648,
            diskAvailableBytes: 1_073_741_824,
            uptimeSeconds: 90_000,
            networkRxBytes: 1_536,
            networkTxBytes: 4_096,
            observedAt: now.toISOString(),
          },
          containers: [
            {
              containerId: 'a'.repeat(64),
              name: 'demo-container',
              image: 'nginx:stable',
              state: 'running',
              health: 'healthy',
              restartCount: 2,
              startedAt: new Date(now.getTime() - 120_000).toISOString(),
              status: 'Up 2 minutes',
              firstSeenAt: now.toISOString(),
              observedAt: now.toISOString(),
            },
          ],
          dockerAvailable: true,
          available: true,
          stale: false,
        },
      },
    }),
  );

  await page.goto('/');
  await expect(page.getByText('Host uptime')).toBeVisible();
  await expect(page.getByText('1d 1h 0m')).toBeVisible();
  await expect(page.getByText('Network received')).toBeVisible();
  await expect(page.getByText('1.5 KB')).toBeVisible();
  await expect(page.getByText('demo-container')).toBeVisible();
  await expect(page.getByText(/nginx:stable.*restarts 2/)).toBeVisible();
});

test('shows the collector-unavailable state and an API error state', async ({ page }) => {
  await page.route('**/api/v1/services', (route) => route.fulfill({ json: { data: [] } }));
  await page.route('**/api/v1/incidents', (route) => route.fulfill({ json: { data: [] } }));
  await page.route('**/api/v1/infrastructure/overview', (route) =>
    route.fulfill({
      json: {
        data: {
          host: null,
          containers: [],
          dockerAvailable: false,
          available: false,
          stale: true,
        },
      },
    }),
  );

  await page.goto('/');
  await expect(page.getByText(/No host collector has reported yet/)).toBeVisible();

  await page.route('**/api/v1/infrastructure/overview', (route) =>
    route.fulfill({ status: 503, json: { error: { code: 'NOT_READY' } } }),
  );
  await page.reload();
  await expect(page.getByText('Infrastructure data could not be loaded.')).toBeVisible();
});
