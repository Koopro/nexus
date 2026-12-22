import type { Features } from './types'

/** Hub setup state (GET /api/setup). Fields past `needs_password` come only when signed in. */
export interface SetupStatus {
  needs_password: boolean
  guide_done?: boolean
  password_in_config?: boolean
  secure_cookies?: boolean
  discovery?: boolean
  features?: Features
  /** Name the hub answers to on the LAN, such as nexus.local. */
  local_name?: string | null
}

export function useSetup() {
  const status = useState<SetupStatus | null>('setup', () => null)
  async function load() {
    status.value = await $fetch<SetupStatus>('/api/setup', { credentials: 'same-origin' })
    return status.value
  }
  async function setGuideDone(done: boolean) {
    await api('/api/setup/guide', { method: 'POST', body: { done } })
    if (status.value) status.value = { ...status.value, guide_done: done }
  }
  return { status, load, setGuideDone }
}
