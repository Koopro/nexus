import { spawnSync } from 'node:child_process';
import { expect, test, type Page } from '@playwright/test';

const password = process.env.NEXUS_ADMIN_PASSWORD!;
const reportToken = process.env.NEXUS_BACKUP_REPORT_TOKEN!;
const fixtureUrl = process.env.NEXUS_FIXTURE_URL!;
const stackUrl = process.env.NEXUS_STACK_URL!;
// On Windows a bare "bash" can resolve to WSL, which has no view of this checkout's tools.
const bash = process.platform === 'win32' ? 'C:\\Program Files\\Git\\bin\\bash.exe' : 'bash';
const fixture = (path: string) => fetch(`${fixtureUrl}${path}`).then((response) => response.json());

async function signIn(page: Page) {
  await page.goto('/');
  await page.getByLabel('Administrator password').fill(password);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.getByRole('heading', { name: 'Overview' })).toBeVisible();
}

const incidentRow = (page: Page, name: string | RegExp) =>
  page.getByRole('row').filter({ hasText: name });

test('rejects a wrong password and keeps the dashboard closed', async ({ page }) => {
  await page.goto('/');
  await page.getByLabel('Administrator password').fill('definitely-not-the-password');
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.getByText('Sign-in credentials are invalid')).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Overview' })).toHaveCount(0);
});

test('serves security headers and refuses unauthenticated API access', async ({ request }) => {
  const page = await request.get('/');
  expect(page.headers()['content-security-policy']).toContain("frame-ancestors 'none'");
  expect(page.headers()['x-content-type-options']).toBe('nosniff');
  expect(page.headers()['x-powered-by']).toBeUndefined();
  expect((await request.get('/api/v1/overview')).status()).toBe(401);
});

test('reaches an honest overview with monitoring reporting', async ({ page }) => {
  await signIn(page);
  for (const label of [
    'Incidents',
    'Services',
    'Topology',
    'Hosts & Docker',
    'Network',
    'Backups',
    'Notifications',
    'Settings',
  ])
    await expect(page.getByRole('link', { name: label, exact: true })).toBeVisible();
  // With only the collector connected, its current data is the whole monitored estate.
  await expect(page.locator('.health-banner')).toContainText('Operational', { timeout: 30_000 });
  await page.getByRole('link', { name: 'Settings', exact: true }).click();
  await expect(page.getByRole('row').filter({ hasText: 'Monitoring worker' })).toContainText('ok');
});

test('collects real procfs metrics and fake Docker inventory over the Unix socket', async ({
  page,
}) => {
  await signIn(page);
  await page.getByRole('link', { name: 'Hosts & Docker' }).click();
  await expect(page.getByRole('heading', { name: 'Docker inventory' })).toBeVisible({
    timeout: 60_000,
  });
  await expect(page.getByRole('row').filter({ hasText: 'nexus-e2e-app' })).toContainText('healthy');
  // Running without a healthcheck must not read as healthy.
  await expect(page.getByRole('row').filter({ hasText: 'nexus-e2e-plain' })).toContainText(
    'unknown',
  );
  await expect(page.getByText('Memory available')).toBeVisible();
});

