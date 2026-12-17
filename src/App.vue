<script setup lang="ts">
import { computed, defineAsyncComponent, nextTick, onMounted, onUnmounted, ref, shallowRef, watch } from 'vue'
import { isTauri } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { Pane, Splitpanes } from 'splitpanes'
import {
  AlignLeft, Bookmark, Braces, Cable, ChevronDown, ChevronLeft, ChevronRight, CircleAlert, Clock3, Database, Download, ListChecks,
  ListTree, PanelRight, Play, Plus, RefreshCw, Search, Settings, Square, Workflow, Table2, Terminal, Unplug, X,
} from '@lucide/vue'
import CellInspector from './components/CellInspector.vue'
import ExplainPlan from './components/ExplainPlan.vue'
import QueryFavorites from './components/QueryFavorites.vue'
import QueryParameters from './components/QueryParameters.vue'
import SchemaDialog from './components/SchemaDialog.vue'
import ChangesPanel from './components/ChangesPanel.vue'
import ConnectionDialog from './components/ConnectionDialog.vue'
import ConnectionSidebar from './components/ConnectionSidebar.vue'
import QueryReview from './components/QueryReview.vue'
import ResultGrid from './components/ResultGrid.vue'
import RowDetails, { type SelectedRow } from './components/RowDetails.vue'
import RoutineTab from './components/RoutineTab.vue'
import SettingsPage from './components/SettingsPage.vue'
import SqlJournal from './components/SqlJournal.vue'
import TableBrowser from './components/TableBrowser.vue'
import type { AccountStatement } from './accounts'
import icon from '../src-tauri/icons/icon.png'
import { useAppUpdater } from './app-updater'
import { api, PAGE_ROWS, type Bindings, type Column, type ConnectionInfo, type ConnectionInput, type DatabaseObject, type ExportSource, type ExportStatus, type Filter, type IndexOutcome, type Issue, type ObjectList, type Routine, type TablePage, type TableRef } from './api'
import { dismissDetails } from './details-menu'
import type { EditorSnapshot } from './editor-state'
import type { CellPosition } from './grid-transfer'
import { clock, duration, number, t, translatedIssue } from './i18n'
import type { JournalEntry } from './journal'
import { matchesName, newProfileId, readConnectionLibrary, storeConnectionLibrary, type Profile } from './profiles'
import { useQuery } from './query'
import { namedParameters, reviewSql } from './sql'
import { persistWorkspace, restoreSavedWorkspace, type SavedTab } from './workspace-storage'
import { createTableState, replaceDrafts, type TableState } from './table-state'

const SqlEditor = defineAsyncComponent(() => import('./components/SqlEditor.vue'))
const shortcut = /Mac/.test(navigator.platform) ? '⌘ ↵' : 'Ctrl ↵'

interface BaseTab { id: number; name?: string }
interface QueryTab extends BaseTab { kind: 'sql'; sql: string; editor?: EditorSnapshot; problem?: Issue }
interface DataTab extends BaseTab { kind: 'table'; table: TableRef; state: TableState; revision: number }
interface FunctionTab extends BaseTab { kind: 'routine'; routine: Routine; sql: string; editor?: EditorSnapshot }
type Tab = QueryTab | DataTab | FunctionTab
type SidebarPanel = 'connections' | 'databases' | 'explorer' | 'routines'

interface ProfileWorkspace { tabs: Tab[]; activeTab: number; history: JournalEntry[]; schema: string }

const connection = shallowRef<ConnectionInfo>()
const connecting = ref(false)
const connectError = shallowRef<unknown>()
const connectionDialog = ref<InstanceType<typeof ConnectionDialog>>()
const editor = ref<InstanceType<typeof SqlEditor>>()
const sidebar = ref<SidebarPanel | undefined>('connections')
const connectionLibrary = shallowRef(readConnectionLibrary())
watch(connectionLibrary, storeConnectionLibrary, { flush: 'sync' })
const profiles = computed(() => connectionLibrary.value.profiles)
const activeProfile = ref<string>()
const profileWorkspaces = new Map<string, ProfileWorkspace>()
const profileSearch = ref('')
let newConnectionGroup: string | undefined
const queryReview = ref<InstanceType<typeof QueryReview>>()
const pending = shallowRef<{ connection: ConnectionInfo; schema: string; sql: string; tab: number; wideWrite: boolean; parameters?: Bindings }>()

const objects = shallowRef<ObjectList>()
const schema = ref('')
const schemaSwitching = ref(false)
const search = ref('')
const explorerBusy = ref(false)
const explorerError = shallowRef<unknown>()
let explorerCall = 0
const expandedTable = shallowRef<TableRef>()
const browserColumns = shallowRef<Column[]>()
const browserError = shallowRef<unknown>()

let tabSequence = 1
let historySequence = 0
const tabs = ref<Tab[]>([{ kind: 'sql', id: tabSequence, sql: 'SELECT 1 AS test;' }])
const activeTab = ref(tabSequence)
const settingsOpen = ref(false)
const settingsActive = ref(false)
const settingsTab = ref<HTMLButtonElement>()
const draggingTab = ref<number>()
const activeEntry = computed(() => tabs.value.find((tab) => tab.id === activeTab.value)!)
const activeQuery = computed(() => activeEntry.value.kind === 'sql' ? activeEntry.value : undefined)
const history = shallowRef<JournalEntry[]>([])
const journalOpen = ref(false)
const applying = ref(false)
const editingAccounts = ref(false)
const editingIndex = ref(false)
const exporting = ref(false)
const explaining = ref(false)
const exportStatus = shallowRef<ExportStatus>()
const parametersDialog = ref<InstanceType<typeof QueryParameters>>()
const favoritesDialog = ref<InstanceType<typeof QueryFavorites>>()
const explainDialog = ref<InstanceType<typeof ExplainPlan>>()
const plan = shallowRef<{ current: unknown; previous?: unknown }>()
const plans = new Map<number, unknown>()
const resultInspector = ref<InstanceType<typeof CellInspector>>()
const tableBrowser = ref<InstanceType<typeof TableBrowser>>()
const resultSelection = ref<CellPosition | null>(null)
const rowDetailsToggle = ref<HTMLButtonElement>()
const createTableDialog = ref<InstanceType<typeof SchemaDialog>>()
const mcpQuery = ref<number>()
const rightPanel = ref<'changes' | 'details'>()
const changesApplied = ref(false)
const changesError = shallowRef<unknown>()
const tableTabs = computed(() => tabs.value.filter((tab): tab is DataTab => tab.kind === 'table'))
const drafts = computed(() => tableTabs.value
  .flatMap((tab) => tab.state.drafts.map((draft) => ({ tabId: tab.id, table: tab.table, draft })))
  .sort((left, right) => left.draft.order - right.draft.order))
