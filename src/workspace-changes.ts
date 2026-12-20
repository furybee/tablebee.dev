import { computed, ref, shallowRef } from 'vue'
import { api, type ConnectionInfo } from './api'
import { replaceDrafts } from './table-state'
import type { DataTab, Tab } from './workspace-tabs'

export function useWorkspaceChanges(
  getTabs: () => readonly Tab[],
  connection: () => ConnectionInfo | undefined,
  busy: () => boolean,
  onApplied: (statement: string, elapsed: number) => void,
) {
  const applying = ref(false)
  const changesApplied = ref(false)
  const changesError = shallowRef<unknown>()
  const tableTabs = computed(() => getTabs().filter((tab): tab is DataTab => tab.kind === 'table'))
  const drafts = computed(() => tableTabs.value
    .flatMap((tab) => tab.state.drafts.map((draft) => ({ tabId: tab.id, table: tab.table, draft })))
    .sort((left, right) => left.draft.order - right.draft.order))
  const undoTab = computed(() => tableTabs.value.reduce<DataTab | undefined>((latest, tab) => {
    const change = tab.state.undo.at(-1)
    if (change && change.order > (latest?.state.undo.at(-1)?.order ?? 0)) return tab
    return latest
  }, undefined))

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
    const target = connection()
    if (!target || busy() || !drafts.value.length) return
    const entries = drafts.value
    applying.value = true
    changesError.value = undefined
    changesApplied.value = false
    try {
      const result = await api.applyChanges(target.sessionId, entries.map((entry) => ({ table: entry.table, change: entry.draft.change })))
      const affectedTabs = new Set(entries.map((entry) => entry.tabId))
      const affectedTables = new Set(entries.map(({ table }) => JSON.stringify([table.schema, table.name])))
      for (const tab of tableTabs.value) {
        if (affectedTabs.has(tab.id)) {
          tab.state.drafts = []
          tab.state.undo = []
        }
        if (affectedTables.has(JSON.stringify([tab.table.schema, tab.table.name]))) tab.revision++
      }
      for (const statement of result.statements) onApplied(statement, result.elapsedMs)
      changesApplied.value = true
    } catch (problem) {
      changesError.value = problem
    } finally {
      applying.value = false
    }
  }

  function resetReview() {
    changesApplied.value = false
    changesError.value = undefined
  }

  return { tableTabs, drafts, undoTab, applying, changesApplied, changesError, resetReview, undoChange, removeChange, clearChanges, applyChanges }
}
