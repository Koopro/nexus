/**
 * Apps that can be installed without knowing Docker. Each becomes an ordinary compose stack, so
 * everything else in Nexus (updates, backups, logs, editing) works with it. Names and texts are
 * in i18n/locales/<lang>/apps.json. User input only ever ends up in quoted YAML strings or .env.
 */
export type AppField = 'folder' | 'login' | 'eula'

export interface CatalogApp {
  id: string
  name: string
  /** The port people know the app by; Nexus takes the next free one when it is in use. */
  port: number
  /** Asked before installing. */
  fields: AppField[]
  /** Suggested folder, created if it isn't there. */
  folder?: string
  /** GB of memory it needs to run well. */
  ram?: number
  /** Uses the machine's network directly, so its port can't change. */
  fixedPort?: true
  /** Not a web page: people connect with another program. */
  noWeb?: true
  build: (v: AppValues) => Record<string, unknown>
}

export interface AppValues {
  /** What to publish on: a port, or `address:port` to be reachable on that address only. */
  port: number | string
  folder: string
  user: string
  timezone: string
  german: boolean
  /** Names and addresses the app is opened with. */
  hosts: string[]
}

const always = 'unless-stopped'

export const APP_CATALOG: CatalogApp[] = [
  {
    id: 'jellyfin', name: 'Jellyfin', port: 8096, fields: ['folder'], folder: '/srv/media',
    build: (v) => ({
      services: { jellyfin: { image: 'jellyfin/jellyfin:latest', restart: always, ports: [`${v.port}:8096`], environment: { TZ: v.timezone }, volumes: ['config:/config', 'cache:/cache', `${v.folder}:/media`] } },
      volumes: { config: {}, cache: {} },
    }),
  },
  {
    id: 'immich', name: 'Immich', port: 2283, fields: ['folder'], folder: '/srv/photos', ram: 6,
    build: (v) => ({
      services: {
        'immich-server': {
          image: 'ghcr.io/immich-app/immich-server:release', restart: always, ports: [`${v.port}:2283`], depends_on: ['redis', 'database'],
          environment: { TZ: v.timezone, DB_USERNAME: 'postgres', DB_DATABASE_NAME: 'immich', DB_PASSWORD: '${DB_PASSWORD}' },
          volumes: [`${v.folder}:/data`, 'cache:/cache'],
        },
        'immich-machine-learning': { image: 'ghcr.io/immich-app/immich-machine-learning:release', restart: always, volumes: ['models:/cache'] },
        redis: { image: 'valkey/valkey:9', restart: always, healthcheck: { test: 'redis-cli ping | grep -q PONG || exit 1' } },
        database: {
          image: 'ghcr.io/immich-app/postgres:19-vectorchord1.5.0', restart: always, shm_size: '128mb',
          environment: { POSTGRES_USER: 'postgres', POSTGRES_DB: 'immich', POSTGRES_PASSWORD: '${DB_PASSWORD}', POSTGRES_INITDB_ARGS: '--data-checksums' },
          volumes: ['database:/var/lib/postgresql/data'],
        },
      },
      volumes: { cache: {}, models: {}, database: {} },
    }),
  },
  {
    id: 'nextcloud', name: 'Nextcloud', port: 8080, fields: ['login'], ram: 2,
    build: (v) => ({
      services: {
        nextcloud: {
          image: 'nextcloud:stable', restart: always, ports: [`${v.port}:80`], depends_on: { database: { condition: 'service_healthy' } },
          environment: {
            TZ: v.timezone, POSTGRES_HOST: 'database', POSTGRES_USER: 'nextcloud', POSTGRES_DB: 'nextcloud', POSTGRES_PASSWORD: '${DB_PASSWORD}',
            NEXTCLOUD_ADMIN_USER: v.user, NEXTCLOUD_ADMIN_PASSWORD: '${APP_PASSWORD}', // Also when Tailscale is set up later (see Remote access).
            NEXTCLOUD_TRUSTED_DOMAINS: [...v.hosts, '*.ts.net'].join(' '),
          },
          volumes: ['data:/var/www/html'],
        },
        database: {
          image: 'postgres:17-alpine', restart: always,
          environment: { POSTGRES_USER: 'nextcloud', POSTGRES_DB: 'nextcloud', POSTGRES_PASSWORD: '${DB_PASSWORD}' },
          volumes: ['database:/var/lib/postgresql/data'],
          healthcheck: { test: 'pg_isready -U nextcloud', interval: '5s', retries: 20 },
        },
      },
      volumes: { data: {}, database: {} },
    }),
  },
  {
    id: 'home-assistant', name: 'Home Assistant', port: 8123, fields: [], fixedPort: true, ram: 2,
    build: (v) => ({
      // Finds lamps and speakers on the network only when it is on that network itself.
      services: { homeassistant: { image: 'homeassistant/home-assistant:stable', restart: always, network_mode: 'host', environment: { TZ: v.timezone }, volumes: ['config:/config'] } },
      volumes: { config: {} },
    }),
  },
  {
    id: 'paperless-ngx', name: 'Paperless-ngx', port: 8000, fields: ['folder', 'login'], folder: '/srv/scans', ram: 2,
    build: (v) => ({
      services: {
        paperless: {
          image: 'paperlessngx/paperless-ngx:latest', restart: always, ports: [`${v.port}:8000`], depends_on: ['redis'],
          environment: {
            // Its default listens on IPv6 and fails on machines that have that switched off.
            PAPERLESS_BIND_ADDR: '0.0.0.0',
            PAPERLESS_REDIS: 'redis://redis:6379', PAPERLESS_TIME_ZONE: v.timezone, PAPERLESS_OCR_LANGUAGE: v.german ? 'deu+eng' : 'eng',
            PAPERLESS_ADMIN_USER: v.user, PAPERLESS_ADMIN_PASSWORD: '${APP_PASSWORD}', PAPERLESS_SECRET_KEY: '${SECRET_KEY}',
          },
          volumes: ['data:/usr/src/paperless/data', 'documents:/usr/src/paperless/media', `${v.folder}:/usr/src/paperless/consume`],
        },
        redis: { image: 'valkey/valkey:9-alpine', restart: always, volumes: ['redis:/data'] },
      },
      volumes: { data: {}, documents: {}, redis: {} },
    }),
  },
  {
    id: 'audiobookshelf', name: 'Audiobookshelf', port: 13378, fields: ['folder'], folder: '/srv/audiobooks',
    build: (v) => ({
      services: { audiobookshelf: { image: 'advplyr/audiobookshelf:latest', restart: always, ports: [`${v.port}:80`], environment: { TZ: v.timezone }, volumes: ['config:/config', 'metadata:/metadata', `${v.folder}:/audiobooks`] } },
      volumes: { config: {}, metadata: {} },
    }),
  },
  {
    id: 'navidrome', name: 'Navidrome', port: 4533, fields: ['folder'], folder: '/srv/music',
    build: (v) => ({
      services: { navidrome: { image: 'deluan/navidrome:latest', restart: always, ports: [`${v.port}:4533`], environment: { TZ: v.timezone }, volumes: ['data:/data', `${v.folder}:/music:ro`] } },
      volumes: { data: {} },
    }),
  },
  {
    id: 'freshrss', name: 'FreshRSS', port: 8082, fields: [],
    build: (v) => ({
      services: { freshrss: { image: 'freshrss/freshrss:latest', restart: always, ports: [`${v.port}:80`], environment: { TZ: v.timezone, CRON_MIN: '4,34' }, volumes: ['data:/var/www/FreshRSS/data', 'extensions:/var/www/FreshRSS/extensions'] } },
      volumes: { data: {}, extensions: {} },
    }),
  },
  {
    id: 'stirling-pdf', name: 'Stirling PDF', port: 8085, fields: [], ram: 2,
    build: (v) => ({
      // Nothing is kept between uses, so there is nothing to sign in to.
      services: { 'stirling-pdf': { image: 'stirlingtools/stirling-pdf:latest', restart: always, ports: [`${v.port}:8080`], environment: { SECURITY_ENABLELOGIN: 'false' }, volumes: ['config:/configs'] } },
      volumes: { config: {} },
    }),
  },
  {
    id: 'minecraft', name: 'Minecraft Server', port: 25565, fields: ['eula'], ram: 4, noWeb: true,
    build: (v) => ({
      services: { minecraft: { image: 'itzg/minecraft-server:latest', restart: always, ports: [`${v.port}:25565`], environment: { EULA: 'TRUE', MEMORY: '2G', TZ: v.timezone }, volumes: ['world:/data'] } },
      volumes: { world: {} },
    }),
  },
]

