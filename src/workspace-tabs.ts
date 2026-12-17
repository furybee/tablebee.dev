import type { Issue, Routine, TableRef } from './api'
import type { EditorSnapshot } from './editor-state'
import type { TableState } from './table-state'

interface BaseTab {
  id: number
  name?: string
}

export interface QueryTab extends BaseTab {
  kind: 'sql'
  sql: string
  editor?: EditorSnapshot
  problem?: Issue
}

export interface DataTab extends BaseTab {
  kind: 'table'
  table: TableRef
  state: TableState
  revision: number
}

interface RoutineTab extends BaseTab {
  kind: 'routine'
  routine: Routine
  sql: string
  editor?: EditorSnapshot
}

export type Tab = QueryTab | DataTab | RoutineTab

export function reorderTabs(tabs: Tab[], source: number, target: number) {
  const index = tabs.findIndex((tab) => tab.id === source)
  const destination = tabs.findIndex((tab) => tab.id === target)
  if (index < 0 || destination < 0 || index === destination) return
  const [moved] = tabs.splice(index, 1)
  tabs.splice(destination, 0, moved)
}
