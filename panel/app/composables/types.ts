export interface NodeEntry {
  id: string
  name: string
  url: string | null
  local: boolean
}

export interface Features {
  docker: boolean
  container_exec: boolean
  host_shell: boolean
  power: boolean
  homeassistant?: boolean
}

export interface NodeInfo {
  name: string
  version: string
  hostname: string
  os: string
  arch: string
  features: Features
  docker: { version: string; api_version: string } | null
}

export interface Snapshot {
  timestamp: number
  hostname: string
  os: string
  kernel: string
  arch: string
  uptime_secs: number
  load: [number, number, number]
  cpu: { brand: string; cores: number; usage: number; per_core: number[] }
  memory: { total: number; used: number; available: number; swap_total: number; swap_used: number }
  disks: { name: string; mount: string; fs: string; total: number; available: number; removable: boolean }[]
  networks: { interface: string; rx_rate: number; tx_rate: number; rx_total: number; tx_total: number }[]
  temperatures: { label: string; celsius: number }[]
}

export interface HistoryPoint {
  t: number
  cpu: number
  mem: number
  rx: number
  tx: number
}

export interface Container {
  id: string
  name: string
  image: string
  state: string
  status: string
  created: number
  ports: string[]
  compose_project: string | null
  compose_service: string | null
}

export interface ContainerStats {
  cpu_percent: number
  memory_used: number
  memory_limit: number
  net_rx: number
  net_tx: number
  pids: number
}
