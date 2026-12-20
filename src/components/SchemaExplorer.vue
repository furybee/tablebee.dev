<script setup lang="ts">
import { computed, ref, shallowRef, watch } from 'vue'
import { Braces, Cable, ChevronDown, ChevronRight, Database, DatabasePlus, Download, ListTree, MoreHorizontal, Pin, Plus, RefreshCw, Search, Table2 } from '@lucide/vue'
import type { ConnectionInfo, DatabaseObject, Routine, TableRef } from '../api'
import type { Explorer } from '../explorer'
import { t, translatedIssue } from '../i18n'
import TableContextMenu, { type TableMenuAction } from './TableContextMenu.vue'

const props = defineProps<{ explorer: Explorer; connection?: ConnectionInfo; busy: boolean; applying: boolean; createdDatabase?: string; profile?: string; draftedTables: TableRef[] }>()
const postgres = computed(() => props.connection?.engine === 'postgres')
const canCreateTable = computed(() => !!props.connection && (!props.connection.engine || props.connection.engine === 'mysql'))
const emit = defineEmits<{
  connect: []
  'create-database': []
  'dump-database': []
  'create-table': []
  'open-table': [table: TableRef]
  'open-routine': [routine: Routine]
  'table-action': [table: DatabaseObject, action: TableMenuAction]
}>()
const {
  sidebar, schema, objects, explorerError, explorerBusy, schemaSwitching, search,
  matchingDatabases, matchingRoutines, matchingObjects, expandedTable, browserColumns, browserError,
  showSidebar, showColumns, loadObjects, changeSchema,
} = props.explorer

const context = shallowRef<{ table: DatabaseObject; trigger: HTMLElement; x: number; y: number }>()
const pins = ref<string[]>([])
const storageKey = computed(() => 'tablebee.pinned-tables.' + props.profile)
const tableKey = ({ schema, name }: TableRef) => JSON.stringify([schema, name])
const pinned = (table: TableRef) => pins.value.includes(tableKey(table))
const visibleObjects = computed(() => {
  const keys = new Set(pins.value)
  return keys.size ? [...matchingObjects.value].sort((a, b) => Number(keys.has(tableKey(b))) - Number(keys.has(tableKey(a)))) : matchingObjects.value
})
const hasDrafts = computed(() => {
  const target = context.value?.table
  return !!target && props.draftedTables.some((table) => tableKey(table) === tableKey(target))
})

watch(() => props.profile, (profile) => {
  pins.value = []
  if (!profile) return
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(storageKey.value) ?? '[]')
    if (Array.isArray(saved)) pins.value = saved.filter((entry) => typeof entry === 'string').slice(0, 2000)
  } catch { /* Local preferences are optional. */ }
}, { immediate: true })

function togglePin(table: TableRef) {
  if (!props.profile) return
  const key = tableKey(table)
  pins.value = pinned(table) ? pins.value.filter((entry) => entry !== key) : [key, ...pins.value].slice(0, 2000)
  try { localStorage.setItem(storageKey.value, JSON.stringify(pins.value)) } catch { /* Local preferences are optional. */ }
}

function closeContext(restoreFocus = false) {
  if (restoreFocus) context.value?.trigger.focus({ preventScroll: true })
  context.value = undefined
}

function openContext(event: MouseEvent | KeyboardEvent, table: DatabaseObject) {
  const isPointer = event instanceof MouseEvent && event.type === 'contextmenu' && (event.clientX || event.clientY)
  const target = event.currentTarget as HTMLElement
  const trigger = target.querySelector<HTMLElement>('.object-button') ?? target
  const box = target.getBoundingClientRect()
  const x = isPointer ? event.clientX : box.left
  const y = isPointer ? event.clientY : box.bottom + 3
  context.value = { table, trigger, x, y }
}

function keyboardContext(event: KeyboardEvent, table: DatabaseObject) {
  if (event.key !== 'ContextMenu' && !(event.shiftKey && event.key === 'F10')) return
  event.preventDefault()
  openContext(event, table)
}

function tableAction(action: TableMenuAction) {
  const table = context.value?.table
  closeContext(true)
  if (!table) return
  if (action === 'pin') togglePin(table)
  else if (action === 'preview') void showColumns(table)
  else if (action === 'create') emit('create-table')
  else emit('table-action', table, action)
}

watch([sidebar, schema, matchingObjects, () => props.connection?.sessionId], () => closeContext())
</script>

