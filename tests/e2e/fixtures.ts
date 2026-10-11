import { expect, test as base } from '@playwright/test';

export const test = base.extend({
  page: async ({ page }, use) => {
    await page.context().addCookies([
      {
        name: 'nexus_csrf',
        value: 'e2e-only-csrf-token',
        url: 'http://127.0.0.1:3000',
        sameSite: 'Strict',
      },
    ]);
    await page.route('**/api/v1/**', (route) =>
      route.fulfill({
        status: 503,
        json: {
          error: { code: 'TEST_UNMOCKED_ROUTE', message: 'No E2E route mock was configured.' },
        },
      }),
    );
    await page.route('**/api/v1/auth/session', (route) =>
      route.fulfill({ json: { data: { authenticated: true } } }),
    );
    await use(page);
  },
});

export { expect };
