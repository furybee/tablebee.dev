import { getVersion } from '@tauri-apps/api/app'
import { isTauri } from '@tauri-apps/api/core'
import type { Update } from '@tauri-apps/plugin-updater'
import { computed, reactive } from 'vue'

export interface AppUpdateState {
  enabled: boolean
  phase: 'idle' | 'checking' | 'installing' | 'restart' | 'restarting'
  current: string
  available: string
  checked: boolean
  percent: number | null
  error?: 'updateCheckFailed' | 'updateInstallFailed' | 'updateRestartFailed'
}

export function useAppUpdater() {
  const state = reactive<AppUpdateState>({
    enabled: isTauri() && !import.meta.env.DEV, phase: 'idle', current: '',
    available: '', checked: false, percent: null,
  })
  const busy = computed(() => state.phase === 'installing' || state.phase === 'restarting')
  let pending: Update | null = null

  async function check(silent = false) {
    if (!state.enabled || state.phase !== 'idle') return
    state.phase = 'checking'
    state.error = undefined
    try {
      state.current ||= await getVersion()
      const { check: checkForUpdate } = await import('@tauri-apps/plugin-updater')
      const next = await checkForUpdate({ timeout: 10_000 })
      if (pending) await pending.close().catch(() => undefined)
      pending = next
      state.available = next?.version ?? ''
      state.checked = true
    } catch {
      if (!silent) state.error = 'updateCheckFailed'
    } finally {
      state.phase = 'idle'
    }
  }

  async function restart() {
    if (state.phase !== 'restart') return
    state.phase = 'restarting'
    state.error = undefined
    try {
      const { relaunch } = await import('@tauri-apps/plugin-process')
      await relaunch()
    } catch {
      state.error = 'updateRestartFailed'
    } finally {
      state.phase = 'restart'
    }
  }

  async function install() {
    if (!pending || state.phase !== 'idle') return
    state.phase = 'installing'
    state.percent = null
    state.error = undefined
    let bytes = 0
    let total = 0
    try {
      await pending.downloadAndInstall((event) => {
        if (event.event === 'Started') total = event.data.contentLength ?? 0
        if (event.event === 'Progress') bytes += event.data.chunkLength
        if (total > 0) state.percent = Math.min(100, Math.floor(bytes / total * 100))
      })
    } catch {
      state.error = 'updateInstallFailed'
      state.phase = 'idle'
      return
    }
    await pending.close().catch(() => undefined)
    pending = null
    state.available = ''
    state.phase = 'restart'
    await restart()
  }

  return { state, busy, check, install, restart }
}