/** Small YAML writer for the objects above. Text is always quoted, so nothing in it is syntax. */
export function toYaml(value: unknown, indent = 0): string {
  const pad = '  '.repeat(indent)
  if (Array.isArray(value)) return value.map((v) => `${pad}- ${JSON.stringify(v)}\n`).join('')
  return Object.entries(value as Record<string, unknown>)
    .map(([k, v]) => {
      if (v === null || typeof v !== 'object') return `${pad}${k}: ${JSON.stringify(v)}\n`
      return Object.keys(v).length ? `${pad}${k}:\n${toYaml(v, indent + 1)}` : `${pad}${k}: {}\n`
    })
    .join('')
}

/** A full path without characters that mean something to compose. */
export const validFolder = (p: string) => /^\/[^:$"'\\\n\r\t]+$/.test(p) && !p.split('/').includes('..')
/** Goes into .env in single quotes. */
export const validAppPassword = (p: string) => p.length >= 10 && p.length <= 128 && !/['\\\n\r]/.test(p)
export const validAppUser = (u: string) => /^[A-Za-z0-9._-]{1,40}$/.test(u)

/** Readable and strong: no look-alike letters, about 80 bits. */
export function newAppPassword(groups = 4): string {
  const abc = 'abcdefghjkmnpqrstuvwxyz23456789'
  const out: string[] = []
  while (out.length < groups * 4) {
    // Bytes past the last full round would make some letters more likely.
    for (const b of crypto.getRandomValues(new Uint8Array(32))) if (b < 248 && out.length < groups * 4) out.push(abc[b % 31]!)
  }
  return out.join('').replace(/(.{4})(?=.)/g, '$1-')
}

/** The compose file and .env for an app. The caller has checked the values. */
export function appStack(app: CatalogApp, v: AppValues, password: string): { compose: string; env: string } {
  const compose = toYaml(app.build(v))
  const env: string[] = []
  if (compose.includes('${APP_PASSWORD}')) env.push(`APP_PASSWORD='${password}'`)
  for (const key of ['DB_PASSWORD', 'SECRET_KEY']) if (compose.includes(`\${${key}}`)) env.push(`${key}='${newAppPassword(8)}'`)
  return { compose, env: env.length ? `${env.join('\n')}\n` : '' }
}

/** What went wrong, for people who don't read Docker errors. */
export function installProblem(error: string): 'space' | 'limit' | 'port' | 'offline' | 'other' {
  if (/no space left/i.test(error)) return 'space'
  if (/toomanyrequests|rate limit/i.test(error)) return 'limit'
  if (/port is already allocated|address already in use/i.test(error)) return 'port'
  if (/no such host|timeout|timed out|unreachable|connection refused|temporary failure|dial tcp/i.test(error)) return 'offline'
  return 'other'
}
