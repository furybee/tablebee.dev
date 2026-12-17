<script setup lang="ts">
import { computed, onMounted, ref, shallowRef } from 'vue'
import { Cable, Copy, Play, Square } from '@lucide/vue'
import { invoke } from '@tauri-apps/api/core'
import { t, translatedIssue } from '../i18n'

interface ServerInfo { port: number; url: string; token: string }
const key = 'tablebee.mcp.port'
function readPort() {
  try {
    const port = Number(localStorage.getItem(key))
    return Number.isInteger(port) && port > 0 && port <= 65535 ? port : 7410
  } catch { return 7410 }
}
const port = ref<number | ''>(readPort())
const server = shallowRef<ServerInfo | null>(null)
const busy = ref(true)
const error = shallowRef<unknown>()
const copied = ref(false)
const showText = ref(false)
const validPort = computed(() => typeof port.value === 'number' && Number.isInteger(port.value) && port.value > 0 && port.value <= 65535)

const instructions = computed(() => {
  if (!server.value) return ''
  const { url, token } = server.value
  const authorization = `Bearer ${token}`
  const claude = JSON.stringify({ type: 'http', url, headers: { Authorization: authorization } })
  return [
    t('mcpInstruction'), '',
    'Codex · ~/.codex/config.toml',
    '[mcp_servers.tablebee]', `url = "${url}"`,
    'default_tools_approval_mode = "writes"',
    `http_headers = { Authorization = "${authorization}" }`, '',
    'Claude Code',
    `claude mcp add-json --scope user tablebee '${claude}'`, '',
    'MCP Streamable HTTP', url, `Authorization: ${authorization}`,
  ].join('\n')
})

async function control(action: 'status' | 'start' | 'stop') {
  busy.value = true
  error.value = undefined
  copied.value = false
  showText.value = false
  try {
    if (action === 'start') {
      if (!validPort.value) {
        error.value = t('mcpPort')
        return
      }
      server.value = await invoke<ServerInfo>('mcp_start', { port: port.value })
      try { localStorage.setItem(key, String(server.value.port)) } catch { /* Runtime control works without storage. */ }
    } else if (action === 'stop') {
      await invoke('mcp_stop')
      server.value = null
    } else {
      server.value = await invoke<ServerInfo | null>('mcp_status')
      if (server.value) port.value = server.value.port
    }
  } catch (problem) {
    error.value = problem
  } finally {
    busy.value = false
  }
}

async function copy() {
  try {
    await navigator.clipboard.writeText(instructions.value)
    copied.value = true
  } catch {
    showText.value = true
  }
}
onMounted(() => control('status'))
</script>

<template>
  <section class="settings-content mcp-settings">
    <div class="settings-card">
      <div class="settings-copy">
        <div class="settings-icon"><Cable :size="18" /></div>
        <div class="settings-label"><h2>{{ t('mcpTitle') }}</h2><p>{{ t('mcpHelp') }}</p></div>
      </div>
      <span class="mcp-state" role="status"><span class="status-dot" :class="{ connected: server }"></span>{{ t(server ? 'mcpActive' : 'mcpInactive') }}</span>
      <div v-if="error" class="result-notice error-text mcp-span" role="alert">{{ translatedIssue(error) }}</div>
      <form class="mcp-span" @submit.prevent="control(server ? 'stop' : 'start')">
        <label for="mcp-port" class="mcp-port-label">{{ t('mcpPortLabel') }}</label>
        <div class="mcp-controls">
          <input id="mcp-port" v-model.number="port" class="input mcp-port" type="number" inputmode="numeric" min="1" max="65535" :disabled="!!server || busy" required />
          <button type="submit" class="btn mcp-toggle" :class="server ? 'connect-button' : 'btn-primary'" :disabled="busy || (!server && !validPort)">
            <Square v-if="server" :size="16" /><Play v-else :size="16" /> {{ t(server ? 'mcpStop' : 'mcpStart') }}
          </button>
        </div>
      </form>
    </div>
    <div v-if="server" class="settings-card">
      <div class="settings-label"><code>{{ server.url }}</code><p>{{ t('mcpTokenHelp') }}</p></div>
      <button type="button" class="btn btn-sm connect-button" @click="copy"><Copy :size="14" /> {{ t(copied ? 'mcpCopied' : 'mcpCopy') }}</button>
      <label v-if="showText" class="field mcp-span"><span>{{ t('mcpCopyFallback') }}</span><textarea class="textarea" rows="12" readonly :value="instructions" @focus="($event.target as HTMLTextAreaElement).select()" /></label>
    </div>
  </section>
</template>
