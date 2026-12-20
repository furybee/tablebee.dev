<script setup lang="ts">
import { computed, defineAsyncComponent, nextTick, onMounted, ref, shallowRef } from 'vue'
import { Pane, Splitpanes } from 'splitpanes'
import {
  AlignLeft, Braces, Cable, ChevronDown, CircleAlert, Clock3, Database, Download, ListChecks,
  PanelRight, Play, Settings, Square, Workflow, Table2, Unplug, X,
} from '@lucide/vue'
import ExplainPlan from './components/ExplainPlan.vue'
import QueryFavorites from './components/QueryFavorites.vue'
import QueryParameters from './components/QueryParameters.vue'
import SchemaDialog from './components/SchemaDialog.vue'
import ChangesPanel from './components/ChangesPanel.vue'
import ConnectionDialog from './components/ConnectionDialog.vue'
import ConnectionSidebar from './components/ConnectionSidebar.vue'
import DatabaseDialog from './components/DatabaseDialog.vue'
import ExportDialog from './components/ExportDialog.vue'
import CsvImportDialog from './components/CsvImportDialog.vue'
import TableActionDialog from './components/TableActionDialog.vue'
import type { TableMenuAction } from './components/TableContextMenu.vue'
import QueryReview from './components/QueryReview.vue'
import QueryResults from './components/QueryResults.vue'
import RowDetails, { type SelectedRow } from './components/RowDetails.vue'
import RoutineTab from './components/RoutineTab.vue'
import SettingsPage from './components/SettingsPage.vue'
import SqlJournal from './components/SqlJournal.vue'
import TableBrowser from './components/TableBrowser.vue'
import WorkspaceTabs from './components/WorkspaceTabs.vue'
import SchemaExplorer from './components/SchemaExplorer.vue'
import icon from '../src-tauri/icons/icon.png'
import { useAppUpdater } from './app-updater'
import { useMcpEvents } from './mcp-events'
import { useExplorer } from './explorer'
import { useCsvExport } from './csv-export'
import { useWorkspaceChanges } from './workspace-changes'
import { useSqlCommands } from './sql-commands'
import { api, type Bindings, type ConnectionInfo, type DatabaseObject, type Filter, type Routine, type TableAction, type TableRef } from './api'
import { clock, duration, number, t, translatedIssue } from './i18n'
import { useSqlJournal } from './journal'
import { useConnections } from './connections'
import { databaseEngines } from './profiles'
import { useQuery } from './query'
import { useProfileWorkspaces } from './profile-workspaces'
import { reorderTabs, type Tab } from './workspace-tabs'
import { stageImportedRows } from './table-state'
import { tablePageRequest } from './table-data'

const SqlEditor = defineAsyncComponent(() => import('./components/SqlEditor.vue'))
const shortcut = /Mac/.test(navigator.platform) ? '⌘ ↵' : 'Ctrl ↵'


