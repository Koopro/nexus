import { expect, test } from './fixtures.js';

test('creates services, maps a mocked resource, edits dependencies, and inspects the topology', async ({
  page,
}) => {
  const now = new Date().toISOString();
  const container = {
    containerId: 'f'.repeat(64),
    resourceKey: 'docker-compose:test-project:web',
    name: 'test-web',
    image: 'test/web:fixture',
    state: 'running',
    health: 'healthy',
    restartCount: 0,
    startedAt: now,
    status: 'Up',
    firstSeenAt: now,
    observedAt: now,
  };
  let nextServiceId = 1;
  let nextMappingId = 1;
  let nextDependencyId = 1;
  const services: Record<string, unknown>[] = [];
  const mappings: Record<string, unknown>[] = [];
  const dependencies: Record<string, unknown>[] = [];

  await page.route('**/api/v1/services', (route) => route.fulfill({ json: { data: [] } }));
  await page.route('**/api/v1/incidents', (route) => route.fulfill({ json: { data: [] } }));
  await page.route('**/api/v1/infrastructure/overview', (route) =>
    route.fulfill({
      json: {
        data: {
          host: {
            id: 1,
            cpuPercent: 5,
            dockerAvailable: true,
            memoryTotalBytes: 1000,
            memoryAvailableBytes: 500,
            diskTotalBytes: 1000,
            diskAvailableBytes: 500,
            uptimeSeconds: 10,
            networkRxBytes: 0,
            networkTxBytes: 0,
            observedAt: now,
          },
          containers: [container],
          dockerAvailable: true,
          available: true,
          stale: false,
        },
      },
    }),
  );
  await page.route('**/api/v1/topology', (route) =>
    route.fulfill({
      json: {
        data: {
          inventory: { status: 'available', observedAt: now },
          services: services.map((service) => {
            const serviceMappings = mappings.filter(
              (mapping) => mapping.logicalServiceId === service.id,
            );
            return {
              ...service,
              status: serviceMappings.length ? 'healthy' : 'unknown',
              resources: serviceMappings.map((mapping) => ({
                id: mapping.id,
                resourceKey: mapping.resourceKey,
                description: mapping.description,
                observationStatus: 'observed',
                containers: [container],
              })),
              dependencies: dependencies
                .filter((dependency) => dependency.sourceServiceId === service.id)
                .map((dependency) => ({
                  id: dependency.id,
                  dependsOnServiceId: dependency.targetServiceId,
                  type: dependency.type,
                  description: dependency.description,
                })),
            };
          }),
          dependencies: dependencies.map((dependency) => ({
            id: dependency.id,
            sourceServiceId: dependency.sourceServiceId,
            targetServiceId: dependency.targetServiceId,
            type: dependency.type,
            description: dependency.description,
          })),
        },
      },
    }),
  );
  await page.route('**/api/v1/logical-services', async (route) => {
    if (route.request().method() !== 'POST') return route.fulfill({ json: { data: services } });
    const body = route.request().postDataJSON();
    const service = { ...body, id: nextServiceId++, createdAt: now, updatedAt: now };
    services.push(service);
    await route.fulfill({ status: 201, json: { data: service } });
  });
  await page.route('**/api/v1/logical-services/*/resources', async (route) => {
    const serviceId = Number(
      route
        .request()
        .url()
        .match(/logical-services\/(\d+)/)?.[1],
    );
    const body = route.request().postDataJSON();
    const mapping = {
      id: nextMappingId++,
      logicalServiceId: serviceId,
      resourceType: 'docker_container',
      resourceKey: body.resourceKey,
      description: body.description,
    };
    mappings.push(mapping);
    await route.fulfill({ status: 201, json: { data: mapping } });
  });
  await page.route('**/api/v1/logical-services/*/dependencies', async (route) => {
    const sourceServiceId = Number(
      route
        .request()
        .url()
        .match(/logical-services\/(\d+)/)?.[1],
    );
    const body = route.request().postDataJSON();
    const dependency = {
      id: nextDependencyId++,
      sourceServiceId,
      targetServiceId: body.dependsOnServiceId,
      type: body.type,
      description: body.description,
    };
    dependencies.push(dependency);
    await route.fulfill({ status: 201, json: { data: dependency } });
  });
  await page.route('**/api/v1/logical-services/*/dependencies/*', async (route) => {
    const dependencyId = Number(route.request().url().split('/').at(-1));
    if (route.request().method() === 'PATCH') {
      const body = route.request().postDataJSON();
      const dependency = dependencies.find((item) => item.id === dependencyId)!;
      dependency.targetServiceId = body.dependsOnServiceId;
      return route.fulfill({ json: { data: dependency } });
    }
    const index = dependencies.findIndex((item) => item.id === dependencyId);
    if (index >= 0) dependencies.splice(index, 1);
    await route.fulfill({ json: { data: { deleted: true } } });
  });
  await page.route('**/api/v1/logical-services/*/resources/*', async (route) => {
    const mappingId = Number(route.request().url().split('/').at(-1));
    const index = mappings.findIndex((item) => item.id === mappingId);
    if (index >= 0) mappings.splice(index, 1);
    await route.fulfill({ json: { data: { deleted: true } } });
  });

  await page.goto('/topology');
  await page.getByRole('button', { name: '+ Add logical service' }).click();
  await page.getByLabel('Display name').fill('Web application');
  await page.getByRole('button', { name: 'Save service' }).click();
  await expect(page.getByRole('heading', { name: 'Web application' })).toBeVisible();

  await page.getByRole('button', { name: '+ Add logical service' }).click();
  await page.getByLabel('Display name').fill('Database service');
  await page.getByRole('button', { name: 'Save service' }).click();
  await expect(page.getByRole('heading', { name: 'Database service' })).toBeVisible();

  await page.getByRole('button', { name: '+ Add logical service' }).click();
  await page.getByLabel('Display name').fill('Alternate dependency');
  await page.getByRole('button', { name: 'Save service' }).click();
  await expect(page.getByRole('heading', { name: 'Alternate dependency' })).toBeVisible();

  await page.getByRole('button', { name: /Web application, status/ }).click();
  await page.getByLabel('Observed Docker resource').selectOption(container.resourceKey);
  await page.getByRole('button', { name: 'Map resource' }).click();
  await expect(page.getByText(container.resourceKey, { exact: true })).toBeVisible();

  await page.getByLabel('This service depends on').selectOption('2');
  await page.getByRole('button', { name: 'Add dependency' }).click();
  await expect(page.getByText('Database service', { exact: false }).first()).toBeVisible();

  await expect(
    page.getByRole('complementary').getByText('test-web', { exact: true }),
  ).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Configured dependencies' })).toBeVisible();

  await page.getByLabel('Change dependency target for Web application').selectOption('3');
  await expect.poll(() => dependencies[0]?.targetServiceId).toBe(3);

  page.once('dialog', (dialog) => dialog.accept());
  await page.getByRole('button', { name: 'Remove resource mapping' }).click();
  await expect.poll(() => mappings.length).toBe(0);

  page.once('dialog', (dialog) => dialog.accept());
  await page.getByRole('button', { name: 'Remove dependency' }).click();
  await expect.poll(() => dependencies.length).toBe(0);
  await expect(page.getByText('No dependencies configured.')).toBeVisible();
});

test('shows empty, unavailable-inventory, and topology-error states', async ({ page }) => {
  let failTopology = true;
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
    failTopology
      ? route.fulfill({
          status: 503,
          json: { error: { code: 'NOT_READY', message: 'Topology endpoint unavailable.' } },
        })
      : route.fulfill({
          json: {
            data: {
              inventory: { status: 'unavailable', observedAt: null },
              services: [],
              dependencies: [],
            },
          },
        }),
  );

  await page.goto('/topology');
  const topology = page.getByRole('region', { name: 'Service topology' });
  await expect(topology.getByRole('alert')).toContainText('Topology endpoint unavailable.');
  failTopology = false;
  await topology.getByRole('button', { name: 'Retry' }).click();
  await expect(
    topology.getByText('No logical services are configured.', { exact: false }),
  ).toBeVisible();
  await expect(topology.getByText('unavailable', { exact: true })).toBeVisible();
});