const undoTab = computed(() => tableTabs.value.reduce<DataTab | undefined>((latest, tab) => {
  const change = tab.state.undo.at(-1)
  if (change && change.order > (latest?.state.undo.at(-1)?.order ?? 0)) return tab
  return latest
}, undefined))

const runMenu = ref<HTMLDetailsElement>()
const formatMenu = ref<HTMLDetailsElement>()
dismissDetails(runMenu, formatMenu)
const query = useQuery(() => activeTab.value)
const appUpdater = useAppUpdater()
const { id, owner, ownsResult, status, set, setIndex, page, pageCount, rows, error, busy, cancelling, isActiveRun, runningId, sort, sorting } = query
const firstRow = computed(() => page.value * PAGE_ROWS)

const sessionBusy = computed(() => busy.value || applying.value || editingAccounts.value || editingIndex.value || exporting.value || explaining.value || mcpQuery.value !== undefined || schemaSwitching.value || connecting.value || appUpdater.busy.value)
const updateBlocked = computed(() => sessionBusy.value || !!drafts.value.length)
const sidebarSize = computed(() => sidebar.value ? 21 : 0)
const canShowRowDetails = computed(() => !!connection.value && !settingsActive.value &&
  (activeEntry.value.kind === 'sql' || (activeEntry.value.kind === 'table' && activeEntry.value.state.view === 'data')))
const rowDetailsOpen = computed(() => rightPanel.value === 'details' && canShowRowDetails.value)
const rightPanelSize = computed(() => rightPanel.value === 'changes' ? 23 : rowDetailsOpen.value ? 28 : 0)
const selectedRow = computed<SelectedRow | undefined>(() => {
  if (!rowDetailsOpen.value) return
  if (activeEntry.value.kind === 'table') return tableBrowser.value?.selectedRow
  const position = resultSelection.value
  const columns = set.value?.columns
  if (!position || !columns) return
  const values = rows.value[position.row]
  if (values) return { columns, values, number: firstRow.value + position.row + 1, column: position.column }
})
const matchingObjects = computed(() => objects.value?.objects.filter((object) => matchesName(object.name, search.value)) ?? [])
const matchingDatabases = computed(() => objects.value?.schemas.filter((name) => matchesName(name, search.value)) ?? [])
const matchingRoutines = computed(() => objects.value?.routines.filter((routine) => matchesName(routine.name, search.value)) ?? [])
const lastRow = computed(() => Math.min(set.value?.rowCount ?? 0, firstRow.value + PAGE_ROWS))
watch([activeTab, id, setIndex, page, sort], () => { resultSelection.value = null })
const canRun = computed(() => Boolean(connection.value && !sessionBusy.value && activeQuery.value?.sql.trim()))
const elapsed = computed(() => {
  const ms = status.value?.elapsedMs ?? 0
  return ms < 1000 ? `${number.value.format(ms)} ms` : `${duration.value.format(ms / 1000)} s`
})
const pagingLabel = computed(() => {
  const count = set.value?.rowCount ?? 0
  const key = isActiveRun.value
    ? (count === 1 ? 'receivedRowRange' : 'receivedRowsRange')
    : (count === 1 ? 'rowRange' : 'rowsRange')
  return t(key, {
    first: number.value.format(firstRow.value + 1),
    last: number.value.format(lastRow.value),
    count: number.value.format(count),
  })
})

function tabLabel(tab: Tab) {
  return tab.name ?? t('queryTab', { number: tab.id })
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
  void nextTick(() => settingsTab.value?.focus())
}

