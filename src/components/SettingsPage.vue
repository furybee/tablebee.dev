<script setup lang="ts">
import { Cable, Download, Globe, Palette, RefreshCw, Settings2, UsersRound, Shield, Network } from '@lucide/vue'
import { defineAsyncComponent, ref, watch } from 'vue'
import type { AccountStatement } from '../accounts'
import type { ConnectionInfo } from '../api'
import type { AppUpdateState } from '../app-updater'
import { t } from '../i18n'
import { locale, theme, themes } from '../settings'
import type { Profile } from '../profiles'
const UserManagement = defineAsyncComponent(() => import('./UserManagement.vue'))
const AccessManagement = defineAsyncComponent(() => import('./AccessManagement.vue'))
const McpSettings = defineAsyncComponent(() => import('./McpSettings.vue'))

const props = defineProps<{ connection?: ConnectionInfo; profiles: Profile[]; busy: boolean; update: AppUpdateState; updateBlocked: boolean }>()
const emit = defineEmits<{ journal: [statements: AccountStatement[]]; checkUpdate: []; installUpdate: []; restartUpdate: [] }>()
const applying = defineModel<boolean>('applying', { required: true })
const section = ref<'general' | 'users' | 'roles' | 'groups' | 'mcp'>('general')
const usersOpened = ref(false)

watch(() => props.connection?.engine, (engine) => {
  if (engine !== 'singlestore' && section.value === 'groups') section.value = 'roles'
})

function openUsers() {
  usersOpened.value = true
  section.value = 'users'
}

function themeLabel(value: typeof theme.value) {
  if (value === 'tablebee') return t('themeTablebee')
  if (value === 'light') return t('themeLight')
  if (value === 'dark') return t('themeDark')
  return value[0].toUpperCase() + value.slice(1)
}
</script>

