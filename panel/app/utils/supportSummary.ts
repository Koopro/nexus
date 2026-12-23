const FEATURE_KEYS = ['docker', 'docker_manage', 'container_exec', 'database_browser', 'host_shell', 'power', 'services', 'backup', 'plugins'] as const
const ARCHITECTURES = new Set(['x86', 'x86_64', 'amd64', 'aarch64', 'arm64', 'arm', 'armv7', 'armv7l', 'riscv64', 'ppc64', 'ppc64le', 's390x'])
const NEXUS_VERSION = /^\d{1,4}\.\d{1,4}\.\d{1,4}(?:-(?:alpha|beta|rc)\.\d{1,4})?$/
const DOCKER_VERSION = /^\d{1,4}\.\d{1,4}\.\d{1,4}$/
const DOCKER_API_VERSION = /^\d{1,4}\.\d{1,4}$/

function own(obj: unknown, key: string): unknown {
  return obj && typeof obj === 'object' && Object.hasOwn(obj, key) ? (obj as Record<string, unknown>)[key] : undefined
}

function version(value: unknown, pattern: RegExp): string | null {
  return typeof value === 'string' && value.length < 24 && value === value.trim() && pattern.test(value) ? value : null
}

/** Deliberately projects a tiny whitelist. Never serializes input objects, even on errors. */
export function supportSummary(info: unknown, reachable: boolean): string {
  const settings = reachable ? own(info, 'features') : undefined
  const docker = reachable ? own(info, 'docker') : undefined
  const architecture = reachable ? own(info, 'arch') : undefined
  const discovery = reachable ? own(info, 'discovery') : undefined
  return JSON.stringify({
    format: 'nexus-diagnostic-summary-v1',
    connection: reachable ? 'reachable' : 'unavailable',
    nexus_version: version(reachable ? own(info, 'version') : undefined, NEXUS_VERSION),
    architecture: typeof architecture === 'string' && ARCHITECTURES.has(architecture) ? architecture : null,
    features: {
      ...Object.fromEntries(FEATURE_KEYS.map(key => {
        const value = own(settings, key)
        return [key, typeof value === 'boolean' ? value : null]
      })),
      discovery: typeof discovery === 'boolean' ? discovery : null,
    },
    docker: {
      status: docker && typeof docker === 'object' ? 'reported' : 'unknown',
      version: version(own(docker, 'version'), DOCKER_VERSION),
      api_version: version(own(docker, 'api_version'), DOCKER_API_VERSION),
    },
  }, null, 2) + '\n'
}
