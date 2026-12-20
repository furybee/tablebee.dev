<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import { CodeXml, Copy, CopyPlus, Download, Eraser, Eye, GitFork, PanelTop, Pin, PinOff, Plus, TableProperties, Trash2, Upload } from '@lucide/vue'
import type { DatabaseObject } from '../api'
import { t } from '../i18n'

export type TableMenuAction = 'newTab' | 'openStructure' | 'preview' | 'diagram' | 'copyName' | 'copyDefinition' | 'pin' | 'create' | 'export' | 'import' | 'clone' | 'truncate' | 'drop'

const props = defineProps<{
  table: DatabaseObject; x: number; y: number; busy: boolean; applying: boolean;
  readOnly: boolean; pinned: boolean; hasProfile: boolean; hasDrafts: boolean; trigger: HTMLElement; createTable: boolean;
}>()
const emit = defineEmits<{ close: [restoreFocus: boolean]; select: [action: TableMenuAction] }>()
const menu = ref<HTMLDivElement>()
const location = ref({ left: '0px', top: '0px' })
const baseTable = computed(() => props.table.kind === 'BASE TABLE')
const writeDisabled = computed(() => props.busy || props.readOnly)
const groups = computed(() => [
  [
    { action: 'newTab', label: 'openTableNewTab', icon: PanelTop, disabled: props.applying },
    { action: 'openStructure', label: 'openTableStructure', icon: TableProperties, disabled: props.applying },
    { action: 'preview', label: 'tablePreview', icon: Eye },
    { action: 'diagram', label: 'tableDiagram', icon: GitFork, disabled: props.applying },
  ],
  [
    { action: 'copyName', label: 'copyTableName', icon: Copy },
    { action: 'copyDefinition', label: 'copyTableDefinition', icon: CodeXml, disabled: props.busy },
    ...(props.hasProfile ? [{ action: 'pin', label: props.pinned ? 'unpinTable' : 'pinTable', icon: props.pinned ? PinOff : Pin }] as const : []),
  ],
  [
    { action: 'export', label: 'exportTable', icon: Download, disabled: props.busy },
    ...(baseTable.value ? [{ action: 'import', label: 'importCsv', icon: Upload, disabled: writeDisabled.value }] as const : []),
  ],
  [
    ...(props.createTable ? [{ action: 'create', label: 'createTable', icon: Plus, disabled: writeDisabled.value }] as const : []),
    ...(baseTable.value ? [
      { action: 'clone', label: 'cloneTable', icon: CopyPlus, disabled: writeDisabled.value },
      { action: 'truncate', label: 'truncateTable', icon: Eraser, disabled: writeDisabled.value || props.hasDrafts, danger: true },
    ] as const : []),
    { action: 'drop', label: 'dropTableObject', icon: Trash2, disabled: writeDisabled.value || props.hasDrafts, danger: true },
  ],
] as const)

function items() {
  return [...(menu.value?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:not(:disabled)') ?? [])]
}

async function position() {
  await nextTick()
  if (!menu.value) return
  const { width, height } = menu.value.getBoundingClientRect()
  location.value = {
    left: Math.max(6, Math.min(props.x, window.innerWidth - width - 6)) + 'px',
    top: Math.max(6, Math.min(props.y, window.innerHeight - height - 6)) + 'px',
  }
  items()[0]?.focus({ preventScroll: true })
}

function navigate(event: KeyboardEvent) {
  if (event.key === 'Escape' || event.key === 'Tab') {
    if (event.key === 'Escape') event.preventDefault()
    emit('close', true)
    return
  }
  if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) return
  event.preventDefault()
  const buttons = items()
  if (!buttons.length) return
  const current = buttons.findIndex((button) => button === document.activeElement)
  const offset = event.key === 'ArrowDown' ? 1 : -1
  const index = event.key === 'Home' ? 0 : event.key === 'End' ? buttons.length - 1 : (current + offset + buttons.length) % buttons.length
  buttons[index]?.focus()
}

function outside(event: PointerEvent) {
  const target = event.target as Node
  if (!menu.value?.contains(target) && !props.trigger.contains(target)) emit('close', false)
}
function resize() { emit('close', false) }

watch(() => [props.table, props.x, props.y], position)
onMounted(() => {
  void position()
  document.addEventListener('pointerdown', outside)
  window.addEventListener('resize', resize)
})
onUnmounted(() => {
  document.removeEventListener('pointerdown', outside)
  window.removeEventListener('resize', resize)
})
</script>

<template>
  <Teleport to="body">
    <div ref="menu" class="table-context-menu" role="menu" :aria-label="t('tableActions', { name: table.name })" :style="location" @keydown="navigate" @contextmenu.prevent>
      <div v-for="(group, index) in groups" :key="index" class="table-context-group" role="group">
        <button v-for="item in group" :key="item.action" type="button" role="menuitem" tabindex="-1"
          :disabled="'disabled' in item && item.disabled" :class="{ 'menu-danger': 'danger' in item && item.danger }"
          @click="emit('select', item.action)"><component :is="item.icon" :size="15" /><span>{{ t(item.label) }}</span></button>
      </div>
    </div>
  </Teleport>
</template>
