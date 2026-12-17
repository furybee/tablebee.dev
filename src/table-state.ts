import type { Filter, Key, TableChange, TableSort } from './api'

export interface FilterDraft extends Filter { id: number; enabled: boolean }

export interface Draft {
  id: number
  order: number
  label?: number
  change: TableChange
}

export interface TableState {
  view: 'data' | 'structure'
  schemaView: 'columns' | 'indexes' | 'foreignKeys' | 'definition'
  page: number
  perPage: number
  columns: string[]
  filters: FilterDraft[]
  appliedFilters: Filter[]
  sort: TableSort | null
  filtersOpen: boolean
  drafts: Draft[]
  undo: { drafts: Draft[]; order: number }[]
  nextDraft: number
}

export function createTableState(): TableState {
  return {
    view: 'data', schemaView: 'columns', page: 0, perPage: 100, columns: [], filters: [], appliedFilters: [], sort: null,
    filtersOpen: false, drafts: [], undo: [], nextDraft: 0,
  }
}

export function sameKey(first: Key, second: Key): boolean {
  return JSON.stringify(first) === JSON.stringify(second)
}

let order = 0
export function nextDraftOrder() { return ++order }

export function replaceDrafts(state: TableState, drafts: Draft[]) {
  state.undo.push({ drafts: state.drafts, order: nextDraftOrder() })
  if (state.undo.length > 40) state.undo.shift()
  state.drafts = drafts
}