const settingsOpen = ref(false)
const settingsActive = ref(false)
const workspaceTabs = ref<InstanceType<typeof WorkspaceTabs>>()
const { history, addJournal, finishEntry, logRead, logAccountWrite, logSchemaWrite } = useSqlJournal()
const journalOpen = ref(false)
const editingAccounts = ref(false)
const editingSchema = ref(false)
const favoritesDialog = ref<InstanceType<typeof QueryFavorites>>()
const queryResults = ref<InstanceType<typeof QueryResults>>()
const tableBrowser = ref<InstanceType<typeof TableBrowser>>()
const rowDetailsToggle = ref<HTMLButtonElement>()
const createTableDialog = ref<InstanceType<typeof SchemaDialog>>()
const databaseDialog = ref<InstanceType<typeof DatabaseDialog>>()
const exportDialog = ref<InstanceType<typeof ExportDialog>>()
const importDialog = ref<InstanceType<typeof CsvImportDialog>>()
const tableActionDialog = ref<InstanceType<typeof TableActionDialog>>()
const importTarget = shallowRef<{ table: TableRef; sessionId: number }>()
const tableNotice = shallowRef<{ text: string; error?: boolean }>()
const createdDatabase = ref<{ sessionId: number; name: string }>()
const rightPanel = ref<'changes' | 'details'>()
const {
  tableTabs, drafts, undoTab, applying, changesApplied, changesError,
  resetReview: resetChangeReview, undoChange, removeChange, clearChanges, applyChanges,
} = useWorkspaceChanges(
  () => tabs.value, () => connection.value, () => sessionBusy.value,
  (statement, elapsed) => addJournal(statement, 'tableWrite', elapsed, 'complete'),
)
const draftedTables = computed(() => tableTabs.value.filter((tab) => tab.state.drafts.length).map((tab) => tab.table))
const appUpdater = useAppUpdater()
const {
  connection, connecting, connectError, connectionDialog, connectionLibrary, activeProfile, profileSearch,
  openConnection, connect, switchProfile, disconnect, adoptConnection, clearConnection,
} = useConnections({
  busy: () => sessionBusy.value,
  beforeChange: () => saveWorkspace(),
  onActivate: restoreWorkspace,
  onDisconnect: resetWorkspace,
  onReselect: () => explorer.showActive(),
  onSwitchError: (problem) => { explorerError.value = problem },
  onDisconnectError: (problem) => { error.value = problem },
})
const explorer = useExplorer(() => connection.value, () => sessionBusy.value)
const { sidebar, schema, objects, explorerError, schemaSwitching, loadObjects, showSidebar, toggleSidebar } = explorer
const model = useProfileWorkspaces(() => activeProfile.value, () => schema.value, history)
const { tabs, activeTab, activeEntry, activeQuery, persistTabs, saveWorkspace, rememberEditor } = model
const query = useQuery(() => activeTab.value)
const { owner, busy, cancelling, runningId } = query
const { ownsResult, status, error, isActiveRun } = query.results
const { exporting, exportStatus, startCsv, cancel: cancelExport } = useCsvExport(
  () => connection.value, () => sessionBusy.value, (problem) => { error.value = problem },
)

const {
  editor, runMenu, formatMenu, parametersDialog, queryReview, pending, explainDialog, explaining, plan, canRun,
  toggleRunMenu, requestExecution, confirmExecution, explainSql, exportQuery, showFormatError, formatSql, forgetPlan,
} = useSqlCommands(
  () => connection.value, () => schema.value, () => activeQuery.value,
  (id) => tabs.value.some((tab) => tab.id === id), () => sessionBusy.value, execute, startCsv,
)

const sessionBusy = computed<boolean>(() => busy.value || applying.value || editingAccounts.value || editingSchema.value || exporting.value || explaining.value || mcpQuery.value !== undefined || schemaSwitching.value || connecting.value || appUpdater.busy.value)
const sqlite = computed(() => connection.value?.engine === 'sqlite')
const postgres = computed(() => connection.value?.engine === 'postgres')
const mysql = computed(() => !connection.value?.engine || connection.value.engine === 'mysql')
const engineName = computed(() => databaseEngines[connection.value?.engine ?? 'mysql'])
const updateBlocked = computed(() => sessionBusy.value || !!drafts.value.length)
const sidebarSize = computed(() => sidebar.value ? 21 : 0)
const canShowRowDetails = computed(() => !!connection.value && !settingsActive.value &&
  (activeEntry.value.kind === 'sql' || (activeEntry.value.kind === 'table' && activeEntry.value.state.view === 'data')))
const rowDetailsOpen = computed(() => rightPanel.value === 'details' && canShowRowDetails.value)
const rightPanelSize = computed(() => rightPanel.value === 'changes' ? 23 : rowDetailsOpen.value ? 28 : 0)
const selectedRow = computed<SelectedRow | undefined>(() => {
  if (!rowDetailsOpen.value) return
  if (activeEntry.value.kind === 'table') return tableBrowser.value?.selectedRow
  return queryResults.value?.selectedRow
})
const elapsed = computed(() => {
  const ms = status.value?.elapsedMs ?? 0
  return ms < 1000 ? `${number.value.format(ms)} ms` : `${duration.value.format(ms / 1000)} s`
})

function openDatabaseDialog() {
  createdDatabase.value = undefined
  void databaseDialog.value?.open()
}

function openDumpDialog() {
  const info = connection.value
  if (!info || sessionBusy.value) return
  const name = info.engine === 'postgres' ? info.database : info.engine === 'sqlite' ? 'main' : schema.value
  exportDialog.value?.openDump(name || null, (objects.value?.objects ?? []).map(({ schema, name }) => ({ schema, name })))
}