test('service failure raises one incident, notifies, and recovers', async ({ page }) => {
  await fixture('/target?status=200');
  await signIn(page);
  await page.getByRole('link', { name: 'Services', exact: true }).click();
  await page.getByRole('button', { name: 'Add service' }).click();
  await page.getByLabel('Name').fill('E2E Prüfdienst 🔥');
  await page.getByLabel('Health URL').fill('http://fixtures:8080/health');
  await page.getByLabel('Check every (seconds)').fill('15');
  await page.getByLabel('Failures before an incident').fill('1');
  await page.getByRole('button', { name: 'Save service' }).click();
  const row = page.getByRole('row').filter({ hasText: 'Prüfdienst' });
  await expect(row).toContainText('healthy', { timeout: 60_000 });

  await fixture('/target?status=503');
  await page.getByRole('link', { name: 'Incidents', exact: true }).click();
  const incident = incidentRow(page, /Prüfdienst.*unavailable/);
  await expect(async () => {
    await page.reload();
    await expect(incident).toBeVisible({ timeout: 2_000 });
  }).toPass({ timeout: 90_000 });
  await expect(incident).toHaveCount(1);

  await incident.getByRole('button').click();
  await page.getByLabel('Note (optional)').fill('Investigating from the E2E journey');
  await page.getByRole('button', { name: 'Acknowledge' }).click();
  await expect(page.getByText('by administrator')).toBeVisible();

  await expect(async () => {
    const { notifications } = await fixture('/notifications');
    const titles = notifications.map((item: { body: { title: string } }) => item.body.title);
    expect(titles.join()).toContain('Prüfdienst 🔥');
  }).toPass({ timeout: 45_000 });
  const { notifications } = await fixture('/notifications');
  expect(notifications[0].authorization).toBe('Bearer e2e-only-fake-ntfy-token');
  expect(notifications[0].body.topic).toBe('e2e-topic');

  await fixture('/target?status=200');
  await expect(async () => {
    await page.reload();
    await expect(page.locator('.detail-panel').getByText(/Recovered$/)).toBeVisible({
      timeout: 2_000,
    });
  }).toPass({ timeout: 60_000 });

  await page.getByRole('link', { name: 'Notifications', exact: true }).click();
  await expect(page.getByRole('row').filter({ hasText: 'recovered' }).first()).toContainText(
    'sent',
    { timeout: 45_000 },
  );
});

test('topology maps a resource and an unhealthy container opens a service incident', async ({
  page,
}) => {
  await signIn(page);
  const api = page.request;
  const csrf = (await page.context().cookies()).find((item) => item.name === 'nexus_csrf')!.value;
  const headers = { 'x-nexus-csrf': csrf };
  const create = async (slug: string, name: string) =>
    (await (await api.post('/api/v1/logical-services', { headers, data: { slug, name } })).json())
      .data.id as number;
  const database = await create('e2e-database', 'E2E Database');
  const application = await create('e2e-application', 'E2E Application');
  const dependency = await api.post(`/api/v1/logical-services/${application}/dependencies`, {
    headers,
    data: { dependsOnServiceId: database },
  });
  expect(dependency.status()).toBe(201);
  await expect(async () => {
    const mapped = await api.post(`/api/v1/logical-services/${database}/resources`, {
      headers,
      data: { resourceKey: 'docker-compose:nexus-e2e:app' },
    });
    expect(mapped.status()).toBe(201);
  }).toPass({ timeout: 60_000 });
  const cycle = await api.post(`/api/v1/logical-services/${database}/dependencies`, {
    headers,
    data: { dependsOnServiceId: application },
  });
  expect(cycle.status()).toBe(409);

  await page.getByRole('link', { name: 'Topology', exact: true }).click();
  await expect(page.getByText('E2E Application').first()).toBeVisible();

  await fixture('/container?service=app&state=exited&health=');
  await page.getByRole('link', { name: 'Incidents', exact: true }).click();
  const incident = incidentRow(page, 'E2E Database unhealthy');
  try {
    await expect(async () => {
      await page.reload();
      await expect(incident).toBeVisible({ timeout: 5_000 });
    }).toPass({ timeout: 90_000 });
  } catch (error) {
    for (const url of ['/api/v1/topology', '/api/v1/incidents', '/api/v1/system/status'])
      console.log('State at failure', url, (await (await api.get(url)).text()).slice(0, 2500));
    throw error;
  }
  await incident.getByRole('button').click();
  await expect(page.locator('.detail-panel')).toContainText('E2E Application');
  await fixture('/container?service=app&state=running&health=healthy');
});