<template>
  <section id="settings-panel" class="settings-page" role="tabpanel" aria-labelledby="settings-tab">
    <header class="settings-header">
      <h1>{{ t('settings') }}</h1>
      <nav class="settings-nav" :aria-label="t('settings')">
        <button type="button" :aria-current="section === 'general' ? 'page' : undefined" :disabled="applying" @click="section = 'general'"><Settings2 :size="16" /> {{ t('settingsGeneral') }}</button>
        <button type="button" :aria-current="section === 'users' ? 'page' : undefined" :disabled="applying" @click="openUsers"><UsersRound :size="16" /> {{ t('settingsUsers') }}</button>
        <button type="button" :aria-current="section === 'roles' ? 'page' : undefined" :disabled="applying" @click="section = 'roles'"><Shield :size="16" /> {{ t('settingsRoles') }}</button>
        <button v-if="connection?.engine === 'singlestore'" type="button" :aria-current="section === 'groups' ? 'page' : undefined" :disabled="applying" @click="section = 'groups'"><Network :size="16" /> {{ t('settingsGroups') }}</button>
        <button type="button" :aria-current="section === 'mcp' ? 'page' : undefined" :disabled="applying" @click="section = 'mcp'"><Cable :size="16" /> {{ t('mcpLabel') }}</button>
      </nav>
    </header>
    <div v-show="section === 'general'" class="settings-content">
      <div class="settings-card">
        <div class="settings-copy">
          <div class="settings-icon"><Globe :size="18" aria-hidden="true" /></div>
          <div class="settings-label">
            <h2 id="interface-language">{{ t('interfaceLanguage') }}</h2>
            <p id="language-help">{{ t('interfaceLanguageHelp') }}</p>
          </div>
        </div>
        <div class="language-options" role="radiogroup" aria-labelledby="interface-language" aria-describedby="language-help">
          <label class="language-option">
            <input v-model="locale" class="sr-only" type="radio" name="interface-language" value="fr" />
            <span lang="fr">Français</span>
          </label>
          <label class="language-option">
            <input v-model="locale" class="sr-only" type="radio" name="interface-language" value="en" />
            <span lang="en">English</span>
          </label>
          <label class="language-option">
            <input v-model="locale" class="sr-only" type="radio" name="interface-language" value="es" />
            <span lang="es">Español</span>
          </label>
          <label class="language-option">
            <input v-model="locale" class="sr-only" type="radio" name="interface-language" value="pt" />
            <span lang="pt">Português</span>
          </label>
          <label class="language-option">
            <input v-model="locale" class="sr-only" type="radio" name="interface-language" value="de" />
            <span lang="de">Deutsch</span>
          </label>
        </div>
      </div>
      <div class="settings-card">
        <div class="settings-copy">
          <div class="settings-icon"><Palette :size="18" aria-hidden="true" /></div>
          <div class="settings-label">
            <h2><label for="app-theme">{{ t('theme') }}</label></h2>
            <p id="appearance-help">{{ t('appearanceHelp') }}</p>
          </div>
        </div>
        <select id="app-theme" v-model="theme" class="select select-sm theme-select" aria-describedby="appearance-help">
          <option v-for="name in themes" :key="name" :value="name">{{ themeLabel(name) }}</option>
        </select>
      </div>
      <div v-if="update.enabled" class="settings-card">
        <div class="settings-copy">
          <div class="settings-icon"><Download :size="18" aria-hidden="true" /></div>
          <div class="settings-label">
            <h2>{{ t('updates') }}</h2>
            <p v-if="update.current">{{ t('updateVersion', { version: update.current }) }}</p>
            <p v-if="update.error" class="error-text" role="alert">{{ t(update.error) }}</p>
            <p v-if="update.phase === 'installing'" role="status">{{ update.percent === null ? t('updateInstalling') : t('updateProgress', { percent: update.percent }) }}</p>
            <p v-else-if="update.available">{{ t('updateAvailable', { version: update.available }) }}</p>
            <p v-else-if="update.phase === 'idle' && update.checked && !update.error" role="status">{{ t('updateCurrent') }}</p>
            <p v-if="updateBlocked && (update.phase === 'restart' || (update.phase === 'idle' && update.available))">{{ t('updateBlocked') }}</p>
          </div>
        </div>
        <button v-if="update.phase === 'restart' || update.phase === 'restarting'" type="button" class="btn btn-primary btn-sm" :disabled="updateBlocked || update.phase === 'restarting'" @click="emit('restartUpdate')"><RefreshCw :size="14" /> {{ t('updateRestart') }}</button>
        <button v-else-if="update.available || update.phase === 'installing'" type="button" class="btn btn-primary btn-sm" :disabled="updateBlocked || update.phase !== 'idle'" @click="emit('installUpdate')"><Download :size="14" /> {{ t('updateInstall') }}</button>
        <button v-else type="button" class="btn btn-sm connect-button" :disabled="update.phase !== 'idle'" @click="emit('checkUpdate')"><RefreshCw :size="14" /> {{ t(update.phase === 'checking' ? 'updateChecking' : 'updateCheck') }}</button>
      </div>
    </div>
    <div v-if="usersOpened" v-show="section === 'users'" class="settings-users">
      <UserManagement v-if="connection && connection.engine !== 'sqlite'" :key="connection.sessionId" v-model:applying="applying" :connection="connection" :busy="busy || !!connection.readOnly" @journal="emit('journal', $event)" />
      <div v-else class="account-offline"><UsersRound :size="22" /><p>{{ t(connection ? 'accountsUnavailable' : 'accountConnect') }}</p></div>
    </div>
    <div v-if="section === 'roles' || section === 'groups'" class="settings-users">
      <AccessManagement v-if="connection && connection.engine !== 'sqlite'" :key="`${connection.sessionId}/${section}`" v-model:applying="applying" :connection="connection" :kind="section === 'roles' ? 'role' : 'group'" :busy="busy || !!connection.readOnly" @journal="emit('journal', $event)" />
      <div v-else class="account-offline"><Shield :size="22" /><p>{{ t(connection ? 'accountsUnavailable' : 'accountConnect') }}</p></div>
    </div>
    <McpSettings v-if="section === 'mcp'" :connections="profiles" />
  </section>
</template>
