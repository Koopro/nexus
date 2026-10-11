import { expect, test } from './fixtures.js';

test('renders the NEXUS operations dashboard', async ({ page }) => {
  await page.goto('/');
  await expect(page.getByRole('heading', { name: 'NEXUS' })).toBeVisible();
  await expect(page.getByText('Service inventory')).toBeVisible();
});
