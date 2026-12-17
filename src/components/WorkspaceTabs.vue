<script setup lang="ts">
import { ref } from 'vue'
import { Bookmark, Braces, Plus, Settings, Table2, Terminal, X } from '@lucide/vue'
import { t } from '../i18n'
import type { Tab } from '../workspace-tabs'

defineProps<{
  tabs: readonly Tab[]
  activeTab: number
  runningTab?: number
  applying: boolean
  settingsOpen: boolean
  settingsActive: boolean
  editingAccounts: boolean
  showFavorites: boolean
}>()
const emit = defineEmits<{
  'select-tab': [id: number]
  'close-tab': [tab: Tab]
  'move-tab': [source: number, target: number]
  'open-settings': []
  'close-settings': []
  'open-favorites': []
  'new-query': []
}>()

const tabList = ref<HTMLElement>()
const settingsTab = ref<HTMLButtonElement>()
const draggingTab = ref<number>()

function tabLabel(tab: Tab) {
  return tab.name ?? t('queryTab', { number: tab.id })
}

function navigateTabs(event: KeyboardEvent) {
  const tabList = event.currentTarget as HTMLElement
  const buttons = Array.from(tabList.querySelectorAll<HTMLButtonElement>('[role="tab"]'))
  const index = buttons.findIndex((tab) => tab === event.target)
  if (index < 0) return
  const destinations: Partial<Record<string, number>> = {
    ArrowLeft: (index + buttons.length - 1) % buttons.length,
    ArrowRight: (index + 1) % buttons.length,
    Home: 0,
    End: buttons.length - 1,
  }
  const destination = destinations[event.key]
  if (destination === undefined) return
  event.preventDefault()
  buttons[destination].focus()
  buttons[destination].click()
}

function startTabDrag(tab: Tab, event: DragEvent) {
  draggingTab.value = tab.id
  if (event.dataTransfer) {
    event.dataTransfer.effectAllowed = 'move'
    event.dataTransfer.setData('text/plain', tabLabel(tab))
  }
}

function dropTab(target: number) {
  const source = draggingTab.value
  draggingTab.value = undefined
  if (source !== undefined) emit('move-tab', source, target)
}

function findTab(id: number) {
  return tabList.value?.querySelector<HTMLButtonElement>(`#query-tab-${id}`)
}

function focusTab(id: number) {
  findTab(id)?.focus()
}

function focusSettings() {
  settingsTab.value?.focus()
}

function revealTab(id: number) {
  findTab(id)?.scrollIntoView({ block: 'nearest', inline: 'nearest' })
}

defineExpose({ focusTab, focusSettings, revealTab })
</script>

<template>
  <div class="tabs-bar">
    <div ref="tabList" class="tabs-scroll" role="tablist" :aria-label="t('workspaceTabs')" @keydown="navigateTabs">
      <div
        v-for="tab in tabs" :key="tab.id" class="query-tab" :class="{ selected: !settingsActive && activeTab === tab.id }"
        draggable="true" @dragstart="startTabDrag(tab, $event)" @dragend="draggingTab = undefined"
        @dragover.prevent @drop.prevent="dropTab(tab.id)" @auxclick.middle.prevent="emit('close-tab', tab)"
      >
        <button
          :id="`query-tab-${tab.id}`" class="tab-select" role="tab"
          :aria-selected="!settingsActive && activeTab === tab.id"
          :aria-controls="activeTab === tab.id ? `query-panel-${tab.id}` : undefined"
          :tabindex="!settingsActive && activeTab === tab.id ? 0 : -1"
          :disabled="applying && activeTab !== tab.id" @click="emit('select-tab', tab.id)"
        >
          <component :is="tab.kind === 'table' ? Table2 : tab.kind === 'routine' ? Braces : Terminal" :size="14" />
          <span>{{ tabLabel(tab) }}</span>
          <small v-if="tab.kind === 'table' && tab.state.drafts.length" class="draft-dot" :title="t('staged')" />
        </button>
        <button
          class="tab-close" :title="t('closeTab', { name: tabLabel(tab) })" :aria-label="t('closeTab', { name: tabLabel(tab) })"
          :disabled="runningTab === tab.id || (applying && activeTab === tab.id)" @click="emit('close-tab', tab)"
        >
          <X :size="13" />
        </button>
      </div>
      <div v-if="settingsOpen" class="query-tab" :class="{ selected: settingsActive }" @auxclick.middle.prevent="emit('close-settings')">
        <button
          id="settings-tab" ref="settingsTab" class="tab-select" role="tab" :aria-selected="settingsActive"
          aria-controls="settings-panel" :tabindex="settingsActive ? 0 : -1" :disabled="applying" @click="emit('open-settings')"
        >
          <Settings :size="14" /><span>{{ t('settings') }}</span>
        </button>
        <button
          class="tab-close" :title="t('closeTab', { name: t('settings') })" :aria-label="t('closeTab', { name: t('settings') })"
          :disabled="editingAccounts" @click="emit('close-settings')"
        >
          <X :size="13" />
        </button>
      </div>
    </div>
    <button v-if="showFavorites" class="icon-button tab-favorites" :title="t('favorites')" :aria-label="t('favorites')" @click="emit('open-favorites')"><Bookmark :size="15" /></button>
    <button type="button" class="new-query-tab" :title="t('newQuery')" :aria-label="t('newQuery')" :disabled="applying" @click="emit('new-query')"><Plus :size="15" /> SQL</button>
  </div>
</template>