function onDatabaseCreated(sessionId: number, name: string) {
  if (connection.value?.sessionId !== sessionId) return
  createdDatabase.value = { sessionId, name }
  if (!postgres.value) {
    showSidebar('databases')
    void loadObjects()
  }
}

function selectTab(id: number) {
  if (applying.value) return
  activeTab.value = id
  settingsActive.value = false
}

function openSettings() {
  if (applying.value) return
  settingsOpen.value = true
  settingsActive.value = true
  void nextTick(() => workspaceTabs.value?.focusSettings())
}

function closeSettings() {
  if (editingAccounts.value) return
  settingsOpen.value = false
  settingsActive.value = false
  workspaceTabs.value?.focusTab(activeTab.value)
}

function newTab(sql = '', name?: string) {
  if (applying.value) return
  const id = model.addQuery(sql, name)
  selectTab(id)
  void nextTick(() => workspaceTabs.value?.revealTab(id))
}

function closeTab(tab: Tab) {
  if (owner.value === tab.id || (applying.value && activeTab.value === tab.id)) return
  if (tab.kind === 'table' && tab.state.drafts.length) {
    rightPanel.value = 'changes'
    selectTab(tab.id)
    return
  }
  if (model.removeTab(tab.id)) {
    query.close(tab.id)
    forgetPlan(tab.id)
  }
}

function installAppUpdate() {
  if (updateBlocked.value) return
  persistTabs()
  void appUpdater.install()
}

function restartForUpdate() {
  if (updateBlocked.value) return
  persistTabs()
  void appUpdater.restart()
}

async function restoreWorkspace(info: ConnectionInfo, profileId: string, hadProfile: boolean, restoreSchema: boolean) {
  query.clear()
  importTarget.value = undefined
  tableNotice.value = undefined
  mcpQuery.value = undefined
  const namespace = info.schema ?? info.database
  explorer.reset(namespace)
  const lastSchema = model.restore(profileId, hadProfile)
  if (restoreSchema && lastSchema && lastSchema !== namespace) {
    await explorer.restoreSchema(info.sessionId, lastSchema)
  }
  if (connection.value !== info) return
  if (restoreSchema) settingsActive.value = false
  if (drafts.value.length) rightPanel.value = 'changes'
  else if (rightPanel.value === 'changes') rightPanel.value = undefined
  resetChangeReview()
  explorer.showActive()
  void loadObjects()
}

function resetWorkspace() {
  importTarget.value = undefined
  tableNotice.value = undefined
  mcpQuery.value = undefined
  explorer.reset()
  model.reset()
  query.clear()
  if (rightPanel.value === 'changes') rightPanel.value = undefined
  resetChangeReview()
  showSidebar('connections')
}

function openTable(table: TableRef, filters: Filter[] = []) {
  if (!applying.value) selectTab(model.addTable(table, filters))
}

function sameTable(first: TableRef, second: TableRef) {
  return first.schema === second.schema && first.name === second.name
}

function openTableView(table: TableRef, view: 'data' | 'columns' | 'diagram', newTab = false) {
  if (applying.value) return
  const id = model.addTable(table, [], newTab)
  const tab = tableTabs.value.find((entry) => entry.id === id)
  if (!tab) return
  tab.state.view = view === 'data' ? 'data' : 'structure'
  if (view !== 'data') tab.state.schemaView = view
  selectTab(id)
  void nextTick(() => workspaceTabs.value?.revealTab(id))
}

function importTab(table: TableRef) {
  const active = activeEntry.value
  return active.kind === 'table' && sameTable(active.table, table)
    ? active
    : tableTabs.value.find((tab) => sameTable(tab.table, table))
}

