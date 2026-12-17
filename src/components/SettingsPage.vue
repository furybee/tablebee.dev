<script setup lang="ts">
import { Cable, Globe, Palette, Settings2, UsersRound } from '@lucide/vue'
import { defineAsyncComponent, ref } from 'vue'
import type { AccountStatement } from '../accounts'
import type { ConnectionInfo } from '../api'
import { t } from '../i18n'
import { locale, theme, themes } from '../settings'
const UserManagement = defineAsyncComponent(() => import('./UserManagement.vue'))
const McpSettings = defineAsyncComponent(() => import('./McpSettings.vue'))

defineProps<{ connection?: ConnectionInfo; busy: boolean }>()
const emit = defineEmits<{ journal: [statements: AccountStatement[]] }>()
const applying = defineModel<boolean>('applying', { required: true })
const section = ref<'general' | 'users' | 'mcp'>('general')
const usersOpened = ref(false)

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
        <button type="button" :aria-current="section === 'users' ? 'page' : undefined" @click="openUsers"><UsersRound :size="16" /> {{ t('settingsUsers') }}</button>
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
    </div>
    <div v-if="usersOpened" v-show="section === 'users'" class="settings-users">
      <UserManagement v-if="connection" :key="connection.sessionId" v-model:applying="applying" :connection="connection" :busy="busy || !!connection.readOnly" @journal="emit('journal', $event)" />
      <div v-else class="account-offline"><UsersRound :size="22" /><p>{{ t('accountConnect') }}</p></div>
    </div>
    <McpSettings v-if="section === 'mcp'" />
  </section>
</template>
