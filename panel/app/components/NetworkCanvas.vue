<script setup lang="ts">
/**
 * Interactive network map on a canvas: the internet, the router, switches and every device,
 * laid out as a radial tree. Drag to pan, scroll or pinch to zoom, drag a device to move it
 * (its place is remembered), click to select.
 */
import type { NetDevice, NetLink } from '~/composables/network'
import { INFRA_KINDS, deviceName } from '~/composables/network'
import { NET_ICON_BODIES } from '~/utils/netIcons'

const props = defineProps<{
  devices: NetDevice[]
  links: NetLink[]
  gateway: string | null
  selected: string | null
  /** Key for remembering dragged positions, e.g. the machine id. */
  storageKey: string
}>()
const emit = defineEmits<{ select: [id: string | null] }>()

const INTERNET = '__internet'
const LAN = '__lan'
/** Horizontal room per device and vertical distance between tree levels and grid rows. */
const CELL = 118
const LEVEL = 130
const ROW = 104
const GAP = 36

interface MapNode {
  id: string
  x: number
  y: number
  r: number
  kind: string
  label: string
  sub: string
  online: boolean
  self: boolean
  nexus: boolean
  virtual: boolean
  parent: MapNode | null
  children: MapNode[]
}
interface MapEdge {
  a: MapNode
  b: MapNode
  via: NetLink['via'] | 'uplink'
  port: string | null
  /** Orthogonal route from the layout. Null once either end was moved by hand: then an elbow is drawn. */
  points: [number, number][] | null
}

const wrap = useTemplateRef<HTMLDivElement>('wrap')
const canvas = useTemplateRef<HTMLCanvasElement>('canvas')
const colorMode = useColorMode()

let nodes: MapNode[] = []
let edges: MapEdge[] = []
const view = { x: 0, y: 0, k: 1 }
let size = { w: 800, h: 500 }
let hover: MapNode | null = null
let fitted = false
const posKey = computed(() => `nexus-netmap:${props.storageKey}`)

/** Hand-made moves, stored as offsets per dragged device; a move carries the device's whole branch. */
function savedOffsets(): Record<string, [number, number]> {
  try {
    const v = JSON.parse(localStorage.getItem(posKey.value) ?? '{}')
    return v && typeof v === 'object' && !Array.isArray(v) ? v : {}
  } catch {
    return {}
  }
}
function saveOffset(id: string, dx: number, dy: number) {
  const all = savedOffsets()
  const [ox, oy] = all[id] ?? [0, 0]
  all[id] = [Math.round(ox + dx), Math.round(oy + dy)]
  localStorage.setItem(posKey.value, JSON.stringify(all))
}

// ------------------------------------------------------------------------------------------
// Layout: a top-down tree. Devices with their own children (switches, access points) get a
// column each; plain devices under one parent are packed into a grid so a router with thirty
// clients stays compact. Lines run at right angles along shared "bus" lines.

