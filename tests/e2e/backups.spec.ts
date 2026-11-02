import { expect, test } from './fixtures.js';

test('configures a backup job and displays reports, history, overdue state, and recovery', async ({
  page,
}) => {
  const now = new Date();
  const services = [{ id: 4, name: 'Media library', slug: 'media-library' }];
  const attempts: Record<string, unknown>[] = [];
  let job: Record<string, unknown> | null = null;
  let failFetch = false;

  await page.route('**/api/v1/services', (route) => route.fulfill({ json: { data: [] } }));
  await page.route('**/api/v1/incidents', (route) => route.fulfill({ json: { data: [] } }));
  await page.route('**/api/v1/network/overview', (route) =>
    route.fulfill({ json: { data: { targets: [], telemetry: { icmp: 'unsupported' } } } }),
  );
  await page.route('**/api/v1/logical-services', (route) =>
    route.fulfill({ json: { data: services } }),
  );
  await page.route('**/api/v1/infrastructure/overview', (route) =>
    route.fulfill({
      json: {
        data: { host: null, containers: [], dockerAvailable: false, available: false, stale: true },
      },
    }),
  );
  await page.route('**/api/v1/topology', (route) =>
    route.fulfill({
      json: {
        data: {
          inventory: { status: 'missing', observedAt: null },
          services: [],
          dependencies: [],
        },
      },
    }),
  );
  await page.route('**/api/v1/backups', (route) => {
    if (failFetch)
      return route.fulfill({
        status: 503,
        json: { error: { message: 'Backup inventory unavailable.' } },
      });
    return route.fulfill({
      json: {
        data: {
          notifications: {
            configured: false,
            serverUrl: '',
            topicConfigured: false,
            authenticationConfigured: false,
          },
          notificationDelivery: { pending: 0, retrying: 0, unconfigured: 0, failed: 0 },
          jobs: job ? [job] : [],
        },
      },
    });
  });
  await page.route('**/api/v1/backup-jobs', async (route) => {
    if (route.request().method() === 'GET')
      return route.fulfill({ json: { data: job ? [job] : [] } });
    const input = route.request().postDataJSON();
    const createdAt = now.toISOString();
    job = {
      ...input,
      id: 1,
      sourceType: 'http_report',
      createdAt,
      updatedAt: createdAt,
      lastAttemptAt: null,
      lastSuccessAt: null,
      lastStatus: null,
      observedAt: null,
      status: 'unknown',
      logicalService: services[0],
      activeConditions: [],
      latestAttempt: null,
    };
    await route.fulfill({ status: 201, json: { data: job } });
  });
  await page.route('**/api/v1/backup-jobs/*/attempts', (route) =>
    route.fulfill({ json: { data: attempts } }),
  );
  await page.route('**/api/v1/backup-reports/*', async (route) => {
    expect(route.request().headers()['x-nexus-backup-token']).toBe('fake-e2e-token');
    const report = route.request().postDataJSON();
    const attempt = {
      id: attempts.length + 1,
      jobId: 1,
      attemptKey: report.attemptKey,
      status: report.status,
      startedAt: report.startedAt,
      completedAt: report.completedAt,
      durationSeconds: report.durationSeconds ?? null,
      sizeBytes: report.sizeBytes ?? null,
      summary: report.summary ?? null,
      observedAt: report.eventAt,
    };
    attempts.unshift(attempt);
    job = {
      ...job!,
      status: report.status,
      lastAttemptAt: report.startedAt,
      lastStatus: report.status,
      lastSuccessAt: report.status === 'success' ? report.completedAt : job!.lastSuccessAt,
      observedAt: report.eventAt,
      latestAttempt: attempt,
      activeConditions:
        report.status === 'failure' ? [{ kind: 'failure', openedAt: report.eventAt }] : [],
    };
    await route.fulfill({ status: 202, json: { data: { duplicate: false, jobId: 1 } } });
  });

  await page.goto('/backups');
  const backups = page.getByRole('region', { name: 'Backup visibility' });
  await expect(backups.getByText('No backup jobs are configured.', { exact: false })).toBeVisible();
  await expect(backups.getByText('ntfy: not configured')).toBeVisible();
  await backups.getByRole('button', { name: '+ Add backup job' }).click();
  await backups.getByLabel('Job name').fill('Media snapshot');
  await backups.getByLabel('Associated logical service').selectOption('4');
  await backups.getByLabel(/Expected interval/).fill('1440');
  await backups.getByLabel('Grace period (minutes)').fill('30');
  await backups.getByRole('button', { name: 'Save backup job' }).click();
  await expect(backups.getByRole('heading', { name: 'Media snapshot' })).toBeVisible();
  await expect(backups.getByText('Media library', { exact: true })).toBeVisible();

  const started = new Date(now.getTime() - 60_000).toISOString();
  const failedAt = new Date(now.getTime() - 30_000).toISOString();
  const failed = await page.evaluate(
    async (timestamps) => {
      const response = await fetch('/api/v1/backup-reports/media-snapshot', {
        method: 'POST',
        headers: {
          'content-type': 'application/json',
          'x-nexus-backup-token': 'fake-e2e-token',
        },
        body: JSON.stringify({
          eventId: 'test-failure-event-01',
          attemptKey: 'e2e-failure-attempt',
          status: 'failure',
          startedAt: timestamps.started,
          completedAt: timestamps.finished,
          eventAt: timestamps.finished,
          durationSeconds: 30,
          summary: 'Temporary test failure',
        }),
      });
      return response.status;
    },
    { started, finished: failedAt },
  );
  expect(failed).toBe(202);
  await page.reload();
  await expect(backups.getByText('failure', { exact: true }).first()).toBeVisible();
  await expect(backups.getByRole('cell', { name: 'Temporary test failure' })).toBeVisible();

  const successfulAt = new Date().toISOString();
  const successful = await page.evaluate(
    async (timestamps) => {
      const response = await fetch('/api/v1/backup-reports/media-snapshot', {
        method: 'POST',
        headers: {
          'content-type': 'application/json',
          'x-nexus-backup-token': 'fake-e2e-token',
        },
        body: JSON.stringify({
          eventId: 'test-success-event-02',
          attemptKey: 'e2e-success-attempt',
          status: 'success',
          startedAt: timestamps.started,
          completedAt: timestamps.finished,
          eventAt: timestamps.finished,
          durationSeconds: 20,
          sizeBytes: 4096,
        }),
      });
      return response.status;
    },
    { started: new Date(Date.now() - 20_000).toISOString(), finished: successfulAt },
  );
  expect(successful).toBe(202);
  await page.reload();
  await expect(backups.getByText('success', { exact: true }).first()).toBeVisible();
  await expect(backups.getByText('4.0 KiB')).toBeVisible();
  await expect(backups.getByText('None', { exact: true })).toBeVisible();

  job = {
    ...job!,
    status: 'overdue',
    activeConditions: [{ kind: 'overdue', openedAt: now.toISOString() }],
  };
  await page.reload();
  await expect(backups.getByText('overdue', { exact: true }).first()).toBeVisible();
  job = { ...job!, status: 'stale' };
  await page.reload();
  await expect(backups.getByText('stale', { exact: true }).first()).toBeVisible();
});

