import { computed, ref, shallowRef } from 'vue'
import { api, type Column, type ConnectionInfo, type DatabaseObject, type ObjectList, type TableRef } from './api'
import { matchesName } from './profiles'

type SidebarPanel = 'connections' | 'databases' | 'explorer' | 'routines'

export function useExplorer(connection: () => ConnectionInfo | undefined, busy: () => boolean) {
  const sidebar = ref<SidebarPanel | undefined>('connections')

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

  const matchingObjects = computed(() => objects.value?.objects.filter((object) => matchesName(object.name, search.value)) ?? [])
  const matchingDatabases = computed(() => objects.value?.schemas.filter((name) => matchesName(name, search.value)) ?? [])
  const matchingRoutines = computed(() => objects.value?.routines.filter((routine) => matchesName(routine.name, search.value)) ?? [])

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
    const sessionId = connection()?.sessionId
    if (!sessionId) return
    expandedTable.value = object
    browserColumns.value = undefined
    browserError.value = undefined
    try {
      const columns = await api.browserColumns(sessionId, object)
      if (expandedTable.value === object && connection()?.sessionId === sessionId) browserColumns.value = columns
    } catch (problem) {
      if (expandedTable.value === object && connection()?.sessionId === sessionId) browserError.value = problem
    }
  }

  async function loadObjects() {
    if (!connection()) return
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
    const target = connection()
    if (!target || busy() || !next) return
    if (next === schema.value) {
      showSidebar('explorer')
      return
    }
    schemaSwitching.value = true
    explorerError.value = undefined
    try {
      await api.activateDatabase(target.sessionId, next)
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

  function reset(database = '') {
    explorerCall++
    schema.value = database
    objects.value = undefined
    explorerBusy.value = false
    explorerError.value = undefined
    expandedTable.value = undefined
  }

  function showActive() {
    showSidebar(schema.value ? 'explorer' : 'databases')
  }

  async function restoreSchema(sessionId: number, previous: string) {
    try {
      await api.activateDatabase(sessionId, previous)
      if (connection()?.sessionId === sessionId) schema.value = previous
    } catch (problem) {
      if (connection()?.sessionId === sessionId) explorerError.value = problem
    }
  }

  function syncSchema(sessionId: number, activeSchema: string) {
    if (connection()?.sessionId !== sessionId || schema.value === activeSchema) return
    schema.value = activeSchema
    showActive()
    void loadObjects()
  }

  return {
    sidebar, schema, objects, explorerError, explorerBusy, schemaSwitching, search,
    matchingDatabases, matchingRoutines, matchingObjects, expandedTable, browserColumns, browserError,
    showSidebar, toggleSidebar, showActive, showColumns, loadObjects, changeSchema, reset, restoreSchema, syncSchema,
  }
}

export type Explorer = ReturnType<typeof useExplorer>
