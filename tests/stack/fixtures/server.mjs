// Stands in for every external system during real-stack verification:
//   :8080          a monitored HTTP and TCP target whose health can be switched
//   :8081          a mock ntfy server that records what it receives
//   :8082          test control
//   docker.sock    a Docker Engine API limited to what the collector reads
import { createServer } from 'node:http';
import { chmodSync, rmSync } from 'node:fs';

let targetStatus = 200;
const notifications = [];
const containers = [
  {
    id: 'a'.repeat(64),
    name: 'nexus-e2e-app',
    state: 'running',
    health: 'healthy',
    service: 'app',
  },
  { id: 'b'.repeat(64), name: 'nexus-e2e-plain', state: 'running', health: null, service: 'plain' },
];

createServer((request, response) => {
  response.writeHead(targetStatus);
  response.end();
}).listen(8080, '0.0.0.0');

createServer((request, response) => {
  let body = '';
  request.setEncoding('utf8');
  request.on('data', (chunk) => {
    body += chunk;
  });
  request.on('end', () => {
    notifications.push({
      authorization: request.headers.authorization ?? null,
      body: JSON.parse(body),
    });
    response.writeHead(200);
    response.end('{}');
  });
}).listen(8081, '0.0.0.0');

createServer((request, response) => {
  const url = new URL(request.url, 'http://fixtures');
  const reply = (body) => {
    response.writeHead(200, { 'content-type': 'application/json' });
    response.end(JSON.stringify(body));
  };
  if (url.pathname === '/ready') return reply({ ready: true });
  if (url.pathname === '/target') {
    targetStatus = Number(url.searchParams.get('status'));
    return reply({ targetStatus });
  }
  if (url.pathname === '/container') {
    const container = containers.find((item) => item.service === url.searchParams.get('service'));
    container.state = url.searchParams.get('state');
    container.health = url.searchParams.get('health');
    return reply({ container });
  }
  if (url.pathname === '/notifications') return reply({ notifications });
  response.writeHead(404);
  response.end();
}).listen(8082, '0.0.0.0');

const dockerSocket = '/shared/docker.sock';
rmSync(dockerSocket, { force: true });
createServer((request, response) => {
  const reply = (body) => {
    response.writeHead(200, { 'content-type': 'application/json' });
    response.end(JSON.stringify(body));
  };
  if (request.method !== 'GET') {
    response.writeHead(405);
    return response.end();
  }
  if (request.url === '/containers/json?all=1')
    return reply(
      containers.map((container) => ({
        Id: container.id,
        Names: [`/${container.name}`],
        Image: 'nexus-e2e:fixture',
        Labels: {
          'com.docker.compose.project': 'nexus-e2e',
          'com.docker.compose.service': container.service,
        },
        State: container.state,
        Status: container.state,
      })),
    );
  const match = /^\/containers\/([a-f0-9]{64})\/json$/.exec(request.url);
  const container = containers.find((item) => item.id === match?.[1]);
  if (!container) {
    response.writeHead(404);
    return response.end();
  }
  reply({
    RestartCount: 0,
    State: {
      StartedAt: new Date(Date.now() - 3_600_000).toISOString(),
      ...(container.health ? { Health: { Status: container.health } } : {}),
    },
  });
}).listen(dockerSocket, () => {
  chmodSync(dockerSocket, 0o666);
  // The collector creates its own socket here under the unprivileged node user.
  chmodSync('/shared', 0o777);
});