function build() {
  const byId = new Map<string, MapNode>()
  const mk = (id: string, kind: string, label: string, sub: string, extra: Partial<MapNode> = {}): MapNode => ({
    id,
    x: 0,
    y: 0,
    r: INFRA_KINDS.includes(kind as never) || kind === 'internet' ? 25 : 20,
    kind,
    label,
    sub,
    online: true,
    self: false,
    nexus: false,
    virtual: false,
    parent: null,
    children: [],
    ...extra,
  })
  for (const d of props.devices) {
    byId.set(d.id, mk(d.id, d.kind, deviceName(d), d.ip, { online: d.online, self: d.is_self, nexus: d.nexus && !d.is_self }))
  }

  const parentId = new Map<string, string>()
  const linkOf = new Map<string, NetLink>()
  for (const l of props.links) {
    if (byId.has(l.from) && byId.has(l.to) && l.from !== l.to) {
      parentId.set(l.to, l.from)
      linkOf.set(l.to, l)
    }
  }
  let root: MapNode
  if (props.gateway && byId.has(props.gateway)) {
    root = mk(INTERNET, 'internet', 'Internet', '', { virtual: true })
    parentId.set(props.gateway, INTERNET)
  } else {
    root = mk(LAN, 'switch', 'Local network', '', { virtual: true })
  }
  byId.set(root.id, root)
  for (const n of byId.values()) {
    if (n === root) continue
    // Guard against loops in the data: walk up and fall back to the root if we come back around.
    let p = parentId.get(n.id)
    const seen = new Set([n.id])
    for (let cur = p; cur && cur !== root.id; cur = parentId.get(cur)) {
      if (seen.has(cur)) {
        p = undefined
        break
      }
      seen.add(cur)
    }
    n.parent = byId.get(p ?? root.id) ?? root
    n.parent.children.push(n)
  }
  const order = (n: MapNode) => `${n.children.length ? 0 : 1}${INFRA_KINDS.includes(n.kind as never) ? 0 : 1}${n.kind}${n.label.toLowerCase()}`
  for (const n of byId.values()) n.children.sort((a, b) => order(a).localeCompare(order(b)))

  const routes = new Map<string, [number, number][]>()
  const widths = new Map<MapNode, number>()
  const gridCols = (leaves: number) => (leaves <= 3 ? leaves : Math.min(6, Math.ceil(Math.sqrt(leaves * 1.3))))
  const width = (n: MapNode): number => {
    const branches = n.children.filter((c) => c.children.length)
    const leaves = n.children.length - branches.length
    const parts = branches.map(width)
    if (leaves) parts.push(gridCols(leaves) * CELL)
    const w = Math.max(CELL, parts.reduce((a, b) => a + b, 0) + GAP * Math.max(0, parts.length - 1))
    widths.set(n, w)
    return w
  }
  width(root)

  const place = (n: MapNode, left: number, y: number) => {
    const w = widths.get(n)!
    n.y = y
    const branches = n.children.filter((c) => c.children.length)
    const leaves = n.children.filter((c) => !c.children.length)
    const cols = gridCols(leaves.length)
    const used = branches.reduce((a, b) => a + widths.get(b)!, 0) + (leaves.length ? cols * CELL : 0) + GAP * Math.max(0, branches.length + (leaves.length ? 1 : 0) - 1)
    let cursor = left + (w - used) / 2
    const childY = y + LEVEL
    const bus0 = y + LEVEL / 2
    for (const b of branches) {
      place(b, cursor, childY)
      cursor += widths.get(b)! + GAP
    }
    const gridLeft = cursor
    leaves.forEach((c, i) => {
      const row = Math.floor(i / cols)
      c.x = gridLeft + CELL / 2 + (i % cols) * CELL
      c.y = childY + row * ROW
    })
    // A lone child sits straight under its parent.
    n.x = n.children.length === 1 ? n.children[0]!.x : left + w / 2
    if (n.children.length === 1 && !n.children[0]!.children.length) n.children[0]!.x = n.x
    for (const c of branches) routes.set(c.id, [[n.x, n.y], [n.x, bus0], [c.x, bus0], [c.x, c.y]])
    const trunk = gridLeft + 6
    leaves.forEach((c, i) => {
      const row = Math.floor(i / cols)
      if (row === 0) routes.set(c.id, [[n.x, n.y], [n.x, bus0], [c.x, bus0], [c.x, c.y]])
      else {
        // Later grid rows hang off a trunk at the grid's left edge, between the rows' labels.
        const bus = c.y - ROW * 0.36
        routes.set(c.id, [[n.x, n.y], [n.x, bus0], [trunk, bus0], [trunk, bus], [c.x, bus], [c.x, c.y]])
      }
    })
  }
  place(root, 0, 0)

  nodes = [...byId.values()]
  edges = nodes
    .filter((n) => n.parent)
    .map((n) => ({
      a: n.parent!,
      b: n,
      via: n.parent === root && root.id === INTERNET ? ('uplink' as const) : (linkOf.get(n.id)?.via ?? 'assumed'),
      port: linkOf.get(n.id)?.port ?? null,
      points: routes.get(n.id) ?? null,
    }))

  // Re-apply the user's moves, parents before children.
  const saved = savedOffsets()
  const depth = (n: MapNode): number => (n.parent ? 1 + depth(n.parent) : 0)
  for (const n of [...nodes].sort((a, b) => depth(a) - depth(b))) {
    const off = saved[n.id]
    if (off) moveBranch(n, off[0], off[1])
  }
}

function branchOf(n: MapNode): Set<MapNode> {
  const out = new Set<MapNode>()
  const walk = (m: MapNode) => {
    out.add(m)
    m.children.forEach(walk)
  }
  walk(n)
  return out
}

/** Moves a device and everything behind it; lines inside the branch keep their shape. */
function moveBranch(n: MapNode, dx: number, dy: number) {
  const set = branchOf(n)
  for (const m of set) {
    m.x += dx
    m.y += dy
  }
  for (const e of edges) {
    if (set.has(e.a) && set.has(e.b)) e.points = e.points?.map(([x, y]) => [x + dx, y + dy]) ?? null
    else if (set.has(e.b)) e.points = null
  }
}