test('shows a backup API error with a retry action', async ({ page }) => {
  await page.route('**/api/v1/services', (route) => route.fulfill({ json: { data: [] } }));
  await page.route('**/api/v1/incidents', (route) => route.fulfill({ json: { data: [] } }));
  await page.route('**/api/v1/network/overview', (route) =>
    route.fulfill({ json: { data: { targets: [], telemetry: { icmp: 'unsupported' } } } }),
  );
  await page.route('**/api/v1/logical-services', (route) => route.fulfill({ json: { data: [] } }));
  await page.route('**/api/v1/infrastructure/overview', (route) =>
    route.fulfill({
      json: {
        data: { host: null, containers: [], dockerAvailable: false, available: false, stale: true },
      },
    }),
  );
  await page.route('**/api/v1/topology', (route) =>
    route.fulfill({
      json: {
        data: {
          inventory: { status: 'missing', observedAt: null },
          services: [],
          dependencies: [],
        },
      },
    }),
  );
  await page.route('**/api/v1/backups', (route) =>
    route.fulfill({
      status: 503,
      json: { error: { message: 'Backup API is unavailable.' } },
    }),
  );
  await page.goto('/backups');
  const backups = page.getByRole('region', { name: 'Backup visibility' });
  await expect(backups.getByRole('alert')).toContainText('Backup API is unavailable.');
  await expect(backups.getByRole('button', { name: 'Retry' })).toBeVisible();
});