function closeSettings() {
  if (editingAccounts.value) return
  settingsOpen.value = false
  settingsActive.value = false
  document.getElementById(`query-tab-${activeTab.value}`)?.focus()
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

function newTab(sql = '', name?: string) {
  if (applying.value) return
  const tab: QueryTab = { kind: 'sql', id: ++tabSequence, sql, name }
  tabs.value.push(tab)
  selectTab(tab.id)
  void nextTick(() => document.getElementById(`query-tab-${tab.id}`)?.scrollIntoView({ block: 'nearest', inline: 'nearest' }))
}

function closeTab(tab: Tab) {
  if (owner.value === tab.id || (applying.value && activeTab.value === tab.id)) return
  if (tab.kind === 'table' && tab.state.drafts.length) {
    rightPanel.value = 'changes'
    selectTab(tab.id)
    return
  }
  const position = tabs.value.indexOf(tab)
  if (position === -1) return
  query.close(tab.id)
  plans.delete(tab.id)
  tabs.value.splice(position, 1)
  if (tabs.value.length === 0) tabs.value.push({ kind: 'sql', id: ++tabSequence, sql: '' })
  if (activeTab.value === tab.id) activeTab.value = tabs.value[Math.max(0, position - 1)].id
}

function startTabDrag(tab: Tab, event: DragEvent) {
  draggingTab.value = tab.id
  if (event.dataTransfer) {
    event.dataTransfer.effectAllowed = 'move'
    event.dataTransfer.setData('text/plain', tabLabel(tab))
  }
}

function moveTab(target: Tab) {
  const index = tabs.value.findIndex((tab) => tab.id === draggingTab.value)
  const destination = tabs.value.indexOf(target)
  draggingTab.value = undefined
  if (index < 0 || index === destination) return
  const [moved] = tabs.value.splice(index, 1)
  tabs.value.splice(destination, 0, moved)
}

function rememberEditor(id: number, snapshot: EditorSnapshot) {
  let tab = tabs.value.find((tab) => tab.id === id)
  for (const context of profileWorkspaces.values()) {
    if (tab) break
    tab = context.tabs.find((tab) => tab.id === id)
  }
  if (tab?.kind === 'sql') tab.editor = snapshot
}

function showSidebar(panel: SidebarPanel) {
  sidebar.value = panel
  search.value = ''
}

function toggleSidebar(panel: SidebarPanel) {
  if (sidebar.value === panel) sidebar.value = undefined
  else showSidebar(panel)
}

async function showColumns(object: DatabaseObject) {
  if (expandedTable.value === object) {
    expandedTable.value = undefined
    return
  }
  const sessionId = connection.value?.sessionId
  if (!sessionId) return
  expandedTable.value = object
  browserColumns.value = undefined
  browserError.value = undefined
  try {
    const columns = await api.browserColumns(sessionId, object)
    if (expandedTable.value === object && connection.value?.sessionId === sessionId) browserColumns.value = columns
  } catch (problem) {
    if (expandedTable.value === object && connection.value?.sessionId === sessionId) browserError.value = problem
  }
}

function openConnection(profile?: Profile, groupId?: string) {
  newConnectionGroup = groupId
  connectError.value = undefined
  connectionDialog.value?.open(profile)
}

function persistTabs() {
  const profile = activeProfile.value
  if (!profile) return
  let budget = 256 * 1024
  const allowed = tabs.value.slice(-40).reverse().filter((tab) => {
    if (tab.kind !== 'sql') return true
    if (tab.sql.length > budget || /\bIDENTIFIED\b|\bSET\s+PASSWORD\b/i.test(tab.sql)) return false
    budget -= tab.sql.length
    return true
  }).reverse()
  const saved: SavedTab[] = allowed.map((tab) => {
    switch (tab.kind) {
      case 'sql': return { kind: 'sql', name: tab.name, sql: tab.sql }
      case 'table': return { kind: 'table', name: tab.name, table: tab.table }
      case 'routine': return { kind: 'routine', name: tab.name, routine: tab.routine }
    }
  })
  persistWorkspace(profile, { tabs: saved, schema: schema.value, selected: Math.max(0, allowed.findIndex((tab) => tab.id === activeTab.value)) })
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

watch(() => [activeTab.value, schema.value, ...tabs.value.map((tab) => [tab.id, tab.name, tab.kind === 'sql' ? tab.sql : undefined])], (_, __, onCleanup) => {
  const timer = window.setTimeout(persistTabs, 250)
  onCleanup(() => window.clearTimeout(timer))
})
onMounted(() => window.addEventListener('beforeunload', persistTabs))
onUnmounted(() => window.removeEventListener('beforeunload', persistTabs))

function saveWorkspace() {
  if (!activeProfile.value) return
  persistTabs()
  profileWorkspaces.set(activeProfile.value, { tabs: tabs.value, activeTab: activeTab.value, history: history.value, schema: schema.value })
}

async function restoreWorkspace(info: ConnectionInfo, profileId: string, restoreSchema = true) {
  const previous = activeProfile.value
  saveWorkspace()
  query.clear()
  explorerCall++
  objects.value = undefined
  explorerError.value = undefined
  activeProfile.value = profileId
  connection.value = info
  mcpQuery.value = undefined
  schema.value = info.database
  const saved = profileWorkspaces.get(profileId)
  const stored = saved ? undefined : restoreSavedWorkspace(profileId)
  if (saved) {
    tabs.value = saved.tabs
    activeTab.value = saved.activeTab
    history.value = saved.history
  } else if (stored) {
    tabs.value = stored.tabs.map((tab): Tab => {
      const id = ++tabSequence
      switch (tab.kind) {
        case 'sql': return { ...tab, id }
        case 'table': return { ...tab, id, state: createTableState(), revision: 0 }
        case 'routine': return { ...tab, id, sql: '' }
      }
    })
    activeTab.value = tabs.value[stored.selected]?.id ?? tabs.value[0].id
    history.value = []
  } else if (previous) {
    const tab: QueryTab = { kind: 'sql', id: ++tabSequence, sql: '' }
    tabs.value = [tab]
    activeTab.value = tab.id
    history.value = []
  }
  const lastSchema = saved?.schema ?? stored?.schema
  if (restoreSchema && lastSchema && lastSchema !== info.database) {
    try {
      await api.activateDatabase(info.sessionId, lastSchema)
      schema.value = lastSchema
    } catch (problem) {
      explorerError.value = problem
    }
  }
  if (restoreSchema) settingsActive.value = false
  if (drafts.value.length) rightPanel.value = 'changes'
  else if (rightPanel.value === 'changes') rightPanel.value = undefined
  changesError.value = undefined
  changesApplied.value = false
  showSidebar(schema.value ? 'explorer' : 'databases')
  void loadObjects()
}

function rememberProfile(input: Omit<ConnectionInput, 'password'>, profileId: string, groupId?: string, rememberPassword?: boolean) {
  const { name, host, port, user, database, environment, tls, readOnly, ssh } = input
  const previous = profiles.value.find((profile) => profile.id === profileId)
  const assignedGroup = previous?.groupId ?? groupId
  const profile: Profile = { id: profileId, name, host, port, user, database, environment, tls, groupId: assignedGroup,
    readOnly, ssh, rememberPassword: rememberPassword ?? previous?.rememberPassword }
  connectionLibrary.value = { ...connectionLibrary.value, profiles: [profile, ...profiles.value.filter((item) => item.id !== profileId)] }
}

async function connect(input: ConnectionInput, profileId = newProfileId(), rememberPassword?: boolean) {
  connecting.value = true
  connectError.value = undefined
  try {
    const groupId = newConnectionGroup
    const info = await api.connect(input, profileId, rememberPassword)
    rememberProfile(input, profileId, groupId, rememberPassword)
    await restoreWorkspace(info, profileId)
    connectionDialog.value?.close()
  } catch (problem) {
    connectError.value = problem
  } finally {
    connecting.value = false
  }
}

async function switchProfile(profile: Profile) {
  if (profile.id === activeProfile.value) {
    showSidebar(schema.value ? 'explorer' : 'databases')
    return
  }
  if (sessionBusy.value) return
  connecting.value = true
  explorerError.value = undefined
  try {
    let info = await api.activateProfile(profile.id)
    if (!info && profile.rememberPassword && /Mac/.test(navigator.platform)) {
      const { name, host, port, user, database, tls, environment, readOnly, ssh } = profile
      info = await api.connect({ name, host, port, user, database, tls, environment, readOnly, ssh, password: '' }, profile.id, true)
    }
    if (info) await restoreWorkspace(info, profile.id)
    else openConnection(profile)
  } catch (problem) {
    explorerError.value = problem
    if (profile.rememberPassword) {
      openConnection(profile)
      connectError.value = problem
    }
  } finally {
    connecting.value = false
  }
}

async function disconnect() {
  try {
    await api.disconnect()
    clearConnection()
  } catch (problem) {
    error.value = problem
  }
}

function clearConnection() {
  saveWorkspace()
  explorerCall += 1
  connection.value = undefined
  mcpQuery.value = undefined
  activeProfile.value = undefined
  objects.value = undefined
  schema.value = ''
  explorerBusy.value = false
  explorerError.value = undefined
  const tab: QueryTab = { kind: 'sql', id: ++tabSequence, sql: '' }
  tabs.value = [tab]
  activeTab.value = tab.id
  history.value = []
  query.clear()
  if (rightPanel.value === 'changes') rightPanel.value = undefined
  changesError.value = undefined
  changesApplied.value = false
  showSidebar('connections')
}

async function loadObjects() {
  if (!connection.value) return
  const call = ++explorerCall
  explorerBusy.value = true
  explorerError.value = undefined
  expandedTable.value = undefined
  try {
    const next = await api.objects(schema.value || null)
    if (call === explorerCall) objects.value = next
  } catch (problem) {
    if (call === explorerCall) explorerError.value = problem
  } finally {
    if (call === explorerCall) explorerBusy.value = false
  }
}

async function changeSchema(next: string) {
  if (!connection.value || sessionBusy.value || !next) return
  if (next === schema.value) {
    showSidebar('explorer')
    return
  }
  schemaSwitching.value = true
  explorerError.value = undefined
  try {
    await api.activateDatabase(connection.value.sessionId, next)
    schema.value = next
    if (objects.value) objects.value = { ...objects.value, objects: [], routines: [] }
    showSidebar('explorer')
    await loadObjects()
  } catch (problem) {
    explorerError.value = problem
  } finally {
    schemaSwitching.value = false
  }
}

function openTable(object: TableRef, filters: Filter[] = []) {
  if (applying.value) return
  const existing = !filters.length && tabs.value.find((tab) => tab.kind === 'table' && tab.table.schema === object.schema && tab.table.name === object.name)
  if (existing) selectTab(existing.id)
  else {
    const id = ++tabSequence
    const state = createTableState()
    state.appliedFilters = filters
    if (filters.length) {
      state.filtersOpen = true
      state.filters = filters.map((filter, index) => ({ ...filter, id: index + 1, enabled: true }))
    }
    tabs.value.push({ kind: 'table', id, name: object.name, table: { schema: object.schema, name: object.name }, state, revision: 0 })
    selectTab(id)
  }
}

function onTableCreated(table: TableRef) {
  void loadObjects()
  openTable(table)
}

function openRoutine(routine: Routine) {
  if (applying.value) return
  const existing = tabs.value.find((tab) => tab.kind === 'routine' && tab.routine.schema === routine.schema && tab.routine.name === routine.name && tab.routine.kind === routine.kind)
  if (existing) selectTab(existing.id)
  else {
    const id = ++tabSequence
    tabs.value.push({ kind: 'routine', id, name: routine.name, routine, sql: '' })
    selectTab(id)
  }
}

async function readBindings(sql: string): Promise<Bindings | null | undefined> {
  const names = namedParameters(sql)
  if (!names.length) return undefined
  return await parametersDialog.value?.open(names) ?? null
}

async function requestExecution(sql?: string) {
  const target = connection.value
  const activeSchema = schema.value
  if (!target || !activeQuery.value || !canRun.value) return
  const tab = activeQuery.value
  const selected = sql ?? editor.value?.selectedSql()
  if (selected === undefined) {
    tab.problem = { code: 'editorUnavailable' }
    return
  }
  tab.problem = undefined
  runMenu.value?.removeAttribute('open')
  const review = reviewSql(selected)
  if (review.problem) {
    tab.problem = { code: review.problem }
    return
  }
  const parameters = await readBindings(selected)
  if (parameters === null || connection.value !== target || schema.value !== activeSchema || activeQuery.value?.id !== tab.id) return
  if (review.confirmation) {
    pending.value = { connection: target, schema: activeSchema, sql: selected, tab: tab.id, wideWrite: review.wideWrite, parameters }
    queryReview.value?.open()
    return
  }
  await execute(selected, tab.id, parameters)
}

function confirmExecution() {
  const approved = pending.value
  pending.value = undefined
  if (approved && connection.value === approved.connection && schema.value === approved.schema && tabs.value.some((tab) => tab.id === approved.tab)) {
    void execute(approved.sql, approved.tab, approved.parameters)
  }
}

async function explainSql() {
  const target = connection.value
  const tab = activeQuery.value
  const activeSchema = schema.value
  const sql = editor.value?.selectedSql()
  if (!target || !tab || !sql || sessionBusy.value) return
  runMenu.value?.removeAttribute('open')
  const parameters = await readBindings(sql)
  if (parameters === null || connection.value !== target || schema.value !== activeSchema || activeQuery.value?.id !== tab.id) return
  explaining.value = true
  tab.problem = undefined
  try {
    const result = await api.explain(target.sessionId, sql, parameters ?? {})
    plan.value = { current: result, previous: plans.get(tab.id) }
    plans.set(tab.id, result)
    await nextTick()
    explainDialog.value?.open()
  } catch (problem) {
    tab.problem = problem as Issue
  } finally {
    explaining.value = false
  }
}

async function startCsv(source: ExportSource) {
  const target = connection.value
  if (!target || sessionBusy.value) return
  exporting.value = true
  exportStatus.value = undefined
  try {
    const job = await api.exportCsv(target.sessionId, source)
    if (!job) return
    exportStatus.value = job
    while (exportStatus.value?.state === 'running') {
      await new Promise<void>((complete) => window.setTimeout(complete, 200))
      const status = await api.exportStatus()
      if (status?.id !== job.id) break
      exportStatus.value = status
    }
  } catch (problem) {
    error.value = problem
  } finally {
    exporting.value = false
  }
}

async function exportQuery() {
  const target = connection.value
  const activeSchema = schema.value
  const sql = editor.value?.selectedSql()
  if (!target || !sql || sessionBusy.value) return
  runMenu.value?.removeAttribute('open')
  const parameters = await readBindings(sql)
  if (parameters === null || connection.value !== target || schema.value !== activeSchema) return
  await startCsv({ kind: 'query', sql, parameters: parameters ?? {} })
}

function inspectResult(row: number, column: number) {
  const field = set.value?.columns[column]
  const value = rows.value[row]?.[column]
  if (!field || value === undefined) return
  const clipped = !!set.value?.clipped && typeof value === 'string' && value.endsWith('…')
  void resultInspector.value?.open({ title: field.name, value, clipped })
}

function inspectRowField(column: number) {
  if (activeEntry.value.kind === 'table') tableBrowser.value?.inspectSelectedField(column)
  else if (resultSelection.value) inspectResult(resultSelection.value.row, column)
}

function closeRowDetails() {
  rightPanel.value = undefined
  rowDetailsToggle.value?.focus()
}

function showFormatError(problem: unknown) {
  if (activeQuery.value) activeQuery.value.problem = { code: 'formatFailed', detail: problem instanceof Error ? problem.message : String(problem) }
}

function formatSql(whole: boolean) {
  formatMenu.value?.removeAttribute('open')
  void editor.value?.formatCurrent(whole)
}

function addJournal(sql: string, source: JournalEntry['source'], elapsed: number | null, state?: string, allowRestore = true) {
  const key = ++historySequence
  history.value = [...history.value, { key, sql: sql.slice(0, 8192), restorable: allowRestore && source === 'sqlQuery' && sql.length <= 8192, at: new Date(), elapsed, source, state }].slice(-60)
  return key
}

async function execute(sql: string, tab: number, parameters?: Bindings) {
  if (!connection.value || !sql.trim() || sessionBusy.value) return
  const key = addJournal(sql, 'sqlQuery', null)
  const result = await query.run(sql, tab, parameters)
  history.value = history.value.map((item) => item.key === key ? { ...item, elapsed: result?.elapsedMs ?? null, state: result?.state ?? 'error' } : item)
}

function logRead(result: TablePage) {
  addJournal(result.sql, 'tableRead', result.elapsedMs, 'complete')
}

function logAccountWrite(statements: AccountStatement[]) {
  for (const statement of statements) {
    addJournal(statement.sql, 'accountWrite', statement.elapsedMs, statement.state)
  }
}

function logIndex(outcome: IndexOutcome) {
  addJournal(outcome.sql, 'schemaWrite', outcome.elapsedMs, outcome.issue ? 'error' : 'complete')
}

type McpConnectionEvent =
  | { type: 'connected'; info: ConnectionInfo; profileId: string }
  | { type: 'disconnected' }
  | { type: 'database'; sessionId: number; schema: string }

const mcpListeners: Promise<() => void>[] = []
onMounted(() => {
  void appUpdater.check(true)
  if (!isTauri()) return
  mcpListeners.push(
    listen<McpConnectionEvent>('tablebee:mcp-connection', ({ payload }) => {
      if (payload.type === 'connected') {
        rememberProfile(payload.info, payload.profileId)
        void restoreWorkspace(payload.info, payload.profileId, false)
      } else if (payload.type === 'disconnected') {
        clearConnection()
      } else if (payload.sessionId === connection.value?.sessionId && schema.value !== payload.schema) {
        schema.value = payload.schema
        showSidebar(schema.value ? 'explorer' : 'databases')
        void loadObjects()
      }
    }),
    listen<{ sessionId: number; source: JournalEntry['source']; statements: { sql: string; elapsedMs: number | null; state?: string }[] }>('tablebee:mcp-journal', ({ payload }) => {
      if (payload.sessionId !== connection.value?.sessionId) return
      for (const statement of payload.statements) {
        addJournal(statement.sql, payload.source, statement.elapsedMs, statement.state, false)
      }
    }),
    listen<{ sessionId: number; id: number; running: boolean }>('tablebee:mcp-query', ({ payload }) => {
      if (payload.sessionId !== connection.value?.sessionId) return
      if (payload.running) mcpQuery.value = payload.id
      else if (mcpQuery.value === payload.id) mcpQuery.value = undefined
    }),
    listen<{ sessionId: number; table?: TableRef; structure?: boolean }>('tablebee:mcp-data', ({ payload }) => {
      if (payload.sessionId !== connection.value?.sessionId) return
      if (payload.structure) void loadObjects()
      for (const tab of tableTabs.value) {
        if (!payload.table || (tab.table.schema === payload.table.schema && tab.table.name === payload.table.name)) tab.revision++
      }
    }),
  )
  for (const listener of mcpListeners) void listener.catch(() => {})
})
onUnmounted(() => {
  for (const listener of mcpListeners) void listener.then((unlisten) => unlisten()).catch(() => {})
})

function showChanges() {
  rightPanel.value = 'changes'
  changesApplied.value = false
  changesError.value = undefined
}

function undoChange() {
  const tab = undoTab.value
  const prior = tab?.state.undo.pop()
  if (tab && prior) tab.state.drafts = prior.drafts
}

function removeChange(tabId: number, draftId: number) {
  const tab = tableTabs.value.find((item) => item.id === tabId)
  if (tab) replaceDrafts(tab.state, tab.state.drafts.filter((draft) => draft.id !== draftId))
}

function clearChanges() {
  for (const tab of tableTabs.value) {
    if (tab.state.drafts.length) replaceDrafts(tab.state, [])
  }
  changesError.value = undefined
}

async function applyChanges() {
  if (!connection.value || sessionBusy.value || !drafts.value.length) return
  const entries = drafts.value
  applying.value = true
  changesError.value = undefined
  changesApplied.value = false
  try {
    const result = await api.applyChanges(connection.value.sessionId, entries.map((entry) => ({ table: entry.table, change: entry.draft.change })))
    const affected = new Set(entries.map((entry) => entry.tabId))
    for (const tab of tableTabs.value) {
      if (!affected.has(tab.id)) continue
      tab.state.drafts = []
      tab.state.undo = []
      tab.revision += 1
    }
    for (const statement of result.statements) addJournal(statement, 'tableWrite', result.elapsedMs, 'complete')
    changesApplied.value = true
  } catch (problem) {
    changesError.value = problem
  } finally {
    applying.value = false
  }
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

function enterPage(event: Event) {
  const input = event.target as HTMLInputElement
  query.selectPage(Math.trunc(input.valueAsNumber) - 1)
  input.value = String(page.value + 1)
}
</script>

<template>
  <div class="workspace" @keydown="workspaceHotkeys">
    <header class="app-bar">
      <div class="brand"><img :src="icon" alt="" /><span>TableBee</span></div>
      <span class="bar-divider"></span>
      <div class="connection-indicator" :title="connection ? `${connection.user}@${connection.host}:${connection.port}` : undefined">
        <span class="status-dot" :class="{ connected: connection }"></span>
        <span>{{ connection?.name ?? t('offline') }}</span>
        <span v-if="connection" class="protocol">MySQL</span>
        <span v-if="connection" class="environment-tag" :data-environment="connection.environment">{{ t(connection.environment) }}</span>
        <span v-if="schema" class="active-schema" :title="t('databaseChanged', { name: schema })">{{ schema }}</span>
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
            <button class="rail-button" :class="{ chosen: sidebar === 'databases' }" :title="t('databases')" :aria-label="t('databases')" :aria-expanded="sidebar === 'databases'" @click="toggleSidebar('databases')"><Database :size="18" /></button>
            <button class="rail-button" :class="{ chosen: sidebar === 'explorer' }" :title="t('tables')" :aria-label="t('tables')" :aria-expanded="sidebar === 'explorer'" @click="toggleSidebar('explorer')"><Table2 :size="18" /></button>
            <button class="rail-button" :class="{ chosen: sidebar === 'routines' }" :title="t('routines')" :aria-label="t('routines')" :aria-expanded="sidebar === 'routines'" @click="toggleSidebar('routines')"><Braces :size="18" /></button>
            <button class="rail-button rail-bottom" :class="{ chosen: settingsActive }" :title="t('settings')" :aria-label="t('settings')" :aria-pressed="settingsActive" :disabled="applying" @click="openSettings"><Settings :size="19" /></button>
          </nav>

          <Splitpanes class="main-split">
            <Pane v-if="sidebar" key="explorer-pane" :size="sidebarSize" :min-size="16" :max-size="41">
              <aside class="sidebar">
                <template v-if="sidebar === 'connections'">
                  <ConnectionSidebar v-model="connectionLibrary" v-model:search="profileSearch" :active-profile="activeProfile" :busy="sessionBusy" @create="(groupId) => openConnection(undefined, groupId)" @edit="openConnection" @select="switchProfile" />
                  <div v-if="explorerError" class="sidebar-note error-text" role="alert">{{ translatedIssue(explorerError) }}</div>
                </template>

                <template v-else>
                  <div class="section-bar">
                    <h2>{{ t(sidebar === 'databases' ? 'databases' : sidebar === 'routines' ? 'routines' : 'tables') }}</h2>
                    <button v-if="connection && schema && sidebar === 'explorer'" class="icon-button" :title="t('createTable')" :aria-label="t('createTable')" :disabled="sessionBusy || connection.readOnly" @click="createTableDialog?.open('createTable')"><Plus :size="16" /></button>
                    <button v-if="connection" class="icon-button" :title="t('refreshSchema')" :aria-label="t('refreshSchema')" :disabled="explorerBusy || schemaSwitching" @click="loadObjects"><RefreshCw :size="15" /></button>
                  </div>
                  <div v-if="!connection" class="sidebar-empty">
                    <div class="sidebar-empty-icon"><Database :size="19" /></div>
                    <p>{{ t('noConnections') }}</p>
                    <button class="btn btn-sm connect-button" @click="openConnection()"><Cable :size="15" /> {{ t('connectMysql') }}</button>
                  </div>
                  <template v-else>
                    <div class="explorer-fields">
                      <button v-if="sidebar !== 'databases'" class="active-database-button" :title="t('activeSchema')" @click="showSidebar('databases')"><Database :size="14" /><span>{{ schema || t('chooseDatabase') }}</span><ChevronDown :size="13" /></button>
                      <label class="search-field">
                        <Search :size="14" /><input v-model="search" type="search" :placeholder="t(sidebar === 'databases' ? 'filterDatabases' : sidebar === 'routines' ? 'filterRoutines' : 'filterTables')" :aria-label="t(sidebar === 'databases' ? 'filterDatabases' : sidebar === 'routines' ? 'filterRoutines' : 'filterTables')" />
                      </label>
                    </div>
                    <div v-if="explorerError" class="sidebar-note error-text" role="alert">{{ translatedIssue(explorerError) }}</div>
                    <div v-else-if="explorerBusy || schemaSwitching" class="sidebar-note" role="status">{{ t('loadingSchema') }}</div>
                    <template v-else-if="sidebar === 'databases'">
                      <p v-if="!matchingDatabases.length" class="sidebar-note">{{ t('noMatches') }}</p>
                      <ul v-else class="object-list">
                        <li v-for="name in matchingDatabases" :key="name"><button class="object-button" :class="{ 'object-active': schema === name }" :disabled="sessionBusy" @click="changeSchema(name)"><Database :size="14" /><span>{{ name }}</span></button></li>
                      </ul>
                    </template>
                    <template v-else-if="sidebar === 'routines'">
                      <p v-if="!matchingRoutines.length" class="sidebar-note">{{ t(search ? 'noMatches' : 'noRoutines') }}</p>
                      <ul v-else class="object-list">
                        <li v-for="routine in matchingRoutines" :key="`${routine.kind}:${routine.name}`"><button class="object-button" :title="`${routine.schema}.${routine.name}`" @click="openRoutine(routine)"><Braces :size="14" /><span>{{ routine.name }}</span><small>{{ t(routine.kind === 'FUNCTION' ? 'function' : 'procedure') }}</small></button></li>
                      </ul>
                    </template>
                    <template v-else>
                      <p v-if="!matchingObjects.length" class="sidebar-note">{{ t(search ? 'noMatches' : 'noTables') }}</p>
                      <ul v-else class="object-list">
                        <li v-for="object in matchingObjects" :key="object.name">
                          <div class="profile-item">
                            <button class="icon-button object-disclosure" :title="t('columns')" :aria-label="`${t('columns')} · ${object.name}`" :aria-expanded="expandedTable === object" @click="showColumns(object)"><ChevronDown v-if="expandedTable === object" :size="13" /><ChevronRight v-else :size="13" /></button>
                            <button class="object-button" :disabled="applying" :title="[object.schema + '.' + object.name, object.engine, object.collation].filter(Boolean).join(' · ')" @click="openTable(object)"><component :is="object.kind === 'VIEW' ? ListTree : Table2" :size="15" /><span>{{ object.name }}</span><small v-if="object.kind === 'VIEW'">{{ t('view') }}</small></button>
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
              </aside>
            </Pane>

            <Pane key="center-pane" :size="100 - sidebarSize - rightPanelSize" :min-size="43">
              <main class="query-main">
                <div class="tabs-bar">
                  <div class="tabs-scroll" role="tablist" :aria-label="t('workspaceTabs')" @keydown="navigateTabs">
                    <div v-for="tab in tabs" :key="tab.id" class="query-tab" :class="{ selected: !settingsActive && activeTab === tab.id }" draggable="true" @dragstart="startTabDrag(tab, $event)" @dragend="draggingTab = undefined" @dragover.prevent @drop.prevent="moveTab(tab)" @auxclick.middle.prevent="closeTab(tab)">
                      <button :id="`query-tab-${tab.id}`" class="tab-select" role="tab" :aria-selected="!settingsActive && activeTab === tab.id" :aria-controls="activeTab === tab.id ? `query-panel-${tab.id}` : undefined" :tabindex="!settingsActive && activeTab === tab.id ? 0 : -1" :disabled="applying && activeTab !== tab.id" @click="selectTab(tab.id)">
                        <component :is="tab.kind === 'table' ? Table2 : tab.kind === 'routine' ? Braces : Terminal" :size="14" /><span>{{ tabLabel(tab) }}</span><small v-if="tab.kind === 'table' && tab.state.drafts.length" class="draft-dot" :title="t('staged')" />
                      </button>
                      <button class="tab-close" :title="t('closeTab', { name: tabLabel(tab) })" :aria-label="t('closeTab', { name: tabLabel(tab) })" :disabled="owner === tab.id || (applying && activeTab === tab.id)" @click="closeTab(tab)"><X :size="13" /></button>
                    </div>
                    <div v-if="settingsOpen" class="query-tab" :class="{ selected: settingsActive }" @auxclick.middle.prevent="closeSettings">
                      <button id="settings-tab" ref="settingsTab" class="tab-select" role="tab" :aria-selected="settingsActive" aria-controls="settings-panel" :tabindex="settingsActive ? 0 : -1" :disabled="applying" @click="openSettings"><Settings :size="14" /><span>{{ t('settings') }}</span></button>
                      <button class="tab-close" :title="t('closeTab', { name: t('settings') })" :aria-label="t('closeTab', { name: t('settings') })" :disabled="editingAccounts" @click="closeSettings"><X :size="13" /></button>
                    </div>
                  </div>
                  <button v-if="activeProfile" class="icon-button tab-favorites" :title="t('favorites')" :aria-label="t('favorites')" @click="favoritesDialog?.open()"><Bookmark :size="15" /></button>
                  <button type="button" class="new-query-tab" :title="t('newQuery')" :aria-label="t('newQuery')" :disabled="applying" @click="newTab()"><Plus :size="15" /> SQL</button>
                </div>

                <SettingsPage v-if="settingsOpen" v-show="settingsActive" v-model:applying="editingAccounts" :connection="connection" :busy="sessionBusy" :update="appUpdater.state" :update-blocked="updateBlocked" @journal="logAccountWrite" @check-update="appUpdater.check()" @install-update="installAppUpdate" @restart-update="restartForUpdate" />
                <div v-show="!settingsActive" :id="`query-panel-${activeTab}`" class="query-workspace" role="tabpanel" :aria-labelledby="`query-tab-${activeTab}`">
                  <TableBrowser v-if="activeEntry.kind === 'table' && connection" :key="activeEntry.id" ref="tableBrowser" v-model:applying-index="editingIndex" :table="activeEntry.table" :state="activeEntry.state" :session-id="connection.sessionId" :busy="sessionBusy" :read-only="connection.readOnly" :revision="activeEntry.revision" @read="logRead" @show-changes="showChanges" @index-journal="logIndex" @export="startCsv" @reference="openTable" />
                  <RoutineTab v-else-if="activeEntry.kind === 'routine' && connection" :key="activeEntry.id" :routine="activeEntry.routine" :session-id="connection.sessionId" :tab-id="activeEntry.id" v-model:sql="activeEntry.sql" v-model:editor="activeEntry.editor" />
                  <Splitpanes v-else-if="activeQuery" horizontal class="query-split">
                    <Pane :size="43" :min-size="22" :max-size="76">
                      <section class="editor-panel" :aria-label="t('sqlEditor')">
                        <div v-if="activeQuery.problem" class="result-notice error-text" role="alert"><CircleAlert :size="16" /> {{ translatedIssue(activeQuery.problem) }}</div>
                        <SqlEditor :key="activeQuery.id" ref="editor" v-model="activeQuery.sql" :editor-key="activeQuery.id" :state="activeQuery.editor" :objects="objects?.objects" @run="requestExecution()" @format-error="showFormatError" @snapshot="rememberEditor" />
                        <div class="query-toolbar editor-toolbar">
                          <div class="context">
                            <Database :size="14" /><span>{{ connection ? schema || connection.name : 'MySQL' }}</span>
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
                                <summary class="btn btn-sm btn-primary run-options" :aria-disabled="!canRun" @click="!canRun && $event.preventDefault()" :aria-label="t('executeOptions')" :title="t('executeOptions')"><ChevronDown :size="14" /></summary>
                                <div class="toolbar-popover menu-popover">
                                  <button type="button" :disabled="!canRun" @click="requestExecution(activeQuery.sql)"><Play :size="14" /> {{ t('executeScript') }}</button>
                                  <button type="button" :disabled="!canRun" @click="explainSql"><Workflow :size="14" /> {{ t('explainPlan') }}</button>
                                  <button type="button" :disabled="!canRun" @click="exportQuery"><Download :size="14" /> {{ t('exportQuery') }}</button>
                                </div>
                              </details>
                            </div>
                          </div>
                        </div>
                      </section>
                    </Pane>
                    <Pane :size="57">
                      <section class="result-panel" :aria-label="t('results')">
                        <div class="section-bar results-bar">
                          <h2>{{ t('results') }}</h2>
                          <div v-if="ownsResult && status && status.sets.length > 1" class="result-set-picker">
                            <label class="sr-only" for="result-set">{{ t('resultSet') }}</label>
                            <select id="result-set" class="select select-xs" :value="setIndex" @change="query.selectSet(Number(($event.target as HTMLSelectElement).value))">
                              <option v-for="(_, index) in status.sets" :key="index" :value="index">{{ t('resultNumber', { number: index + 1 }) }}</option>
                            </select>
                          </div>
                          <button v-if="id !== undefined && set?.columns.length" class="icon-button" :title="t('exportResult')" :aria-label="t('exportResult')" :disabled="sessionBusy || sorting" @click="startCsv({ kind: 'cached', id, set: setIndex })"><Download :size="15" /></button>
                          <div v-if="isActiveRun || sorting" class="progress-label" role="status"><span class="loading loading-spinner loading-xs"></span> {{ t(sorting ? 'sorting' : 'reading') }}</div>
                        </div>
                        <div v-if="error || status?.message" class="result-notice" :class="{ 'error-text': error || status?.state === 'error' }" role="status">
                          <CircleAlert :size="16" /><span>{{ translatedIssue(error || status?.message) }}<template v-if="status?.sessionReset"> {{ t('sessionReset') }}</template></span>
                        </div>
                        <div v-else-if="status?.sessionReset" class="result-notice" role="status"><CircleAlert :size="16" /> {{ t('sessionReset') }}</div>
                        <div v-if="status?.warning" class="result-notice" role="status"><CircleAlert :size="16" /> {{ translatedIssue(status.warning) }}</div>
                        <div v-if="set?.clipped" class="result-notice" role="status"><CircleAlert :size="16" /> {{ t('clipped') }}</div>
                        <ResultGrid v-if="set?.columns.length" :key="`${id}:${setIndex}`" v-model:selection="resultSelection" :columns="set.columns" :rows="rows" :first-row="firstRow" :total="set.rowCount" sortable :sort-disabled="isActiveRun || sorting" :sort="sort" @sort="query.sortBy" @inspect="inspectResult" />
                        <div v-else class="result-placeholder">
                          <div class="placeholder-icon"><Table2 :size="24" :stroke-width="1.5" /></div>
                          <template v-if="set && set.affectedRows !== null"><h3>{{ t('executed') }}</h3><p>{{ t(set.affectedRows === '1' ? 'affectedRow' : 'affectedRows', { count: number.format(BigInt(set.affectedRows)) }) }}</p></template>
                          <template v-else-if="isActiveRun"><h3>{{ t('waiting') }}</h3><p>{{ t('waitingForRows') }}</p></template>
                          <template v-else><h3>{{ t('noResults') }}</h3><p>{{ t(connection ? 'runForResults' : 'connectForResults') }}</p></template>
                        </div>
                        <CellInspector :key="`${id}:${setIndex}:${page}`" ref="resultInspector" />
                        <div v-if="set?.columns.length" class="paging-bar">
                          <span v-if="set.rowCount">{{ pagingLabel }}</span>
                          <span v-else>{{ t('noRows') }}</span>
                          <div class="page-controls">
                            <button class="icon-button" :title="t('previousPage')" :aria-label="t('previousPage')" :disabled="page === 0" @click="query.selectPage(page - 1)"><ChevronLeft :size="16" /></button>
                            <input class="page-input" type="number" min="1" :max="pageCount" :value="page + 1" :aria-label="t('pageNumber')" @change="enterPage" @keydown.enter="($event.target as HTMLInputElement).blur()" />
                            <span>/ {{ number.format(pageCount) }}</span>
                            <button class="icon-button" :title="t('nextPage')" :aria-label="t('nextPage')" :disabled="page + 1 >= pageCount" @click="query.selectPage(page + 1)"><ChevronRight :size="16" /></button>
                          </div>
                        </div>
                      </section>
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
      <span><span class="status-dot" :class="{ connected: connection }"></span>{{ connection ? t('connected', { version: connection.version }) : t('disconnected') }}</span>
      <span v-if="connection">{{ connection.tls ? 'TLS' : 'TCP' }} · {{ connection.host }}:{{ connection.port }}</span>
      <span class="bar-spacer"></span>
      <span v-if="exportStatus" role="status">{{ exportStatus.issue ? translatedIssue(exportStatus.issue) : t(exportStatus.state === 'running' ? 'exportWriting' : 'exportDone', { count: number.format(exportStatus.rows) }) }}<template v-if="exportStatus.state === 'complete' && exportStatus.containsPreviews"> · {{ t('exportContainsPreviews') }}</template></span>
      <button v-if="exportStatus?.state === 'running'" class="icon-button footer-stop" :title="t('cancel')" :aria-label="t('cancel')" @click="api.cancelExport(exportStatus.id).catch((problem) => error = problem)"><Square :size="13" /></button>
      <button v-else-if="exportStatus" class="icon-button footer-stop" :title="t('close')" :aria-label="t('close')" @click="exportStatus = undefined"><X :size="13" /></button>
      <span v-if="busy || mcpQuery !== undefined">{{ t('queryRunning') }}</span>
      <button v-if="mcpQuery !== undefined" class="icon-button footer-stop" :title="t('stop')" :aria-label="t('stop')" @click="api.cancel(mcpQuery).catch((problem) => error = problem)"><Square :size="13" /></button>
      <button v-if="busy && (!activeQuery || settingsActive)" class="icon-button footer-stop" :title="t('stop')" :aria-label="t('stop')" :disabled="runningId === undefined || cancelling" @click="query.cancel"><Square :size="13" /></button>
    </footer>
    <QueryReview ref="queryReview" :connection="pending?.connection" :database="pending?.schema" :sql="pending?.sql ?? ''" :wide-write="pending?.wideWrite ?? false" @confirm="confirmExecution" @dismiss="pending = undefined" />
    <QueryParameters ref="parametersDialog" />
    <ExplainPlan ref="explainDialog" :current="plan?.current" :previous="plan?.previous" />
    <QueryFavorites v-if="activeProfile" ref="favoritesDialog" :profile="activeProfile" :sql="activeQuery?.sql" @open="newTab" />
    <SchemaDialog v-if="connection && schema" ref="createTableDialog" v-model:applying="editingIndex" :session-id="connection.sessionId" :schema="schema" :busy="sessionBusy || !!connection.readOnly" @refresh="onTableCreated" @journal="logIndex" />
    <ConnectionDialog ref="connectionDialog" :connecting="connecting" :error="connectError ? translatedIssue(connectError) : ''" @submit="connect" @clear-error="connectError = undefined" />
  </div>
</template>
