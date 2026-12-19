/** Fixed Compose presets, with no user input interpolated into their commands or images. */
export type DatabaseEngine = 'postgresql' | 'mongodb'

const engines = {
  postgresql: {
    image: 'postgres:17-bookworm@sha256:b05ed042e6779f57c6a9b67eb475035c254a7ac8b6dfb1280491aa5bd83da3b8',
    user: 'postgres',
    directory: '/var/lib/postgresql/data',
    data: 'pgdata',
    passwordEnv: 'POSTGRES_PASSWORD_FILE',
    environment: [
      'POSTGRES_USER: nexus_admin',
      'POSTGRES_DB: app',
      'POSTGRES_INITDB_ARGS: "--auth-local=scram-sha-256 --auth-host=scram-sha-256"',
      'POSTGRES_HOST_AUTH_METHOD: scram-sha-256',
      'PGDATA: /var/lib/postgresql/data/pgdata',
    ],
    command: 'postgres',
    health: ['CMD', 'pg_isready', '-h', '127.0.0.1', '-U', 'nexus_admin', '-d', 'app'],
  },
  mongodb: {
    image: 'mongo:8.0-noble@sha256:6fe1fa3359df93c70add59458a3b799dfb9bed3354909ce77d8026227986248e',
    user: 'mongodb',
    directory: '/data/db',
    data: 'mongodb',
    passwordEnv: 'MONGO_INITDB_ROOT_PASSWORD_FILE',
    environment: ['MONGO_INITDB_ROOT_USERNAME: nexus_admin'],
    command: 'mongod --auth --bind_ip_all --dbpath /data/db/mongodb',
    // The image's initialization server binds loopback only; don't report it healthy.
    health: ['CMD', 'mongosh', '--norc', '--quiet', '--host', 'db', '--eval', 'quit(db.adminCommand({ping: 1}).ok === 1 ? 0 : 1)'],
  },
} as const

export function isBrowserPreset(image: string): boolean {
  return image === engines.postgresql.image || image === engines.mongodb.image
}

export function databaseCompose(engine: DatabaseEngine): string {
  const c = engines[engine]
  const passwordFile = `${c.directory}/.nexus-admin-password`
  const database = `${c.directory}/${c.data}`
  const bootstrap = [
    'umask 077',
    `secret='${passwordFile}'`,
    `datadir='${database}'`,
    'if [ -L "$secret" ]; then echo "Refusing a symlink for the database credential" >&2; exit 1; fi',
    'if [ ! -e "$secret" ]; then',
    '  if [ -d "$datadir" ] && [ -n "$(ls -A "$datadir")" ]; then',
    '    echo "Credential file is missing for existing database data; restore both together" >&2',
    '    exit 1',
    '  fi',
    '  tmp="$(mktemp "$secret.XXXXXX")"',
    '  trap \'rm -f -- "$tmp"\' EXIT',
    '  od -An -v -N32 -tx1 /dev/urandom | tr -d "[:space:]" > "$tmp"',
    '  [ "$(wc -c < "$tmp")" -eq 64 ]',
    `  chown ${c.user}:${c.user} "$tmp"`,
    '  chmod 0400 "$tmp"',
    '  mv -f -- "$tmp" "$secret"',
    '  trap - EXIT',
    'fi',
    '[ -f "$secret" ] && [ "$(wc -c < "$secret")" -eq 64 ] || { echo "Invalid database credential file" >&2; exit 1; }',
    `mkdir -p "$datadir"`,
    `exec /usr/local/bin/docker-entrypoint.sh ${c.command}`,
  ]
  return [
    'services:',
    '  db:',
    `    image: ${c.image}`,
    '    restart: unless-stopped',
    '    networks: [private]',
    '    security_opt: [no-new-privileges:true]',
    '    volumes:',
    `      - data:${c.directory}`,
    ...(engine === 'mongodb' ? ['      - config:/data/configdb'] : []),
    '    environment:',
    ...[...c.environment, `${c.passwordEnv}: ${passwordFile}`].map(line => `      ${line}`),
    '    entrypoint:',
    '      - /bin/bash',
    '      - -euc',
    '      - |',
    // Compose interprets $, even inside a block scalar. Keep each literal for the container.
    ...bootstrap.map(line => `        ${line.replaceAll('$', () => '$$')}`),
    '    healthcheck:',
    `      test: ${JSON.stringify(c.health)}`,
    '      interval: 20s',
    '      timeout: 5s',
    '      retries: 5',
    '      start_period: 30s',
    'networks:',
    '  private:',
    '    internal: true',
    'volumes:',
    '  data:',
    ...(engine === 'mongodb' ? ['  config:'] : []),
    '',
  ].join('\n')
}
