<script setup lang="ts">
import { computed, nextTick, onMounted, ref, shallowRef } from 'vue'
import { Cable, Check, Copy, KeyRound, LoaderCircle, Pencil, Play, Plus, Shield, Square, Trash2 } from '@lucide/vue'
import { invoke } from '@tauri-apps/api/core'
import { t, translatedIssue } from '../i18n'
import { mcpProfiles, type McpProfile, type McpSettings } from '../mcp-profiles'
import type { Profile } from '../profiles'
import McpProfileDialog from './McpProfileDialog.vue'

defineProps<{ connections: Profile[] }>()

interface ServerInfo { port: number; url: string }
const key = 'tablebee.mcp.port'
function readPort() {
  try {
    const port = Number(localStorage.getItem(key))
    return Number.isInteger(port) && port > 0 && port <= 65535 ? port : 7410
  } catch { return 7410 }
}
const port = ref<number | ''>(readPort())
const server = shallowRef<ServerInfo | null>(null)
const settings = shallowRef<McpSettings>()
const busy = ref(true)
const managing = ref(false)
const copying = ref<string>()
const error = shallowRef<unknown>()
const copied = ref<string>()
const copyError = shallowRef<{ id: string; issue: unknown }>()
const instructions = ref<string>()
const copyDialog = ref<HTMLDialogElement>()
const copyTextArea = ref<HTMLTextAreaElement>()
const profileDialog = ref<InstanceType<typeof McpProfileDialog>>()
const confirmDialog = ref<HTMLDialogElement>()
const pending = shallowRef<{ profile: McpProfile; action: 'rotate' | 'delete' }>()
const validPort = computed(() => typeof port.value === 'number' && Number.isInteger(port.value) && port.value > 0 && port.value <= 65535)
const copyReady = computed(() => !!server.value && !busy.value)

function resetCopy() {
  copied.value = undefined
  copyError.value = undefined
  instructions.value = undefined
}

async function control(action: 'status' | 'start' | 'stop') {
  busy.value = true
  error.value = undefined
  resetCopy()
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
  } finally { busy.value = false }
}

async function loadProfiles() {
  managing.value = true
  try { settings.value = await mcpProfiles.list() }
  catch (problem) { error.value = problem }
  finally { managing.value = false }
}

async function configuration(url: string, profile: McpProfile) {
  const token = await mcpProfiles.token(profile.id)
  const name = 'tablebee_' + profile.id.slice(0, 12)
  const authorization = 'Bearer ' + token
  const claude = JSON.stringify({ type: 'http', url, headers: { Authorization: authorization } })
  return [
    t('mcpInstruction'), t('mcpUseGrantedConnection'), '',
    'Codex · ~/.codex/config.toml',
    '[mcp_servers.' + name + ']', 'url = "' + url + '"',
    'default_tools_approval_mode = "writes"',
    'http_headers = { Authorization = "' + authorization + '" }', '',
    'Claude Code',
    "claude mcp add-json --scope user " + name + " '" + claude + "'", '',
    'MCP Streamable HTTP', url, 'Authorization: ' + authorization,
  ].join('\n')
}

async function writeClipboard(text: Promise<string>) {
  const clipboard = navigator.clipboard
  if (!clipboard) return false
  try {
    if (typeof ClipboardItem !== 'undefined' && clipboard.write) {
      // Start the write within the click gesture while Tauri supplies the token.
      const data = text.then((value) => new Blob([value], { type: 'text/plain' }))
      void data.catch(() => {})
      await clipboard.write([new ClipboardItem({ 'text/plain': data })])
    } else {
      await clipboard.writeText(await text)
    }
    return true
  } catch { return false }
}

async function copy(profile: McpProfile) {
  const running = server.value
  if (!running || busy.value || managing.value || copying.value) return
  const id = profile.id
  resetCopy()
  copying.value = id
  try {
    const text = configuration(running.url, profile)
    const [value, written] = await Promise.all([text, writeClipboard(text)])
    if (written) {
      copied.value = id
      return
    }
    instructions.value = value
    await nextTick()
    copyDialog.value?.showModal()
    copyTextArea.value?.select()
  } catch (issue) { copyError.value = { id, issue } }
  finally { copying.value = undefined }
}

function saved(value: McpSettings) {
  settings.value = value
  error.value = undefined
  resetCopy()
}

async function confirm(profile: McpProfile, action: 'rotate' | 'delete') {
  pending.value = { profile, action }
  error.value = undefined
  await nextTick()
  confirmDialog.value?.showModal()
}

async function applyAction() {
  const change = pending.value
  if (!change || managing.value) return
  managing.value = true
  error.value = undefined
  try {
    saved(await mcpProfiles.action(change.profile.id, change.action))
    confirmDialog.value?.close()
  } catch (problem) { error.value = problem }
  finally { managing.value = false }
}

