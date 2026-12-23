/** Types and helpers for managing Docker on a node: jobs, stacks, images, volumes, networks. */

export interface Job {
  id: string
  kind: string
  title: string
  target: string
  state: 'running' | 'ok' | 'failed'
  started: number
  finished: number | null
  error: string | null
  result: Record<string, unknown> | null
  lines: string[]
  next: number
}

export interface PortSpec { host_ip: string; host: string; container: string; protocol: string }
export interface MountSpec { source: string; target: string; read_only: boolean }
export interface ContainerSpec {
  name: string
  image: string
  command: string
  env: string[]
  ports: PortSpec[]
  mounts: MountSpec[]
  restart: string
  network: string
  extra_networks: string[]
  labels: Record<string, string>
  memory_mb: number
  cpus: number
  privileged: boolean
  hostname: string
  user: string
}

export interface StackRow {
  name: string
  managed: boolean
  running: number
  total: number
  services: string[]
  config_files: string | null
  origin: 'nexus' | 'portainer' | null
  updated: number | null
  deployed: number | null
}

export interface StackDetail {
  name: string
  managed: boolean
  origin?: string | null
  config_files?: string | null
  compose: string | null
  env: string
  containers: { id: string; name: string; service: string; image: string; state: string; status: string }[]
  project_dir?: string | null
  adopted_from?: string | null
  deployed?: number | null
  git?: (GitSource & { edited: boolean }) | null
  job: string | null
}

/** A stack's compose file in a Git repository. */
export interface GitSource { url: string; branch: string; path: string; token: string; commit: string; hash: string }
export interface GitCompose { compose: string; env: string; path: string; commit: string; hash: string; relative: boolean; changed: boolean }

export interface ImageScanResult {
  time: number
  counts: Partial<Record<'critical' | 'high' | 'medium' | 'low' | 'unknown', number>>
  fixable: number
  outdated: boolean
  top: { severity: string; id: string; package: string; installed: string; fixed: string; title: string }[]
}

export interface ImageRow { id: string; tags: string[]; size: number; created: number; containers: string[]; dangling: boolean }
export interface UpdateStatus { image: string; update: boolean; error: string | null; checked: number; containers: string[] }
export interface VolumeRow { name: string; driver: string; mountpoint: string; created: string | null; containers: string[]; compose_project: string | null; size: number | null }
export interface NetworkRow {
  id: string
  name: string
  driver: string
  scope: string
  internal: boolean
  attachable: boolean
  subnets: string[]
  gateways: string[]
  containers: string[]
  compose_project: string | null
  builtin: boolean
}
export interface RegistryRow { id: string; name: string; server: string; username: string }
export interface DiskPart { count: number; active: number; size: number; reclaimable: number }
export interface DockerUsage { images: DiskPart; containers: DiskPart; volumes: DiskPart; build_cache: DiskPart; compose: { version: string } | null }

/** Whether the node lets the panel change Docker (features.docker_manage, on by default). */
export function useCanManage(node: MaybeRefOrGetter<string>) {
  const { info } = useNodeInfo(node)
  return computed(() => {
    const f = info.value?.features as (Record<string, boolean> | undefined)
    if (!f) return true
    return f.docker !== false && f.docker_manage !== false
  })
}

/**
 * Background tasks on a node. `start` posts to an endpoint that answers `{ job }` and opens the
 * job view; `onDone` runs once the job finishes, with the final job.
 */
export function useJobRunner(node: MaybeRefOrGetter<string>) {
  const job = ref<string | null>(null)
  const open = ref(false)
  const toast = useToast()
  let after: ((j: Job) => void) | undefined

  async function start(path: string, body: Record<string, unknown> = {}, onDone?: (j: Job) => void, method: 'POST' | 'DELETE' = 'POST') {
    try {
      const res = await api<{ job: string }>(nodePath(toValue(node), path), method === 'POST' ? { method, body } : { method })
      after = onDone
      job.value = res.job
      open.value = true
      return res.job
    } catch (e) {
      toast.add({ title: tr('docker.job.failed'), description: apiError(e), color: 'error' })
      return null
    }
  }
  /** Shows a job someone else started, e.g. one still running when the page opened. */
  function watchJob(id: string, onDone?: (j: Job) => void) {
    after = onDone
    job.value = id
    open.value = true
  }
  function finished(j: Job) {
    after?.(j)
    after = undefined
  }
  return { job, open, start, watchJob, finished }
}

/** Splits "KEY=value" lines into a list, dropping empty ones. */
export function splitLines(text: string): string[] {
  return text
    .split('\n')
    .map((l) => l.trim())
    .filter(Boolean)
}
