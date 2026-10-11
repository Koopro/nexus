import { expect, test } from '@playwright/test';

test('administrator can sign in through the authentication gate', async ({ page }) => {
  await page.route('**/api/v1/**', (route) =>
    route.fulfill({
      status: 503,
      json: {
        error: { code: 'TEST_UNMOCKED_ROUTE', message: 'No E2E route mock was configured.' },
      },
    }),
  );
  await page.route('**/api/v1/auth/session', (route) =>
    route.fulfill({ json: { data: { authenticated: false } } }),
  );
  await page.route('**/api/v1/auth/login', (route) =>
    route.fulfill({ json: { data: { authenticated: true } } }),
  );

  await page.goto('/');
  await page.getByLabel('Administrator password').fill('e2e-only-fake-password');
  await page.getByRole('button', { name: 'Sign in' }).click();

  await expect(page.getByRole('button', { name: 'Sign out' })).toBeVisible();
});
