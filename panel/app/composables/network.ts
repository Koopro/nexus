/** Types and labels for the network map (agent: GET /api/v1/network). */

export type DeviceKind =
  | 'router'
  | 'switch'
  | 'access_point'
  | 'nas'
  | 'server'
  | 'computer'
  | 'phone'
  | 'printer'
  | 'media'
  | 'iot'
  | 'camera'
  | 'virtual'
  | 'unknown'

export interface NetDevice {
  id: string
  ip: string
  mac: string | null
  vendor: string | null
  randomized_mac: boolean
  name: string | null
  hostname: string | null
  kind: DeviceKind
  model: string | null
  description: string | null
  services: string[]
  ports: number[]
  rtt_ms: number | null
  is_self: boolean
  is_gateway: boolean
  nexus: boolean
  snmp: boolean
  online: boolean
  first_seen: number
  last_seen: number
}

export interface NetLink {
  from: string
  to: string
  via: 'lldp' | 'fdb' | 'assumed'
  port: string | null
}

export interface NetworkMap {
  enabled: boolean
  scanning: boolean
  last_scan: number | null
  duration_ms: number | null
  error: string | null
  subnets: { interface: string; cidr: string }[]
  gateway: string | null
  devices: NetDevice[]
  links: NetLink[]
}

export const KIND_LABELS: Record<DeviceKind, string> = {
  router: 'Router',
  switch: 'Switch',
  access_point: 'Access point',
  nas: 'NAS',
  server: 'Server',
  computer: 'Computer',
  phone: 'Phone or tablet',
  printer: 'Printer',
  media: 'TV and media',
  iot: 'Smart home',
  camera: 'Camera',
  virtual: 'Virtual machine',
  unknown: 'Unknown device',
}

/** Infrastructure is drawn larger and listed first. */
export const INFRA_KINDS: DeviceKind[] = ['router', 'switch', 'access_point']

export const PORT_NAMES: Record<number, string> = {
  22: 'SSH',
  53: 'DNS',
  80: 'HTTP',
  139: 'NetBIOS',
  443: 'HTTPS',
  445: 'SMB',
  548: 'AFP',
  554: 'RTSP',
  631: 'IPP',
  1400: 'Sonos',
  1883: 'MQTT',
  3389: 'Remote Desktop',
  5000: 'DSM',
  5001: 'DSM (HTTPS)',
  5900: 'VNC',
  8006: 'Proxmox',
  8008: 'Cast',
  8009: 'Cast',
  8080: 'HTTP',
  8096: 'Jellyfin',
  8123: 'Home Assistant',
  8443: 'HTTPS',
  8790: 'Nexus',
  9100: 'Printing',
  32400: 'Plex',
  62078: 'Apple device',
}

/** Ports that serve a web UI worth linking to, best first. */
const WEB_PORTS: [number, string][] = [
  [443, 'https'],
  [80, 'http'],
  [5001, 'https'],
  [8006, 'https'],
  [8443, 'https'],
  [8123, 'http'],
  [8096, 'http'],
  [32400, 'http'],
  [8080, 'http'],
]

export function webUrl(d: NetDevice): string | null {
  const hit = WEB_PORTS.find(([p]) => d.ports.includes(p))
  if (!hit) return null
  const [port, proto] = hit
  const def = (proto === 'https' && port === 443) || (proto === 'http' && port === 80)
  return `${proto}://${d.ip}${def ? '' : `:${port}`}${port === 32400 ? '/web' : ''}`
}

export function deviceName(d: NetDevice): string {
  if (d.name) return d.name
  if (d.hostname) return d.hostname.replace(/\.(local|lan|fritz\.box|home)$/, '')
  if (d.is_gateway) return d.vendor ? `${d.vendor} router` : 'Router'
  if (d.vendor && !d.randomized_mac) return `${d.vendor} device`
  return d.ip
}

/** Sorts IPv4 strings numerically. */
export function ipKey(ip: string): number {
  return ip.split('.').reduce((a, o) => a * 256 + Number(o), 0)
}

/** New on the network within the last day, on a map that has been around longer than that. */
export function isNew(d: NetDevice, map: NetworkMap): boolean {
  if (d.is_self) return false
  const oldest = Math.min(...map.devices.map((x) => x.first_seen))
  return d.first_seen - oldest > 600 && Date.now() / 1000 - d.first_seen < 86400
}
