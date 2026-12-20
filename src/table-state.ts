import type { CellPosition } from './grid-transfer'
import type { Field, Filter, Key, Row, TableChange, TablePage, TableSort } from './api'

export interface FilterDraft extends Filter { id: number; enabled: boolean }

export interface Draft {
  id: number
  order: number
  label?: number
  change: TableChange
}

export interface TableState {
  view: 'data' | 'structure'
  schemaView: 'columns' | 'indexes' | 'foreignKeys' | 'definition' | 'diagram'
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

export function insertableFields(fields: Field[]) {
  return fields.filter((field) => !field.generated && !/^(?:bit|(?:var)?binary|(?:tiny|long|medium)?blob|geometry|point|linestring|polygon|multipoint|multilinestring|multipolygon|geometrycollection)$/.test(field.dataType))
}

export function stageImportedRows(state: TableState, rows: Record<string, string | null>[]): boolean {
  if (state.drafts.length + rows.length > 500) return false
  const drafts = rows.map((values) => ({
    id: ++state.nextDraft, order: nextDraftOrder(), change: { action: 'insert' as const, values },
  }))
  replaceDrafts(state, [...state.drafts, ...drafts])
  return true
}

export function previewDrafts(result: TablePage | undefined, drafts: readonly Draft[]) {
  const changes = new Set<string>()
  const deleted = new Set<number>()
  if (!result) return { rows: [], changes, deleted }
  const byKey = new Map<string, number>()
  result.keys.forEach((key, index) => {
    if (key) byKey.set(JSON.stringify(key), index)
  })
  const rows = [...result.rows]
  for (const draft of drafts) {
    const change = draft.change
    if (change.action === 'insert') continue
    const index = byKey.get(JSON.stringify(change.key))
    if (index === undefined) continue
    if (change.action === 'delete') deleted.add(index)
    else {
      const column = result.columns.findIndex((column) => column.name === change.column)
      if (column < 0) continue
      if (rows[index] === result.rows[index]) rows[index] = [...rows[index]]
      rows[index][column] = change.value
      changes.add(`${index}:${column}`)
    }
  }
  return { rows, changes, deleted }
}

export interface CellEdit {
  key: Key
  name: string
  previous: string | null
  value: string | null
  label: number
}

export function stageCellDrafts(state: TableState, cells: readonly CellEdit[]): boolean {
  const updates = new Map<string, Draft>()
  const other: Draft[] = []
  for (const draft of state.drafts) {
    if (draft.change.action === 'update') updates.set(JSON.stringify([draft.change.key, draft.change.column]), draft)
    else other.push(draft)
  }
  for (const { key, name, previous, label, value } of cells) {
    const identity = JSON.stringify([key, name])
    const existing = updates.get(identity)
    if (value === previous) updates.delete(identity)
    else updates.set(identity, {
      id: existing?.id ?? ++state.nextDraft, order: existing?.order ?? nextDraftOrder(),
      label, change: { action: 'update', key, column: name, previous, value },
    })
  }
  const next = [...other, ...updates.values()]
  if (next.length > 500) return false
  replaceDrafts(state, next)
  return true
}


export function editsFromPaste(
  result: TablePage,
  fields: readonly Field[],
  deleted: ReadonlySet<number>,
  anchor: CellPosition,
  rows: Row[] | undefined,
): CellEdit[] | undefined {
  if (!rows || !rows.length) return
  const changes: CellEdit[] = []
  const encoder = new TextEncoder()
  for (const [offset, row] of rows.entries()) {
    const gridRow = anchor.row + offset
    const key = result.keys[gridRow]
    if (!key || deleted.has(gridRow)) return
    for (const [position, value] of row.entries()) {
      const column = anchor.column + position
      const name = result.columns[column]?.name
      if (!name || !result.editable[gridRow]?.[column]
        || (value === null && !fields.find((field) => field.name === name)?.nullable)
        || (value !== null && encoder.encode(value).length > 64 * 1024)) {
        return
      }
      changes.push({ key, name, value, previous: result.rows[gridRow][column], label: result.rowOffset + gridRow + 1 })
    }
  }
  return changes
}


export function overlayDuplicateValues(drafts: readonly Draft[], key: Key, values: Record<string, string | null>) {
  for (const { change } of drafts) {
    if (change.action === 'insert' || !sameKey(change.key, key)) continue
    if (change.action === 'delete') return
    if (Object.hasOwn(values, change.column)) values[change.column] = change.value
  }
  return values
}