async function tableAction(object: DatabaseObject, action: TableMenuAction) {
  const target = connection.value
  if (!target) return
  const table = { schema: object.schema, name: object.name }
  tableNotice.value = undefined
  switch (action) {
    case 'newTab': openTableView(table, 'data', true); return
    case 'openStructure': openTableView(table, 'columns'); return
    case 'diagram': openTableView(table, 'diagram'); return
    case 'copyName':
    case 'copyDefinition': {
      if (action === 'copyDefinition' && sessionBusy.value) return
      try {
        const text = action === 'copyName' ? table.name : (await api.structure(target.sessionId, table)).ddl
        if (connection.value !== target) return
        if (!text) throw { code: 'definitionUnavailable' }
        await navigator.clipboard.writeText(text)
        if (connection.value === target) tableNotice.value = { text: t('copied') }
      } catch (problem) {
        if (connection.value === target) tableNotice.value = { text: problem instanceof Error ? t('tableClipboardError') : translatedIssue(problem), error: true }
      }
      return
    }
    case 'export': {
      if (sessionBusy.value) return
      const active = activeEntry.value
      const state = active.kind === 'table' && sameTable(active.table, table) ? active.state : undefined
      exportDialog.value?.openTable(tablePageRequest(table, state), object.kind.includes('VIEW'))
      return
    }
    case 'import':
      if (sessionBusy.value || target.readOnly || object.kind !== 'BASE TABLE') return
      importTarget.value = { table, sessionId: target.sessionId }
      await nextTick()
      if (connection.value === target) void importDialog.value?.open()
      return
    case 'clone':
    case 'truncate':
    case 'drop':
      if (sessionBusy.value || target.readOnly || (action !== 'clone' && draftedTables.value.some((entry) => sameTable(entry, table)))) return
      tableActionDialog.value?.open(table, action)
  }
}

function stageImport(rows: Record<string, string | null>[]) {
  const target = importTarget.value
  if (!target || connection.value?.sessionId !== target.sessionId || connection.value.readOnly || sessionBusy.value || drafts.value.length + rows.length > 500) return
  const id = importTab(target.table)?.id ?? model.addTable(target.table)
  const tab = tableTabs.value.find((entry) => entry.id === id)
  if (!tab || !stageImportedRows(tab.state, rows)) return
  tab.state.view = 'data'
  selectTab(id)
  showChanges()
}

function updateTableTabs(table: TableRef, dropped: boolean) {
  for (const tab of tableTabs.value) {
    if (!sameTable(tab.table, table)) continue
    if (dropped && !tab.state.drafts.length) model.removeTab(tab.id)
    else tab.revision++
  }
}

function onTableActionApplied(table: TableRef, edit: TableAction) {
  if (edit.action !== 'truncate') void loadObjects()
  if (edit.action !== 'clone') updateTableTabs(table, edit.action === 'drop')
}

function onTableCreated(table: TableRef) {
  void loadObjects()
  openTable(table)
}

function openRoutine(routine: Routine) {
  if (!applying.value) selectTab(model.addRoutine(routine))
}

function inspectRowField(column: number) {
  if (activeEntry.value.kind === 'table') tableBrowser.value?.inspectSelectedField(column)
  else queryResults.value?.inspectSelectedField(column)
}

function closeRowDetails() {
  rightPanel.value = undefined
  rowDetailsToggle.value?.focus()
}

async function execute(sql: string, tab: number, parameters?: Bindings) {
  const target = connection.value
  if (!target || !sql.trim() || sessionBusy.value) return
  const key = addJournal(sql, 'sqlQuery', null)
  const result = await query.run(sql, tab, parameters)
  finishEntry(key, result?.elapsedMs ?? null, result?.state ?? 'error')
  if (target.engine === 'sqlite' && connection.value === target && result?.sets.some((set) => !set.columns.length)) {
    void loadObjects()
    for (const table of tableTabs.value) table.revision++
  }
}

onMounted(() => void appUpdater.check(true))

const mcpQuery = useMcpEvents({
  activeSession: () => connection.value?.sessionId,
  onConnect: adoptConnection,
  onDisconnect: clearConnection,
  onDatabase: explorer.syncSchema,
  onCatalogChange: () => { void loadObjects() },
  onJournal: ({ source, statements }) => {
    for (const statement of statements) addJournal(statement.sql, source, statement.elapsedMs, statement.state, false)
  },
  onTableChange: ({ table, structure, dropped }) => {
    if (structure) void loadObjects()
    if (table) updateTableTabs(table, !!dropped)
    else for (const tab of tableTabs.value) tab.revision++
  },
})

function showChanges() {
  rightPanel.value = 'changes'
  resetChangeReview()
}

