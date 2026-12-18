<script setup lang="ts">
import { computed } from 'vue'
import { Braces, Cable, ChevronDown, ChevronRight, Database, DatabasePlus, Download, ListTree, Plus, RefreshCw, Search, Table2 } from '@lucide/vue'
import type { ConnectionInfo, Routine, TableRef } from '../api'
import type { Explorer } from '../explorer'
import { t, translatedIssue } from '../i18n'

const props = defineProps<{ explorer: Explorer; connection?: ConnectionInfo; busy: boolean; applying: boolean; createdDatabase?: string }>()
const postgres = computed(() => props.connection?.engine === 'postgres')
const emit = defineEmits<{
  connect: []
  'create-database': []
  'dump-database': []
  'create-table': []
  'open-table': [table: TableRef]
  'open-routine': [routine: Routine]
}>()
const {
  sidebar, schema, objects, explorerError, explorerBusy, schemaSwitching, search,
  matchingDatabases, matchingRoutines, matchingObjects, expandedTable, browserColumns, browserError,
  showSidebar, showColumns, loadObjects, changeSchema,
} = props.explorer
</script>

<template>
  <div class="section-bar explorer-section-bar">
    <h2>{{ t(sidebar === 'databases' ? (postgres ? 'schemas' : 'databases') : sidebar === 'routines' ? 'routines' : 'tables') }}</h2>
    <button v-if="connection && (!connection.engine || connection.engine === 'mysql') && schema && sidebar === 'explorer'" class="icon-button" :title="t('createTable')" :aria-label="t('createTable')" :disabled="busy || connection.readOnly" @click="emit('create-table')"><Plus :size="16" /></button>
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
      <ul v-else class="object-list">
        <li v-for="object in matchingObjects" :key="object.name">
          <div class="profile-item">
            <button class="icon-button object-disclosure" :title="t('columns')" :aria-label="`${t('columns')} · ${object.name}`" :aria-expanded="expandedTable === object" @click="showColumns(object)"><ChevronDown v-if="expandedTable === object" :size="13" /><ChevronRight v-else :size="13" /></button>
            <button class="object-button" :disabled="applying" :title="[object.schema + '.' + object.name, object.engine, object.collation].filter(Boolean).join(' · ')" @click="emit('open-table', object)"><component :is="object.kind === 'VIEW' ? ListTree : Table2" :size="15" /><span>{{ object.name }}</span><small v-if="object.kind === 'VIEW'">{{ t('view') }}</small></button>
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
    <div v-if="objects?.limited" class="sidebar-note">{{ t('explorerLimit') }}</div>
  </template>
</template>
