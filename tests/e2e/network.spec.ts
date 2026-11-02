import { expect, test } from './fixtures.js';

const now = new Date('2026-10-11T21:00:00.000Z').toISOString();
const logicalService = { id: 1, slug: 'example-service', name: 'Example service' };

function makeTarget(overrides: Record<string, unknown> = {}) {
  return {
    id: 1,
    name: 'Office gateway',
    targetType: 'gateway',
    checkType: 'tcp',
    host: '192.168.1.1',
    url: null,
    port: 443,
    resolver: null,
    expectedStatus: null,
    description: 'Configured test fixture',
    tags: ['test'],
    location: 'Test-only',
    logicalServiceId: logicalService.id,
    parentTargetId: null,
    enabled: true,
    intervalSeconds: 60,
    timeoutMs: 3000,
    staleAfterSeconds: 180,
    failureThreshold: 2,
    recoveryThreshold: 1,
    consecutiveFailures: 0,
    consecutiveSuccesses: 1,
    lastStatus: 'healthy',
    lastCheckedAt: now,
    lastLatencyMs: 12,
    createdAt: now,
    updatedAt: now,
    status: 'healthy',
    stale: false,
    logicalService,
    parent: null,
    ...overrides,
  };
}

async function stubDashboard(page: import('@playwright/test').Page) {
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
  await page.route('**/api/v1/topology', (route) =>
    route.fulfill({
      json: {
        data: {
          inventory: { status: 'unavailable', observedAt: null },
          services: [],
          dependencies: [],
        },
      },
    }),
  );
  await page.route('**/api/v1/backups', (route) =>
    route.fulfill({
      json: {
        data: {
          notifications: {
            configured: false,
            serverUrl: '',
            topicConfigured: false,
            authenticationConfigured: false,
          },
          notificationDelivery: { pending: 0, retrying: 0, unconfigured: 0, failed: 0 },
          jobs: [],
        },
      },
    }),
  );
  await page.route('**/api/v1/logical-services', (route) =>
    route.fulfill({ json: { data: [logicalService] } }),
  );
}

test('configures an explicit target, inspects a mocked observation, associates service, and disables/deletes', async ({
  page,
}) => {
  await stubDashboard(page);
  const targets: ReturnType<typeof makeTarget>[] = [];
  let nextId = 1;
  await page.route('**/api/v1/network/overview', (route) =>
    route.fulfill({
      json: {
        data: {
          targets,
          telemetry: { vendorAdapters: 'unsupported', icmp: 'unsupported' },
        },
      },
    }),
  );
  await page.route('**/api/v1/network/targets', async (route) => {
    if (route.request().method() === 'POST') {
      const input = route.request().postDataJSON();
      const target = makeTarget({ ...input, id: nextId++ });
      targets.push(target);
      await route.fulfill({ status: 201, json: { data: target } });
      return;
    }
    if (route.request().method() === 'DELETE') {
      targets.splice(0);
      await route.fulfill({ json: { data: { deleted: true } } });
      return;
    }
    await route.fulfill({ json: { data: targets } });
  });
  await page.route('**/api/v1/network/targets/*', async (route) => {
    const id = Number(
      route
        .request()
        .url()
        .match(/targets\/(\d+)/)?.[1],
    );
    if (route.request().method() === 'DELETE') {
      const index = targets.findIndex((item) => item.id === id);
      if (index >= 0) targets.splice(index, 1);
      await route.fulfill({ json: { data: { deleted: true } } });
      return;
    }
    if (route.request().method() === 'PATCH') {
      const target = targets.find((item) => item.id === id)!;
      Object.assign(target, route.request().postDataJSON());
      if (!target.enabled) target.status = 'disabled';
      await route.fulfill({ json: { data: target } });
      return;
    }
    await route.fulfill({ json: { data: targets.find((item) => item.id === id) } });
  });
  await page.route('**/api/v1/network/targets/*/observations', (route) =>
    route.fulfill({
      json: {
        data: [
          {
            id: 1,
            targetId: 1,
            status: 'healthy',
            latencyMs: 12,
            statusCode: null,
            errorCode: null,
            observedAt: now,
          },
        ],
      },
    }),
  );
  await page.route('**/api/v1/network/targets/*/incidents', (route) =>
    route.fulfill({ json: { data: [] } }),
  );

  await page.goto('/network');
  const section = page.getByRole('region', { name: 'Network observability' });
  await section.getByRole('button', { name: '+ Add network target' }).click();
  await section.getByLabel('Display name').fill('Test gateway');
  await section.getByLabel('Hostname or IP address').fill('192.168.1.10');
  await section.getByLabel('TCP port').fill('443');
  await section.getByLabel('Associated logical service').selectOption('1');
  await section.getByRole('button', { name: 'Save target' }).click();
  await expect(section.getByRole('row', { name: /Test gateway/ })).toBeVisible();
  await expect(section.getByText('healthy', { exact: true }).first()).toBeVisible();
  await expect(section.getByText('12 ms').first()).toBeVisible();
  await expect(section.getByRole('link', { name: 'Example service' })).toBeVisible();
  await expect(section.getByText(/Vendor telemetry: unsupported\/unverified/)).toBeVisible();

  await section.getByRole('button', { name: 'Disable' }).click();
  await expect(section.getByText('disabled', { exact: true }).first()).toBeVisible();
  page.on('dialog', (dialog) => dialog.accept());
  await section.getByRole('button', { name: 'Delete' }).click();
  await expect(section.getByText(/No network targets are configured/)).toBeVisible();
});

test('shows unreachable and stale target history, and exposes API error state', async ({
  page,
}) => {
  await stubDashboard(page);
  let unavailable = false;
  const target = makeTarget({
    status: 'unreachable',
    lastStatus: 'unreachable',
    stale: true,
    lastCheckedAt: new Date(Date.now() - 60 * 60 * 1000).toISOString(),
    lastLatencyMs: 3000,
    consecutiveFailures: 2,
  });
  await page.route('**/api/v1/network/overview', (route) => {
    if (unavailable)
      return route.fulfill({
        status: 503,
        json: { error: { message: 'Network overview unavailable.' } },
      });
    return route.fulfill({
      json: {
        data: {
          targets: [target],
          telemetry: { vendorAdapters: 'unsupported', icmp: 'unsupported' },
        },
      },
    });
  });
  await page.route('**/api/v1/network/targets/1/observations', (route) =>
    route.fulfill({
      json: {
        data: [
          {
            id: 2,
            targetId: 1,
            status: 'unreachable',
            latencyMs: 3000,
            statusCode: null,
            errorCode: 'PROBE_TIMEOUT',
            observedAt: target.lastCheckedAt,
          },
        ],
      },
    }),
  );
  await page.route('**/api/v1/network/targets/1/incidents', (route) =>
    route.fulfill({
      json: {
        data: [
          {
            id: 12,
            state: 'open',
            openedAt: target.lastCheckedAt,
            resolvedAt: null,
            resolvedReason: null,
          },
        ],
      },
    }),
  );

  await page.goto('/network');
  const section = page.getByRole('region', { name: 'Network observability' });
  await expect(section.getByText('unreachable', { exact: true }).first()).toBeVisible();
  await expect(section.getByText('stale', { exact: true }).first()).toBeVisible();
  await expect(section.getByText('PROBE_TIMEOUT')).toBeVisible();
  await expect(section.getByText(/Incident #12 · open/)).toBeVisible();

  unavailable = true;
  await page.reload();
  await expect(section.getByRole('alert')).toContainText('Network overview unavailable.');
  await expect(section.getByRole('button', { name: 'Retry' })).toBeVisible();
});
