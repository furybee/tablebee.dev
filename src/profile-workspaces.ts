import { computed, onMounted, onUnmounted, ref, watch, type ShallowRef } from 'vue'
import type { Filter, Routine, TableRef } from './api'
import type { EditorSnapshot } from './editor-state'
import type { JournalEntry } from './journal'
import { createTableState } from './table-state'
import { persistWorkspace, restoreSavedWorkspace, snapshotWorkspace } from './workspace-storage'
import type { QueryTab, Tab } from './workspace-tabs'

interface ProfileWorkspace {
  tabs: Tab[]
  activeTab: number
  history: JournalEntry[]
  schema: string
}

export function useProfileWorkspaces(
  activeProfile: () => string | undefined,
  schema: () => string,
  history: ShallowRef<JournalEntry[]>,
) {
  let tabSequence = 1
  const profileWorkspaces = new Map<string, ProfileWorkspace>()
  const tabs = ref<Tab[]>([{ kind: 'sql', id: tabSequence, sql: 'SELECT 1 AS test;' }])
  const activeTab = ref(tabSequence)
  const activeEntry = computed(() => tabs.value.find((tab) => tab.id === activeTab.value)!)
  const activeQuery = computed(() => activeEntry.value.kind === 'sql' ? activeEntry.value : undefined)

  function addQuery(sql = '', name?: string) {
    const tab: QueryTab = { kind: 'sql', id: ++tabSequence, sql, name }
    tabs.value.push(tab)
    return tab.id
  }

  function removeTab(id: number) {
    const position = tabs.value.findIndex((tab) => tab.id === id)
    if (position === -1) return false
    tabs.value.splice(position, 1)
    if (!tabs.value.length) addQuery()
    if (activeTab.value === id) activeTab.value = tabs.value[Math.max(0, position - 1)].id
    return true
  }

  function reset() {
    tabs.value = []
    activeTab.value = addQuery()
    history.value = []
  }

  function rememberEditor(id: number, snapshot: EditorSnapshot) {
    let tab = tabs.value.find((tab) => tab.id === id)
    for (const context of profileWorkspaces.values()) {
      if (tab) break
      tab = context.tabs.find((tab) => tab.id === id)
    }
    if (tab?.kind === 'sql') tab.editor = snapshot
  }

  function addTable(object: TableRef, filters: Filter[] = [], newTab = false) {
    const existing = !newTab && !filters.length && tabs.value.find((tab) => tab.kind === 'table' && tab.table.schema === object.schema && tab.table.name === object.name)
    if (existing) return existing.id

    const id = ++tabSequence
    const state = createTableState()
    state.appliedFilters = filters
    if (filters.length) {
      state.filtersOpen = true
      state.filters = filters.map((filter, index) => ({ ...filter, id: index + 1, enabled: true }))
    }
    tabs.value.push({ kind: 'table', id, name: object.name, table: { schema: object.schema, name: object.name }, state, revision: 0 })
    return id
  }

  function addRoutine(routine: Routine) {
    const existing = tabs.value.find((tab) => tab.kind === 'routine' && tab.routine.schema === routine.schema && tab.routine.name === routine.name && tab.routine.kind === routine.kind && tab.routine.oid === routine.oid)
    if (existing) return existing.id

    const id = ++tabSequence
    tabs.value.push({ kind: 'routine', id, name: routine.name, routine, sql: '' })
    return id
  }

  function persistTabs() {
    const profile = activeProfile()
    if (!profile) return
    persistWorkspace(profile, snapshotWorkspace(tabs.value, activeTab.value, schema()))
  }

  function saveWorkspace() {
    const profile = activeProfile()
    if (!profile) return
    persistTabs()
    profileWorkspaces.set(profile, { tabs: tabs.value, activeTab: activeTab.value, history: history.value, schema: schema() })
  }

  function restore(profileId: string, hadProfile: boolean) {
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
    } else if (hadProfile) {
      reset()
    }
    return saved?.schema ?? stored?.schema
  }

  watch(() => [activeTab.value, schema(), ...tabs.value.map((tab) => [tab.id, tab.name, tab.kind === 'sql' ? tab.sql : undefined])], (_, __, onCleanup) => {
    const timer = window.setTimeout(persistTabs, 250)
    onCleanup(() => window.clearTimeout(timer))
  })
  onMounted(() => window.addEventListener('beforeunload', persistTabs))
  onUnmounted(() => window.removeEventListener('beforeunload', persistTabs))

  return { tabs, activeTab, activeEntry, activeQuery, addQuery, removeTab, addTable, addRoutine,
    rememberEditor, persistTabs, saveWorkspace, restore, reset }
}
