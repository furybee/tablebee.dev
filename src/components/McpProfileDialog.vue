<script setup lang="ts">
import { computed, ref, shallowRef } from 'vue'
import { Database, Search, Shield } from '@lucide/vue'
import { t, translatedIssue } from '../i18n'
import { mcpProfiles, type McpProfile, type McpSettings } from '../mcp-profiles'
import { databaseEngines, matchesName, type Profile } from '../profiles'

const props = defineProps<{ connections: Profile[] }>()
const emit = defineEmits<{ saved: [settings: McpSettings] }>()
const dialog = ref<HTMLDialogElement>()
const name = ref('')
const id = ref<string>()
const search = ref('')
const busy = ref(false)
const error = shallowRef<unknown>()
const grants = ref(new Map<string, boolean>())
const listed = computed(() => props.connections.filter((connection) => matchesName(connection.name, search.value)))
const selected = computed(() => props.connections.filter((connection) => grants.value.has(connection.id)))
const valid = computed(() => !!name.value.trim() && selected.value.length > 0)

function open(profile?: McpProfile) {
  id.value = profile?.id
  name.value = profile?.name ?? ''
  grants.value = new Map(profile?.connections.map((connection) => [connection.id, connection.readOnly]))
  search.value = ''
  error.value = undefined
  dialog.value?.showModal()
}

function toggle(connection: Profile, event: Event) {
  if ((event.target as HTMLInputElement).checked) grants.value.set(connection.id, true)
  else grants.value.delete(connection.id)
}

async function save() {
  if (busy.value || !valid.value) return
  busy.value = true
  error.value = undefined
  try {
    const settings = await mcpProfiles.save(id.value, name.value.trim(), selected.value.map((profile) => ({
      profile,
      readOnly: grants.value.get(profile.id) !== false || !!profile.readOnly,
    })))
    emit('saved', settings)
    dialog.value?.close()
  } catch (problem) {
    error.value = problem
  } finally { busy.value = false }
}

defineExpose({ open })
</script>

<template>
  <dialog ref="dialog" class="modal" aria-labelledby="mcp-profile-title" @cancel="busy && $event.preventDefault()">
    <article class="modal-box connection-box mcp-profile-box">
      <header class="dialog-heading">
        <div class="connection-symbol"><Shield :size="18" /></div>
        <h2 id="mcp-profile-title">{{ t(id ? 'mcpEditProfile' : 'mcpNewProfile') }}</h2>
      </header>
      <form class="database-form" @submit.prevent="save">
        <label class="field"><span>{{ t('mcpProfileName') }}</span><input v-model="name" class="input" type="text" maxlength="80" autocomplete="off" :disabled="busy" required autofocus /></label>
        <fieldset class="mcp-grant-fieldset">
          <legend>{{ t('mcpAllowedConnections') }}</legend>
          <label v-if="connections.length > 5" class="search-field"><Search :size="14" /><input v-model="search" type="search" :aria-label="t('filterConnections')" :placeholder="t('filterConnections')" /></label>
          <p v-if="!connections.length" class="muted">{{ t('mcpNoConnections') }}</p>
          <p v-else-if="!listed.length" class="muted">{{ t('noMatches') }}</p>
          <div v-else class="mcp-grant-list">
            <div v-for="connection in listed" :key="connection.id" class="mcp-grant">
              <label class="mcp-grant-checkbox">
                <input type="checkbox" class="checkbox checkbox-sm checkbox-primary" :checked="grants.has(connection.id)" :disabled="busy" @change="toggle(connection, $event)" />
                <span>
                  <strong>{{ connection.name }}</strong>
                  <small>{{ databaseEngines[connection.engine] }} · {{ t(connection.environment) }}</small>
                  <small v-if="connection.user" class="mcp-grant-target">{{ connection.user }}@{{ connection.host }}<template v-if="connection.database"> / {{ connection.database }}</template></small>
                </span>
              </label>
              <select v-if="grants.has(connection.id)" class="select select-sm" :aria-label="t('mcpConnectionMode', { name: connection.name })" :disabled="busy || connection.readOnly"
                :value="connection.readOnly || grants.get(connection.id) !== false ? 'read' : 'write'" @change="grants.set(connection.id, ($event.target as HTMLSelectElement).value === 'read')">
                <option value="read">{{ t('readOnlyProfile') }}</option>
                <option value="write">{{ t('mcpWriteMode') }}</option>
              </select>
            </div>
          </div>
        </fieldset>
        <p class="muted">{{ t('mcpDatabasePrivileges') }}</p>
        <p v-if="error" class="dialog-error" role="alert">{{ translatedIssue(error) }}</p>
        <div class="dialog-actions">
          <button type="button" class="btn btn-ghost btn-sm" :disabled="busy" @click="dialog?.close()">{{ t('cancel') }}</button>
          <button type="submit" class="btn btn-primary btn-sm" :disabled="busy || !valid">{{ t('save') }}</button>
        </div>
      </form>
    </article>
  </dialog>
</template>