function fit() {
  if (!nodes.length) return
  const xs = nodes.map((n) => n.x)
  const ys = nodes.map((n) => n.y)
  const pad = 80
  const minX = Math.min(...xs) - pad
  const maxX = Math.max(...xs) + pad
  const minY = Math.min(...ys) - pad
  const maxY = Math.max(...ys) + pad + 30
  const k = Math.min(1.3, Math.min(size.w / (maxX - minX), (size.h - 50) / (maxY - minY)))
  view.k = k
  view.x = size.w / 2 - ((minX + maxX) / 2) * k
  view.y = (size.h - 50) / 2 - ((minY + maxY) / 2) * k
  draw()
}

// ------------------------------------------------------------------------------------------
// Drawing

const icons = new Map<string, HTMLImageElement>()
function icon(kind: string, color: string): HTMLImageElement | null {
  const key = `${kind}|${color}`
  let img = icons.get(key)
  if (!img) {
    const body = (NET_ICON_BODIES[kind] ?? NET_ICON_BODIES.unknown!).replaceAll('currentColor', color)
    img = new Image()
    img.onload = () => draw()
    img.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(
      `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="48" height="48">${body}</svg>`,
    )}`
    icons.set(key, img)
  }
  return img.complete && img.naturalWidth ? img : null
}

function palette() {
  const dark = colorMode.value === 'dark'
  return dark
    ? { bg: '#18181b', ring: '#3f3f46', text: '#e4e4e7', muted: '#a1a1aa', line: '#52525b', faint: '#3f3f46', icon: '#e4e4e7', accent: '#34d399', error: '#f87171', chip: '#27272a' }
    : { bg: '#ffffff', ring: '#d4d4d8', text: '#18181b', muted: '#71717a', line: '#a1a1aa', faint: '#d4d4d8', icon: '#3f3f46', accent: '#059669', error: '#dc2626', chip: '#f4f4f5' }
}

let frame = 0
function draw() {
  cancelAnimationFrame(frame)
  frame = requestAnimationFrame(paint)
}

function paint() {
  const c = canvas.value
  if (!c) return
  const ctx = c.getContext('2d')!
  const dpr = window.devicePixelRatio || 1
  const p = palette()
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0)
  ctx.clearRect(0, 0, size.w, size.h)
  ctx.setTransform(dpr * view.k, 0, 0, dpr * view.k, dpr * view.x, dpr * view.y)

  const sel = props.selected
  const near = new Set<string>()
  if (sel) for (const e of edges) if (e.a.id === sel || e.b.id === sel) near.add(e.a.id).add(e.b.id)

  for (const e of edges) {
    const lit = sel && (e.a.id === sel || e.b.id === sel)
    const mid = (e.a.y + e.b.y) / 2
    const pts = e.points ?? [[e.a.x, e.a.y], [e.a.x, mid], [e.b.x, mid], [e.b.x, e.b.y]]
    ctx.beginPath()
    pts.forEach(([x, y], i) => (i ? ctx.lineTo(x, y) : ctx.moveTo(x, y)))
    ctx.lineJoin = 'round'
    ctx.setLineDash(e.via === 'assumed' ? [5, 5] : [])
    ctx.lineWidth = (lit ? 2.2 : e.via === 'assumed' ? 1.2 : 1.8) / Math.sqrt(view.k)
    ctx.strokeStyle = lit ? p.accent : !e.b.online ? p.faint : p.line
    ctx.globalAlpha = sel && !lit ? 0.45 : 1
    ctx.stroke()
    if (e.port && view.k > 0.7) {
      // On the last stretch of the line, just above the device.
      const [px, py] = pts[pts.length - 2]!
      const x = px === e.b.x ? e.b.x : (px + e.b.x) / 2
      const y = px === e.b.x ? e.b.y - e.b.r - 13 : py
      ctx.font = '500 9px "Geist Variable", sans-serif'
      const w = ctx.measureText(e.port).width + 8
      ctx.setLineDash([])
      ctx.fillStyle = p.chip
      ctx.beginPath()
      ctx.roundRect(x - w / 2, y - 7, w, 14, 4)
      ctx.fill()
      ctx.fillStyle = p.muted
      ctx.textAlign = 'center'
      ctx.textBaseline = 'middle'
      ctx.fillText(e.port, x, y + 0.5)
    }
  }
  ctx.setLineDash([])
  ctx.globalAlpha = 1

  for (const n of nodes) {
    const isSel = n.id === sel
    ctx.globalAlpha = (n.online ? 1 : 0.45) * (sel && !isSel && !near.has(n.id) ? 0.55 : 1)
    if (isSel || n === hover) {
      ctx.beginPath()
      ctx.arc(n.x, n.y, n.r + 5, 0, Math.PI * 2)
      ctx.fillStyle = isSel ? `${p.accent}33` : `${p.line}22`
      ctx.fill()
    }
    ctx.beginPath()
    ctx.arc(n.x, n.y, n.r, 0, Math.PI * 2)
    ctx.fillStyle = p.bg
    ctx.fill()
    ctx.lineWidth = isSel || n.self ? 2 : 1.25
    ctx.strokeStyle = isSel || n.self ? p.accent : p.ring
    if (n.virtual) ctx.setLineDash([3, 3])
    ctx.stroke()
    ctx.setLineDash([])
    const img = icon(n.kind, n.self ? p.accent : p.icon)
    const s = n.r * 0.95
    if (img) ctx.drawImage(img, n.x - s / 2, n.y - s / 2, s, s)

    // Status marks: offline in red, other Nexus machines in green.
    const mark = !n.online ? p.error : n.nexus ? p.accent : null
    if (mark) {
      const mx = n.x + n.r * 0.72
      const my = n.y - n.r * 0.72
      ctx.beginPath()
      ctx.arc(mx, my, 4.5, 0, Math.PI * 2)
      ctx.fillStyle = mark
      ctx.fill()
      ctx.lineWidth = 2
      ctx.strokeStyle = p.bg
      ctx.stroke()
    }

    if (view.k > 0.45 || isSel || n === hover || n.r > 20) {
      ctx.textAlign = 'center'
      ctx.textBaseline = 'top'
      ctx.font = `${isSel ? 600 : 500} 12px "Geist Variable", sans-serif`
      const label = n.label.length > 24 ? `${n.label.slice(0, 23)}…` : n.label
      ctx.lineWidth = 4
      ctx.strokeStyle = p.bg
      ctx.strokeText(label, n.x, n.y + n.r + 6)
      ctx.fillStyle = p.text
      ctx.fillText(label, n.x, n.y + n.r + 6)
      if (n.sub && (view.k > 0.8 || isSel || n === hover)) {
        ctx.font = '400 10px "Geist Mono Variable", monospace'
        ctx.strokeText(n.sub, n.x, n.y + n.r + 21)
        ctx.fillStyle = p.muted
        ctx.fillText(n.sub, n.x, n.y + n.r + 21)
      }
    }
  }
  ctx.globalAlpha = 1
}

// ------------------------------------------------------------------------------------------
// Interaction

const toWorld = (sx: number, sy: number) => ({ x: (sx - view.x) / view.k, y: (sy - view.y) / view.k })
function hit(sx: number, sy: number): MapNode | null {
  const { x, y } = toWorld(sx, sy)
  for (let i = nodes.length - 1; i >= 0; i--) {
    const n = nodes[i]!
    if (Math.hypot(n.x - x, n.y - y) <= n.r + 4) return n
  }
  return null
}

const pointers = new Map<number, { x: number; y: number }>()
let drag: { node: MapNode | null; sx: number; sy: number; ox: number; oy: number; moved: boolean; dx: number; dy: number } | null = null
let pinch: { d: number; k: number } | null = null
const grabbing = ref(false)
const pointing = ref(false)

function local(e: PointerEvent | WheelEvent) {
  const r = canvas.value!.getBoundingClientRect()
  return { x: e.clientX - r.left, y: e.clientY - r.top }
}

function onDown(e: PointerEvent) {
  canvas.value!.setPointerCapture(e.pointerId)
  const pt = local(e)
  pointers.set(e.pointerId, pt)
  if (pointers.size === 2) {
    const [a, b] = [...pointers.values()] as [{ x: number; y: number }, { x: number; y: number }]
    pinch = { d: Math.hypot(a.x - b.x, a.y - b.y), k: view.k }
    drag = null
    return
  }
  const n = hit(pt.x, pt.y)
  drag = { node: n, sx: pt.x, sy: pt.y, ox: view.x, oy: view.y, moved: false, dx: 0, dy: 0 }
  grabbing.value = true
}

function onMove(e: PointerEvent) {
  const pt = local(e)
  if (pointers.has(e.pointerId)) pointers.set(e.pointerId, pt)
  if (pinch && pointers.size === 2) {
    const [a, b] = [...pointers.values()] as [{ x: number; y: number }, { x: number; y: number }]
    zoomAt((a.x + b.x) / 2, (a.y + b.y) / 2, (pinch.k * Math.hypot(a.x - b.x, a.y - b.y)) / pinch.d / view.k)
    return
  }
  if (drag) {
    const dx = pt.x - drag.sx
    const dy = pt.y - drag.sy
    if (!drag.moved && Math.hypot(dx, dy) < 4) return
    drag.moved = true
    if (drag.node) {
      // Move the device and its branch by what changed since the last event.
      const wx = dx / view.k
      const wy = dy / view.k
      moveBranch(drag.node, wx - drag.dx, wy - drag.dy)
      drag.dx = wx
      drag.dy = wy
    } else {
      view.x = drag.ox + dx
      view.y = drag.oy + dy
    }
    draw()
    return
  }
  const h = hit(pt.x, pt.y)
  if (h !== hover) {
    hover = h
    pointing.value = !!h
    draw()
  }
}

function onUp(e: PointerEvent) {
  pointers.delete(e.pointerId)
  if (pointers.size < 2) pinch = null
  if (drag) {
    if (!drag.moved) {
      const n = drag.node
      emit('select', n && !n.virtual ? n.id : null)
    } else if (drag.node) {
      saveOffset(drag.node.id, drag.dx, drag.dy)
    }
  }
  drag = null
  grabbing.value = false
}

function zoomAt(sx: number, sy: number, factor: number) {
  const k = Math.min(3, Math.max(0.15, view.k * factor))
  const w = toWorld(sx, sy)
  view.k = k
  view.x = sx - w.x * k
  view.y = sy - w.y * k
  draw()
}

function onWheel(e: WheelEvent) {
  e.preventDefault()
  const pt = local(e)
  zoomAt(pt.x, pt.y, Math.exp(-e.deltaY * (e.ctrlKey ? 0.01 : 0.0015)))
}

function resize() {
  const w = wrap.value
  const c = canvas.value
  if (!w || !c) return
  const dpr = window.devicePixelRatio || 1
  size = { w: w.clientWidth, h: w.clientHeight }
  c.width = Math.round(size.w * dpr)
  c.height = Math.round(size.h * dpr)
  c.style.width = `${size.w}px`
  c.style.height = `${size.h}px`
  if (!fitted && nodes.length) {
    fitted = true
    fit()
  } else draw()
}

/** Centres the view on a device, e.g. when it is picked from the list. */
function focus(id: string) {
  const n = nodes.find((x) => x.id === id)
  if (!n) return
  view.k = Math.max(view.k, 0.9)
  view.x = size.w / 2 - n.x * view.k
  view.y = size.h / 2 - n.y * view.k
  draw()
}

function resetLayout() {
  localStorage.removeItem(posKey.value)
  build()
  fit()
}

let ro: ResizeObserver | undefined
onMounted(() => {
  build()
  ro = new ResizeObserver(resize)
  if (wrap.value) ro.observe(wrap.value)
  resize()
})
onBeforeUnmount(() => {
  ro?.disconnect()
  cancelAnimationFrame(frame)
})

// Rebuild when the set of devices or links changes, but keep the view where the user left it.
const shape = computed(
  () =>
    props.devices.map((d) => `${d.id}:${d.online ? 1 : 0}:${d.kind}:${d.name ?? ''}`).join('|') +
    '#' +
    props.links.map((l) => `${l.from}>${l.to}:${l.port ?? ''}`).join('|') +
    `#${props.gateway}`,
)
watch(shape, () => {
  build()
  if (!fitted) {
    fitted = true
    fit()
  } else draw()
})
watch(() => props.storageKey, () => {
  fitted = false
  build()
  fit()
})
watch([() => props.selected, () => colorMode.value], draw)

defineExpose({ fit, focus, resetLayout })
</script>

<template>
  <div ref="wrap" class="relative h-full w-full touch-none select-none overflow-hidden">
    <canvas
      ref="canvas"
      class="block"
      :class="grabbing ? 'cursor-grabbing' : pointing ? 'cursor-pointer' : 'cursor-grab'"
      role="img"
      aria-label="Map of the devices on this network. The list below has the same information."
      @pointerdown="onDown"
      @pointermove="onMove"
      @pointerup="onUp"
      @pointercancel="onUp"
      @pointerleave="hover = null"
      @wheel="onWheel"
    />
  </div>
</template>