<template>
  <div class="section-bar explorer-section-bar">
    <h2>{{ t(sidebar === 'databases' ? (postgres ? 'schemas' : 'databases') : sidebar === 'routines' ? 'routines' : 'tables') }}</h2>
    <button v-if="canCreateTable && schema && sidebar === 'explorer'" class="icon-button" :title="t('createTable')" :aria-label="t('createTable')" :disabled="busy || connection?.readOnly" @click="emit('create-table')"><Plus :size="16" /></button>
    <button v-if="connection && connection.engine !== 'sqlite'" class="icon-button" :title="t('createDatabase')" :aria-label="t('createDatabase')" :disabled="busy || connection.readOnly" @click="emit('create-database')"><DatabasePlus :size="16" /></button>
    <button v-if="connection && (sidebar === 'databases' && (schema || postgres) || connection.engine === 'sqlite' && sidebar === 'explorer')" class="icon-button" :title="t('dumpDatabase')" :aria-label="t('dumpDatabase')" :disabled="busy" @click="emit('dump-database')"><Download :size="15" /></button>
    <button v-if="connection" class="icon-button" :title="t('refreshSchema')" :aria-label="t('refreshSchema')" :disabled="explorerBusy || schemaSwitching" @click="loadObjects"><RefreshCw :size="15" /></button>
  </div>
  <div v-if="!connection" class="sidebar-empty">
    <div class="sidebar-empty-icon"><Database :size="19" /></div>
    <p>{{ t('noConnections') }}</p>
    <button class="btn btn-sm connect-button" @click="emit('connect')"><Cable :size="15" /> {{ t('connectDatabase') }}</button>
  </div>
  <template v-else>
    <div class="explorer-fields">
      <button v-if="sidebar !== 'databases' && connection.engine !== 'sqlite'" class="active-database-button" :title="t(postgres ? 'postgresSchema' : 'activeSchema')" @click="showSidebar('databases')"><Database :size="14" /><span>{{ schema || t(postgres ? 'chooseSchema' : 'chooseDatabase') }}</span><ChevronDown :size="13" /></button>
      <label class="search-field">
        <Search :size="14" /><input v-model="search" type="search" :placeholder="t(sidebar === 'databases' ? (postgres ? 'filterSchemas' : 'filterDatabases') : sidebar === 'routines' ? 'filterRoutines' : 'filterTables')" :aria-label="t(sidebar === 'databases' ? (postgres ? 'filterSchemas' : 'filterDatabases') : sidebar === 'routines' ? 'filterRoutines' : 'filterTables')" />
      </label>
    </div>
    <p v-if="createdDatabase" class="sidebar-note database-created" role="status">{{ t('databaseCreated', { name: createdDatabase }) }}</p>
    <div v-if="explorerError" class="sidebar-note error-text" role="alert">{{ translatedIssue(explorerError) }}</div>
    <div v-else-if="explorerBusy || schemaSwitching" class="sidebar-note" role="status">{{ t('loadingSchema') }}</div>
    <template v-else-if="sidebar === 'databases'">
      <p v-if="!matchingDatabases.length" class="sidebar-note">{{ t('noMatches') }}</p>
      <ul v-else class="object-list">
        <li v-for="name in matchingDatabases" :key="name"><button class="object-button" :class="{ 'object-active': schema === name }" :disabled="busy" @click="changeSchema(name)"><Database :size="14" /><span>{{ name }}</span></button></li>
      </ul>
    </template>
    <template v-else-if="sidebar === 'routines'">
      <p v-if="!matchingRoutines.length" class="sidebar-note">{{ t(search ? 'noMatches' : 'noRoutines') }}</p>
      <ul v-else class="object-list">
        <li v-for="routine in matchingRoutines" :key="routine.oid ?? `${routine.kind}:${routine.name}`"><button class="object-button" :title="`${routine.schema}.${routine.name}`" @click="emit('open-routine', routine)"><Braces :size="14" /><span>{{ routine.name }}</span><small>{{ t(routine.kind === 'FUNCTION' ? 'function' : 'procedure') }}</small></button></li>
      </ul>
    </template>
    <template v-else>
      <p v-if="!matchingObjects.length" class="sidebar-note">{{ t(search ? 'noMatches' : 'noTables') }}</p>
      <ul v-else class="object-list" @scroll="closeContext()">
        <li v-for="object in visibleObjects" :key="object.name">
          <div class="profile-item table-explorer-row" :class="{ 'table-menu-open': context?.table === object }" @contextmenu.prevent="openContext($event, object)">
            <button class="icon-button object-disclosure" :title="t('columns')" :aria-label="`${t('columns')} · ${object.name}`" :aria-expanded="expandedTable === object" @click="showColumns(object)"><ChevronDown v-if="expandedTable === object" :size="13" /><ChevronRight v-else :size="13" /></button>
            <button class="object-button" :disabled="applying" :title="[object.schema + '.' + object.name, object.engine, object.collation].filter(Boolean).join(' · ')" @click="emit('open-table', object)" @keydown="keyboardContext($event, object)"><component :is="object.kind === 'BASE TABLE' ? Table2 : ListTree" :size="15" /><span>{{ object.name }}</span><Pin v-if="pinned(object)" class="pinned-table-icon" :size="12" /><small v-if="object.kind.includes('VIEW')">{{ t('view') }}</small></button>
            <button type="button" class="icon-button table-menu-trigger" aria-haspopup="menu" :aria-expanded="context?.table === object" :title="t('tableActions', { name: object.name })" :aria-label="t('tableActions', { name: object.name })" @click="context?.table === object ? closeContext(true) : openContext($event, object)"><MoreHorizontal :size="16" /></button>
          </div>
          <div v-if="expandedTable === object" class="browser-columns">
            <p v-if="browserError" class="error-text">{{ translatedIssue(browserError) }}</p>
            <p v-else-if="!browserColumns">{{ t('loadingSchema') }}</p>
            <p v-else-if="!browserColumns.length">{{ t('noColumns') }}</p>
            <div v-for="column in browserColumns" :key="column.name" class="browser-column"><span>{{ column.name }}</span><small>{{ column.kind }}</small></div>
          </div>
        </li>
      </ul>
    </template>
    <TableContextMenu v-if="context" :table="context.table" :x="context.x" :y="context.y" :trigger="context.trigger" :create-table="canCreateTable"
      :busy="busy" :applying="applying" :read-only="!!connection.readOnly"
      :has-profile="!!profile" :pinned="pinned(context.table)" :has-drafts="hasDrafts"
      @close="closeContext" @select="tableAction" />
    <div v-if="objects?.limited" class="sidebar-note">{{ t('explorerLimit') }}</div>
  </template>
</template>