test('network target reports reachability and failure history', async ({ page }) => {
  await fixture('/target?status=200');
  await signIn(page);
  const csrf = (await page.context().cookies()).find((item) => item.name === 'nexus_csrf')!.value;
  const created = await page.request.post('/api/v1/network/targets', {
    headers: { 'x-nexus-csrf': csrf },
    data: {
      name: 'E2E TCP target',
      targetType: 'tcp_service',
      checkType: 'tcp',
      host: 'fixtures',
      port: 8080,
      intervalSeconds: 30,
      failureThreshold: 1,
    },
  });
  expect(created.status()).toBe(201);
  const blocked = await page.request.post('/api/v1/network/targets', {
    headers: { 'x-nexus-csrf': csrf },
    data: {
      name: 'Blocked',
      targetType: 'tcp_service',
      checkType: 'tcp',
      host: 'db',
      port: 5432,
    },
  });
  expect(blocked.status()).toBe(400);

  await page.getByRole('link', { name: 'Network', exact: true }).click();
  await expect(async () => {
    await page.reload();
    await expect(page.locator('#main').getByText('E2E TCP target').first()).toBeVisible({
      timeout: 2_000,
    });
    await expect(
      page
        .locator('#main')
        .getByText(/healthy/i)
        .first(),
    ).toBeVisible({
      timeout: 2_000,
    });
  }).toPass({ timeout: 60_000 });
});

test('backup reporter script drives failure, retry safety, and recovery', async ({ page }) => {
  await signIn(page);
  const csrf = (await page.context().cookies()).find((item) => item.name === 'nexus_csrf')!.value;
  const job = await page.request.post('/api/v1/backup-jobs', {
    headers: { 'x-nexus-csrf': csrf },
    data: { slug: 'e2e-backup', name: 'E2E Backup' },
  });
  expect(job.status()).toBe(201);

  const report = (attempt: string, status: string, started: string) =>
    spawnSync(bash, ['scripts/nexus-backup-report.sh', 'e2e-backup', attempt, status, started], {
      encoding: 'utf8',
      env: { ...process.env, NEXUS_URL: stackUrl, NEXUS_BACKUP_REPORT_TOKEN: reportToken },
    });
  const started = '2026-11-02T08:00:00Z';
  const first = report('run-1', 'failure', started);
  expect(first.status, `${first.stdout}${first.stderr}`).toBe(0);
  expect(report('run-1', 'failure', started).stdout).toContain('already recorded');

  await page.getByRole('link', { name: 'Incidents', exact: true }).click();
  const incident = incidentRow(page, 'E2E Backup backup failed');
  await expect(incident).toBeVisible();
  await expect(incident).toHaveCount(1);

  expect(report('run-2', 'running', '2026-11-02T09:00:00Z').status).toBe(0);
  await page.reload();
  await expect(incident).toBeVisible();

  expect(report('run-2', 'success', '2026-11-02T09:00:00Z').status).toBe(0);
  await page.reload();
  await expect(incident).toHaveCount(0);

  const wrongToken = spawnSync(
    bash,
    ['scripts/nexus-backup-report.sh', 'e2e-backup', 'run-3', 'success', started],
    {
      encoding: 'utf8',
      env: {
        ...process.env,
        NEXUS_URL: stackUrl,
        NEXUS_BACKUP_REPORT_TOKEN: 'wrong-token-with-at-least-thirty-two-bytes',
      },
    },
  );
  expect(wrongToken.status).not.toBe(0);
  expect(`${wrongToken.stdout}${wrongToken.stderr}`).not.toContain(reportToken);
});

test('signing out invalidates the session, and a dead session returns to sign-in', async ({
  page,
  context,
}) => {
  await signIn(page);
  const cookies = await context.cookies();
  await page.getByRole('button', { name: 'Sign out' }).click();
  await expect(page.getByLabel('Administrator password')).toBeVisible();

  // Replaying the revoked session must fail, and the dashboard must return to sign-in.
  await context.addCookies(cookies);
  await page.goto('/');
  await expect(page.getByLabel('Administrator password')).toBeVisible();
  expect(
    (
      await page.request.get('/api/v1/overview', {
        headers: { cookie: cookies.map((item) => `${item.name}=${item.value}`).join('; ') },
      })
    ).status(),
  ).toBe(401);
});