function workspaceHotkeys(event: KeyboardEvent) {
  if (event.defaultPrevented || applying.value || (!event.metaKey && !event.ctrlKey)) return
  if (event.key.toLowerCase() === 's' && drafts.value.length) {
    event.preventDefault()
    showChanges()
  } else if (event.key.toLowerCase() === 'z' && undoTab.value && !(event.target as HTMLElement).closest('input, textarea, [contenteditable]')) {
    event.preventDefault()
    undoChange()
  }
}
</script>

<template>
  <div class="workspace" @keydown="workspaceHotkeys">
    <header class="app-bar">
      <div class="brand"><img :src="icon" alt="" /><span>TableBee</span></div>
      <span class="bar-divider"></span>
      <div class="connection-indicator" :title="connection ? (sqlite ? connection.database : `${connection.user}@${connection.host}:${connection.port}`) : undefined">
        <span class="status-dot" :class="{ connected: connection }"></span>
        <span>{{ connection?.name ?? t('offline') }}</span>
        <span v-if="connection" class="protocol">{{ engineName }}</span>
        <span v-if="connection" class="environment-tag" :data-environment="connection.environment">{{ t(connection.environment) }}</span>
        <span v-if="schema && !sqlite" class="active-schema" :title="t('databaseChanged', { name: schema })">{{ schema }}</span>
        <span v-if="connection?.readOnly" class="protocol">{{ t('readOnlyProfile') }}</span>
      </div>
      <div class="bar-spacer"></div>
      <button v-if="(appUpdater.state.available || appUpdater.state.phase === 'restart') && !settingsActive" class="btn btn-xs connect-button" :title="t('updates')" @click="openSettings"><Download :size="14" /> {{ t(appUpdater.state.phase === 'restart' ? 'updateRestart' : 'updateAvailable', { version: appUpdater.state.available }) }}</button>
      <button v-if="connection" class="icon-button" :title="t('disconnect')" :aria-label="t('disconnect')" :disabled="sessionBusy" @click="disconnect"><Unplug :size="16" /></button>
    </header>

    <Splitpanes horizontal class="workspace-split">
      <Pane key="editor-work-area" :size="journalOpen ? 74 : 100" :min-size="48">
        <div class="work-area">
          <nav class="tool-rail" :aria-label="t('panels')">
            <button class="rail-button" :class="{ chosen: sidebar === 'connections' }" :title="t('connections')" :aria-label="t('connections')" :aria-expanded="sidebar === 'connections'" @click="toggleSidebar('connections')"><Cable :size="18" /></button>
            <button v-if="!sqlite" class="rail-button" :class="{ chosen: sidebar === 'databases' }" :title="t(postgres ? 'schemas' : 'databases')" :aria-label="t(postgres ? 'schemas' : 'databases')" :aria-expanded="sidebar === 'databases'" @click="toggleSidebar('databases')"><Database :size="18" /></button>
            <button class="rail-button" :class="{ chosen: sidebar === 'explorer' }" :title="t('tables')" :aria-label="t('tables')" :aria-expanded="sidebar === 'explorer'" @click="toggleSidebar('explorer')"><Table2 :size="18" /></button>
            <button v-if="!sqlite" class="rail-button" :class="{ chosen: sidebar === 'routines' }" :title="t('routines')" :aria-label="t('routines')" :aria-expanded="sidebar === 'routines'" @click="toggleSidebar('routines')"><Braces :size="18" /></button>
            <button class="rail-button rail-bottom" :class="{ chosen: settingsActive }" :title="t('settings')" :aria-label="t('settings')" :aria-pressed="settingsActive" :disabled="applying" @click="openSettings"><Settings :size="19" /></button>
          </nav>

          <Splitpanes class="main-split">
            <Pane v-if="sidebar" key="explorer-pane" :size="sidebarSize" :min-size="16" :max-size="41">
              <aside class="sidebar">
                <template v-if="sidebar === 'connections'">
                  <ConnectionSidebar v-model="connectionLibrary" v-model:search="profileSearch" :active-profile="activeProfile" :busy="sessionBusy" @create="(groupId) => openConnection(undefined, groupId)" @edit="openConnection" @select="switchProfile" />
                  <div v-if="explorerError" class="sidebar-note error-text" role="alert">{{ translatedIssue(explorerError) }}</div>
                </template>

                <SchemaExplorer
                  v-else :explorer="explorer" :connection="connection" :busy="sessionBusy" :applying="applying"
                  :profile="activeProfile" :drafted-tables="draftedTables"
                  :created-database="createdDatabase?.sessionId === connection?.sessionId ? createdDatabase?.name : undefined"
                  @connect="openConnection()" @create-table="createTableDialog?.open('createTable')"
                  @create-database="openDatabaseDialog"
                  @dump-database="openDumpDialog"
                  @open-table="openTable" @open-routine="openRoutine" @table-action="tableAction"
                />
                <p v-if="tableNotice" class="sidebar-note" :class="{ 'error-text': tableNotice.error }" :role="tableNotice.error ? 'alert' : 'status'">{{ tableNotice.text }}</p>
              </aside>
            </Pane>

            <Pane key="center-pane" :size="100 - sidebarSize - rightPanelSize" :min-size="43">
              <main class="query-main">
                <WorkspaceTabs
                  ref="workspaceTabs"
                  :tabs="tabs" :active-tab="activeTab" :running-tab="owner" :applying="applying"
                  :settings-open="settingsOpen" :settings-active="settingsActive" :editing-accounts="editingAccounts"
                  :show-favorites="!!activeProfile"
                  @select-tab="selectTab" @close-tab="closeTab" @move-tab="(source, target) => reorderTabs(tabs, source, target)"
                  @open-settings="openSettings" @close-settings="closeSettings" @open-favorites="favoritesDialog?.open()"
                  @new-query="newTab()"
                />

                <SettingsPage v-if="settingsOpen" v-show="settingsActive" v-model:applying="editingAccounts" :connection="connection" :busy="sessionBusy" :update="appUpdater.state" :update-blocked="updateBlocked" @journal="logAccountWrite" @check-update="appUpdater.check()" @install-update="installAppUpdate" @restart-update="restartForUpdate" />
                <div v-show="!settingsActive" :id="`query-panel-${activeTab}`" class="query-workspace" role="tabpanel" :aria-labelledby="`query-tab-${activeTab}`">
                  <TableBrowser v-if="activeEntry.kind === 'table' && connection" :key="activeEntry.id" ref="tableBrowser" v-model:applying-index="editingSchema" :table="activeEntry.table" :state="activeEntry.state" :session-id="connection.sessionId" :engine="connection.engine ?? 'mysql'" :busy="sessionBusy" :sqlite="sqlite" :read-only="connection.readOnly" :schema-editable="mysql" :revision="activeEntry.revision" @read="logRead" @show-changes="showChanges" @index-journal="logSchemaWrite" @reference="openTable" />
                  <RoutineTab v-else-if="activeEntry.kind === 'routine' && connection" :key="activeEntry.id" :routine="activeEntry.routine" :session-id="connection.sessionId" :tab-id="activeEntry.id" :engine="connection.engine" v-model:sql="activeEntry.sql" v-model:editor="activeEntry.editor" />
                  <Splitpanes v-else-if="activeQuery" horizontal class="query-split">
                    <Pane :size="43" :min-size="22" :max-size="76">
                      <section class="editor-panel" :aria-label="t('sqlEditor')">
                        <div v-if="activeQuery.problem" class="result-notice error-text" role="alert"><CircleAlert :size="16" /> {{ translatedIssue(activeQuery.problem) }}</div>
                        <SqlEditor :key="activeQuery.id" ref="editor" v-model="activeQuery.sql" :editor-key="activeQuery.id" :state="activeQuery.editor" :objects="objects?.objects" :engine="connection?.engine" @run="requestExecution()" @format-error="showFormatError" @snapshot="rememberEditor" />
                        <div class="query-toolbar editor-toolbar">
                          <div class="context">
                            <Database :size="14" /><span>{{ connection ? schema || connection.name : 'SQL' }}</span>
                            <span v-if="ownsResult && status && !isActiveRun" class="query-time" :title="t('executionTime')">{{ elapsed }}</span>
                          </div>
                          <div class="query-actions">
                            <details ref="formatMenu" class="toolbar-menu">
                              <summary class="btn btn-sm connect-button" :title="t('formatSql')"><AlignLeft :size="15" /> {{ t('formatSql') }} <ChevronDown :size="12" /></summary>
                              <div class="toolbar-popover menu-popover">
                                <button type="button" @click="formatSql(false)">{{ t('formatSelection') }}</button>
                                <button type="button" @click="formatSql(true)">{{ t('formatAll') }}</button>
                              </div>
                            </details>
                            <button v-if="busy" class="btn btn-sm stop-button" :disabled="runningId === undefined || cancelling" @click="query.cancel"><Square :size="13" /> {{ t(cancelling ? 'cancelling' : 'stop') }}</button>
                            <div v-else class="run-control">
                              <button class="btn btn-primary btn-sm run-button" :disabled="!canRun" :title="t('runCurrent')" @click="requestExecution()"><Play :size="14" fill="currentColor" /> {{ t('execute') }} <kbd>{{ shortcut }}</kbd></button>
                              <details ref="runMenu" class="toolbar-menu run-menu">
                                <summary class="btn btn-sm btn-primary run-options" :aria-disabled="!canRun" @click.prevent="toggleRunMenu" :aria-label="t('executeOptions')" :title="t('executeOptions')"><ChevronDown :size="14" /></summary>
                                <div class="toolbar-popover menu-popover">
                                  <button type="button" :disabled="!canRun" @click="requestExecution(activeQuery.sql)"><Play :size="14" /> {{ t('executeScript') }}</button>
                                  <button type="button" :disabled="!canRun" @click="explainSql"><Workflow :size="14" /> {{ t('explainPlan') }}</button>
                                  <button v-if="mysql" type="button" :disabled="!canRun" @click="exportQuery"><Download :size="14" /> {{ t('exportQuery') }}</button>
                                </div>
                              </details>
                            </div>
                          </div>
                        </div>
                      </section>
                    </Pane>
                    <Pane :size="57">
                      <QueryResults ref="queryResults" :result="query.results" :tab-id="activeTab" :connected="!!connection" :export-blocked="sessionBusy" @export="startCsv" />
                    </Pane>
                  </Splitpanes>
                </div>
              </main>
            </Pane>
            <Pane v-if="rightPanelSize" key="right-pane" :size="rightPanelSize" :min-size="20" :max-size="41">
              <RowDetails v-if="rowDetailsOpen" :key="activeTab" :row="selectedRow" @close="closeRowDetails" @inspect="inspectRowField" />
              <ChangesPanel v-else :drafts="drafts" :undoable="!!undoTab" :applying="applying" :disabled="sessionBusy || !connection || !!connection.readOnly" :error="changesError" :applied="changesApplied" @undo="undoChange" @clear="clearChanges" @remove="removeChange" @close="rightPanel = undefined" @apply="applyChanges" />
            </Pane>
          </Splitpanes>
          <nav class="tool-rail right-rail" :aria-label="t('reviewPanels')">
            <button v-if="canShowRowDetails" ref="rowDetailsToggle" type="button" class="rail-button" :class="{ chosen: rowDetailsOpen }" :title="t('rowDetails')" :aria-label="t('rowDetails')" :aria-expanded="rowDetailsOpen" :aria-controls="rowDetailsOpen ? 'row-details-panel' : undefined" :disabled="applying" @click="rightPanel = rowDetailsOpen ? undefined : 'details'"><PanelRight :size="18" /></button>
            <button class="rail-button" :class="{ chosen: rightPanel === 'changes' }" :title="t('staged')" :aria-label="drafts.length ? t('stagedCount', { count: number.format(drafts.length) }) : t('staged')" :aria-expanded="rightPanel === 'changes'" :disabled="applying" @click="rightPanel = rightPanel === 'changes' ? undefined : 'changes'"><ListChecks :size="18" /><small v-if="drafts.length" class="rail-count" aria-hidden="true">{{ drafts.length > 99 ? '99+' : number.format(drafts.length) }}</small></button>
            <button class="rail-button rail-bottom" :class="{ chosen: journalOpen }" :title="t('journal')" :aria-label="t('journal')" :aria-expanded="journalOpen" @click="journalOpen = !journalOpen"><Clock3 :size="18" /></button>
          </nav>
        </div>
      </Pane>
      <Pane v-if="journalOpen" key="journal-pane" :size="26" :min-size="15" :max-size="52">
        <SqlJournal :entries="history" @clear="history = []" @close="journalOpen = false" @restore="newTab" />
      </Pane>
    </Splitpanes>

    <footer class="status-bar">
      <span><span class="status-dot" :class="{ connected: connection }"></span>{{ connection ? t('connected', { engine: engineName, version: connection.version }) : t('disconnected') }}</span>
      <span v-if="connection && sqlite" class="status-file" :title="connection.database">{{ connection.database }}</span>
      <span v-else-if="connection">{{ connection.tls ? 'TLS' : 'TCP' }} · {{ connection.host }}:{{ connection.port }}</span>
      <span class="bar-spacer"></span>
      <span v-if="exportStatus" role="status">{{ exportStatus.issue ? translatedIssue(exportStatus.issue)
        : exportStatus.pages != null ? t(exportStatus.state === 'running' ? 'exportPages' : 'exportFinished', { count: number.format(exportStatus.pages) })
        : exportStatus.bytes != null ? t(exportStatus.state === 'running' ? 'exportBytes' : 'exportFinished', { count: number.format(exportStatus.bytes) })
        : t(exportStatus.state === 'running' ? 'exportWriting' : 'exportDone', { count: number.format(exportStatus.rows) }) }}<template v-if="exportStatus.state === 'complete' && exportStatus.containsPreviews"> · {{ t('exportContainsPreviews') }}</template></span>
      <button v-if="exportStatus?.state === 'running'" class="icon-button footer-stop" :title="t('cancel')" :aria-label="t('cancel')" @click="cancelExport"><Square :size="13" /></button>
      <button v-else-if="exportStatus" class="icon-button footer-stop" :title="t('close')" :aria-label="t('close')" @click="exportStatus = undefined"><X :size="13" /></button>
      <span v-if="busy || mcpQuery !== undefined">{{ t('queryRunning') }}</span>
      <button v-if="mcpQuery !== undefined" class="icon-button footer-stop" :title="t('stop')" :aria-label="t('stop')" @click="api.cancel(mcpQuery).catch((problem) => error = problem)"><Square :size="13" /></button>
      <button v-if="busy && (!activeQuery || settingsActive)" class="icon-button footer-stop" :title="t('stop')" :aria-label="t('stop')" :disabled="runningId === undefined || cancelling" @click="query.cancel"><Square :size="13" /></button>
    </footer>
    <QueryReview ref="queryReview" :connection="pending?.connection" :database="pending?.schema" :sql="pending?.sql ?? ''" :wide-write="pending?.wideWrite ?? false" @confirm="confirmExecution" @dismiss="pending = undefined" />
    <QueryParameters ref="parametersDialog" />
    <ExplainPlan ref="explainDialog" :current="plan?.current" :previous="plan?.previous" />
    <QueryFavorites v-if="activeProfile" ref="favoritesDialog" :profile="activeProfile" :sql="activeQuery?.sql" @open="newTab" />
    <SchemaDialog v-if="connection && mysql && schema" ref="createTableDialog" v-model:applying="editingSchema" :session-id="connection.sessionId" :schema="schema" :busy="sessionBusy || !!connection.readOnly" @refresh="onTableCreated" @journal="logSchemaWrite" />
    <DatabaseDialog v-if="connection && !sqlite" ref="databaseDialog" v-model:applying="editingSchema" :connection="connection" :busy="sessionBusy" @created="onDatabaseCreated" @journal="logSchemaWrite" />
    <ExportDialog v-if="connection" ref="exportDialog" :engine="connection.engine ?? 'mysql'" @export="startCsv" />
    <CsvImportDialog v-if="importTarget && connection?.sessionId === importTarget.sessionId" :key="JSON.stringify(importTarget)" ref="importDialog"
      :session-id="importTarget.sessionId" :table="importTarget.table" :busy="sessionBusy || !!connection?.readOnly"
      :capacity="500 - drafts.length" @stage="stageImport" />
    <TableActionDialog v-if="connection" :key="connection.sessionId" ref="tableActionDialog" v-model:applying="editingSchema"
      :session-id="connection.sessionId" :busy="sessionBusy || !!connection.readOnly" @journal="logSchemaWrite" @applied="onTableActionApplied" />
    <ConnectionDialog ref="connectionDialog" :connecting="connecting" :error="connectError ? translatedIssue(connectError) : ''" @submit="connect" @clear-error="connectError = undefined" />
  </div>
</template>