onMounted(async () => {
  await control('status')
  await loadProfiles()
})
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
          <button type="submit" class="btn mcp-toggle" :class="server ? 'connect-button' : 'btn-primary'" :disabled="busy || !!copying || (!server && !validPort)">
            <Square v-if="server" :size="16" /><Play v-else :size="16" /> {{ t(server ? 'mcpStop' : 'mcpStart') }}
          </button>
          <code v-if="server" class="mcp-endpoint">{{ server.url }}</code>
        </div>
      </form>
    </div>

    <section class="settings-card mcp-profile-settings" aria-labelledby="mcp-profiles-heading">
      <div class="settings-copy">
        <div class="settings-icon"><Shield :size="18" /></div>
        <div class="settings-label"><h2 id="mcp-profiles-heading">{{ t('mcpProfiles') }}</h2><p>{{ t('mcpProfilesHelp') }}</p></div>
      </div>
      <button class="btn btn-sm connect-button" :disabled="!settings || managing" type="button" @click="profileDialog?.open()"><Plus :size="15" /> {{ t('mcpNewProfile') }}</button>
      <p v-if="settings && !settings.profiles.length" class="muted mcp-span">{{ t('mcpNoProfiles') }}</p>
      <p v-if="!server && settings?.profiles.length" id="mcp-profile-copy-help" class="mcp-copy-help mcp-span">{{ t('mcpCopyStartHint') }}</p>
      <ul v-if="settings?.profiles.length" class="mcp-profile-list mcp-span">
        <li v-for="profile in settings.profiles" :key="profile.id" class="mcp-profile-entry">
          <div class="mcp-profile-copy">
            <h3>{{ profile.name }}</h3>
            <ul class="mcp-profile-connections" :aria-label="t('mcpAllowedConnections')">
              <li v-for="grant in profile.connections" :key="grant.id"><span>{{ grant.name }}</span><small>{{ t(grant.readOnly ? 'readOnlyProfile' : 'mcpWriteMode') }}</small></li>
            </ul>
          </div>
          <div class="mcp-profile-actions">
            <button type="button" class="btn btn-xs connect-button mcp-copy-button" :class="{ 'mcp-copy-success': copied === profile.id }"
              :aria-busy="copying === profile.id" :aria-disabled="copying === profile.id || undefined"
              :aria-describedby="!server ? 'mcp-profile-copy-help' : undefined" :title="!server ? t('mcpCopyStartHint') : undefined"
              :disabled="!copyReady || managing || (!!copying && copying !== profile.id)" @click="copy(profile)">
              <LoaderCircle v-if="copying === profile.id" class="mcp-copy-spinner" :size="13" />
              <Check v-else-if="copied === profile.id" :size="13" />
              <Copy v-else :size="13" />
              {{ t(copying === profile.id ? 'mcpCopying' : copied === profile.id ? 'mcpConfigurationCopied' : 'mcpCopyProfile') }}
            </button>
            <button type="button" class="icon-button" :disabled="managing || !!copying" :title="t('mcpEditProfile')" :aria-label="t('mcpEditProfile')" @click="profileDialog?.open(profile)"><Pencil :size="15" /></button>
            <button type="button" class="icon-button" :disabled="managing || !!copying" :title="t('mcpRotateToken')" :aria-label="t('mcpRotateToken')" @click="confirm(profile, 'rotate')"><KeyRound :size="15" /></button>
            <button type="button" class="icon-button" :disabled="managing || !!copying" :title="t('mcpDeleteProfile')" :aria-label="t('mcpDeleteProfile')" @click="confirm(profile, 'delete')"><Trash2 :size="15" /></button>
          </div>
          <p v-if="copyError?.id === profile.id" class="error-text mcp-span" role="alert">{{ translatedIssue(copyError.issue) }}</p>
        </li>
      </ul>
    </section>

    <span class="sr-only" role="status">{{ copied ? t('mcpConfigurationCopied') : '' }}</span>
    <dialog ref="copyDialog" class="modal" aria-labelledby="mcp-copy-title" @close="instructions = undefined">
      <article class="modal-box connection-box">
        <div class="dialog-heading">
          <div class="connection-symbol"><Copy :size="18" /></div>
          <h2 id="mcp-copy-title">{{ t('mcpCopyProfile') }}</h2>
        </div>
        <label class="field"><span>{{ t('mcpCopyFallback') }}</span><textarea ref="copyTextArea" class="textarea mcp-copy-text" rows="12" readonly autofocus :value="instructions ?? ''" /></label>
        <div class="dialog-actions"><button type="button" class="btn btn-sm connect-button" @click="copyDialog?.close()">{{ t('close') }}</button></div>
      </article>
    </dialog>

    <McpProfileDialog ref="profileDialog" :connections="connections" @saved="saved" />
    <dialog ref="confirmDialog" class="modal" aria-labelledby="mcp-confirm-title" @cancel="managing && $event.preventDefault()">
      <form v-if="pending" class="modal-box connection-box database-box" @submit.prevent="applyAction">
        <div class="dialog-heading"><div class="connection-symbol"><KeyRound v-if="pending.action === 'rotate'" :size="18" /><Trash2 v-else :size="18" /></div>
          <h2 id="mcp-confirm-title">{{ t(pending.action === 'rotate' ? 'mcpRotateToken' : 'mcpDeleteProfile') }}</h2></div>
        <p>{{ t(pending.action === 'rotate' ? 'mcpRotateConfirm' : 'mcpDeleteConfirm', { name: pending.profile.name }) }}</p>
        <p v-if="error" class="dialog-error" role="alert">{{ translatedIssue(error) }}</p>
        <div class="dialog-actions">
          <button class="btn btn-ghost btn-sm" type="button" :disabled="managing" autofocus @click="confirmDialog?.close()">{{ t('cancel') }}</button>
          <button class="btn btn-sm" :class="pending.action === 'rotate' ? 'btn-primary' : 'btn-error'" type="submit" :disabled="managing">{{ t(pending.action === 'rotate' ? 'mcpRotateToken' : 'mcpDeleteProfile') }}</button>
        </div>
      </form>
    </dialog>
  </section>
</template>
