<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, shallowRef, useId, watch } from 'vue'
import { Check, ChevronLeft, ChevronRight, CircleAlert, CodeXml, Columns3, CopyPlus, Download, ListFilter, Maximize2, Plus, RefreshCw, RotateCcw, Table2, TableProperties, Trash2 } from '@lucide/vue'
import { api, type ExportSource, type Filter, type IndexOutcome, type Key, type PageInput, type Row, type Structure, type TablePage, type TableRef } from '../api'
import { dismissDetails } from '../details-menu'
import type { CellPosition } from '../grid-transfer'
import { number, t, translatedIssue } from '../i18n'
import { nextDraftOrder, replaceDrafts, sameKey, type Draft, type TableState } from '../table-state'
import CellInspector from './CellInspector.vue'
import ResultGrid from './ResultGrid.vue'
import RowEditDialog from './RowEditDialog.vue'
import type { SelectedRow } from './RowDetails.vue'
import StructureView from './StructureView.vue'
import TableFilters from './TableFilters.vue'

const props = defineProps<{ table: TableRef; sessionId: number; state: TableState; busy: boolean; revision: number; readOnly?: boolean }>()
const emit = defineEmits<{ read: [page: TablePage]; showChanges: []; indexJournal: [outcome: IndexOutcome]; export: [source: ExportSource]; reference: [table: TableRef, filters: Filter[]] }>()
const applyingIndex = defineModel<boolean>('applyingIndex', { required: true })
const structure = shallowRef<Structure>()
const pageResult = shallowRef<TablePage>()
const error = shallowRef<unknown>()
const loading = ref(false)
const copyingRow = ref(false)
const columnMenu = ref<HTMLDetailsElement>()
const filterFormId = useId()
dismissDetails(columnMenu)
const dialog = ref<InstanceType<typeof RowEditDialog>>()
const cellInspector = ref<InstanceType<typeof CellInspector>>()
const cellPosition = ref<CellPosition>()
const selection = ref<CellPosition | null>(null)
let loadingVersion = 0
let structureVersion = 0
let editing: { key: Key; name: string; previous: string | null; label: number } | undefined

const fields = computed(() => structure.value?.fields ?? [])
const insertableFields = computed(() => fields.value.filter((field) => !field.generated && !/^(?:bit|(?:var)?binary|(?:tiny|long|medium)?blob|geometry|point|linestring|polygon|multipoint|multilinestring|multipolygon|geometrycollection)$/.test(field.dataType)))
const actionBlocked = computed(() => loading.value || props.busy)
const writeBlocked = computed(() => actionBlocked.value || props.readOnly || copyingRow.value)
const selectedKey = computed(() => selection.value ? pageResult.value?.keys[selection.value.row] : undefined)
const gridSort = computed(() => {
  const sort = props.state.sort
  const column = sort ? pageResult.value?.columns.findIndex((column) => column.name === sort.column) : undefined
  return sort && column !== undefined && column !== -1 ? { column, direction: sort.direction } : undefined
})
const draftPreview = computed(() => {
  const result = pageResult.value
  const changes = new Set<string>()
  const deleted = new Set<number>()
  if (!result) return { rows: [], changes, deleted }
  const byKey = new Map<string, number>()
  result.keys.forEach((key, index) => {
    if (key) byKey.set(JSON.stringify(key), index)
  })
  const rows = [...result.rows]
  for (const draft of props.state.drafts) {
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
})

const selectedRow = computed<SelectedRow | undefined>(() => {
  const position = selection.value
  const result = pageResult.value
  if (!position || !result || loading.value || props.state.view !== 'data') return
  const values = draftPreview.value.rows[position.row]
  if (values) return { columns: result.columns, values, number: result.rowOffset + position.row + 1, column: position.column }
})

const request = computed<PageInput>(() => ({
  table: props.table, columns: props.state.columns, filters: props.state.appliedFilters,
  sort: props.state.sort, page: props.state.page, perPage: props.state.perPage,
}))

const references = computed(() => {
  const position = cellPosition.value
  const result = pageResult.value
  const keys = structure.value?.foreignKeys ?? []
  if (!position || !result) return []
  return keys.filter((key) => key.column === result.columns[position.column]?.name).flatMap((key) => {
    const parts = keys.filter((part) => part.name === key.name)
    const filters = parts.map((part): Filter | undefined => {
      const index = result.columns.findIndex(({ name }) => name === part.column)
      const value = draftPreview.value.rows[position.row]?.[index]
      return typeof value === 'string' && !value.endsWith('…') ? { column: part.referencedColumn, value, operator: 'eq', second: '' } : undefined
    })
    return filters.every((filter) => filter !== undefined)
      ? [{ name: key.name, table: { schema: key.referencedSchema, name: key.referencedTable }, filters }]
      : []
  })
})

function inspectCell(row: number, column: number) {
  const result = pageResult.value
  const field = result?.columns[column]
  const value = draftPreview.value.rows[row]?.[column]
  if (!result || !field || value === undefined) return
  const key = result.keys[row]
  cellPosition.value = { row, column }
  const clipped = typeof value === 'string' && value.endsWith('…')
  const load = key && clipped && !draftPreview.value.changes.has(`${row}:${column}`)
    ? () => api.cell(props.sessionId, props.table, field.name, key)
    : undefined
  void cellInspector.value?.open({ title: field.name, value, clipped, load })
}

function inspectSelectedField(column: number) {
  if (selection.value) inspectCell(selection.value.row, column)
}

defineExpose({ selectedRow, inspectSelectedField })

async function loadStructure() {
  const version = ++structureVersion
  try {
    const result = await api.structure(props.sessionId, props.table)
    if (version === structureVersion) structure.value = result
  } catch (problem) {
    if (version === structureVersion && props.state.view === 'structure') error.value = problem
  }
}

async function loadPage() {
  const version = ++loadingVersion
  const { view } = props.state
  if (view === 'structure') {
    loading.value = false
    return
  }
  loading.value = true
  error.value = undefined
  selection.value = null
  cellInspector.value?.close()
  try {
    const next = await api.tablePage(props.sessionId, request.value)
    if (version !== loadingVersion) return
    pageResult.value = next
    emit('read', next)
  } catch (problem) {
    if (version === loadingVersion) {
      error.value = problem
      pageResult.value = undefined
    }
  } finally {
    if (version === loadingVersion) loading.value = false
  }
}

function refresh() {
  if (props.state.view === 'structure') {
    error.value = undefined
    void loadStructure()
  } else {
    void loadPage()
    if (!structure.value) void loadStructure()
  }
}

onMounted(() => {
  void loadStructure()
  void loadPage()
})
onUnmounted(() => { loadingVersion++; structureVersion++ })
watch(() => props.revision, () => { void loadStructure() })

watch(() => [props.state.page, props.state.perPage, props.state.columns, props.state.appliedFilters, props.state.sort, props.state.view, props.revision], () => {
  if (props.state.view === 'structure' && !structure.value) void loadStructure()
  void loadPage()
})

function showFilters() {
  props.state.filtersOpen = !props.state.filtersOpen
  if (props.state.filtersOpen && !props.state.filters.length && fields.value.length) {
    props.state.filters = [{ id: 1, column: fields.value[0].name, enabled: true, operator: 'eq', value: '', second: '' }]
  }
}

function showStructure() {
  if (props.state.schemaView === 'definition') props.state.schemaView = 'columns'
  props.state.view = 'structure'
}

function applyFilters() {
  props.state.page = 0
  props.state.appliedFilters = props.state.filters.filter((filter) => filter.enabled).map(({ column, operator, value, second }) => ({ column, operator, value, second }))
}

function toggleColumn(name: string) {
  const visible = props.state.columns.length ? props.state.columns : fields.value.map((field) => field.name)
  const next = visible.includes(name) ? visible.filter((column) => column !== name) : [...visible, name]
  if (!next.length) return
  props.state.columns = fields.value.filter((field) => next.includes(field.name)).map((field) => field.name)
  props.state.page = 0
}

function resetColumns() {
  props.state.columns = []
  props.state.page = 0
  columnMenu.value?.removeAttribute('open')
}

function sortBy(index: number) {
  const name = pageResult.value?.columns[index]?.name
  if (!name || loading.value) return
  const current = props.state.sort
  props.state.sort = current?.column === name ? (current.direction === 'asc' ? { column: name, direction: 'desc' } : null) : { column: name, direction: 'asc' }
  props.state.page = 0
}

function enterPage(event: Event) {
  const input = event.target as HTMLInputElement
  if (Number.isSafeInteger(input.valueAsNumber) && input.valueAsNumber > 0 && input.valueAsNumber <= 4_294_967_296) {
    props.state.page = input.valueAsNumber - 1
  }
  input.value = String(props.state.page + 1)
}

function startEdit(row: number, column: number) {
  const result = pageResult.value
  if (!result || !result.editable[row]?.[column] || writeBlocked.value || draftPreview.value.deleted.has(row)) {
    inspectCell(row, column)
    return
  }
  const key = result.keys[row]
  const meta = fields.value.find((field) => field.name === result.columns[column]?.name)
  if (!key || !meta) return
  const previous = result.rows[row][column]
  editing = { key, name: meta.name, previous, label: result.rowOffset + row + 1 }
  dialog.value?.edit(meta, draftPreview.value.rows[row][column])
}

function startInsert() {
  if (writeBlocked.value || !structure.value?.writable) return
  editing = undefined
  dialog.value?.insert(insertableFields.value)
}

async function duplicateRow() {
  const key = selectedKey.value
  if (!key || writeBlocked.value || !structure.value?.writable || draftPreview.value.deleted.has(selection.value?.row ?? -1)) return
  const version = loadingVersion
  copyingRow.value = true
  error.value = undefined
  try {
    const values = await api.duplicateRowValues(props.sessionId, props.table, key)
    if (version !== loadingVersion || actionBlocked.value || props.readOnly) return
    for (const { change } of props.state.drafts) {
      if (change.action === 'insert' || !sameKey(change.key, key)) continue
      if (change.action === 'delete') return
      if (Object.hasOwn(values, change.column)) values[change.column] = change.value
    }
    editing = undefined
    dialog.value?.insert(insertableFields.value, values)
  } catch (problem) {
    if (version === loadingVersion) error.value = problem
  } finally {
    copyingRow.value = false
  }
}

function stageCells(cells: { key: Key; name: string; previous: string | null; label: number; value: string | null }[]) {
  const state = props.state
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
  if (next.length > 500) { error.value = t('pasteUnavailable'); return }
  replaceDrafts(state, next)
  emit('showChanges')
}

function stage(values: Record<string, string | null>) {
  if (writeBlocked.value) return
  const state = props.state
  if (editing) {
    const value = values[editing.name]
    if (value !== undefined) stageCells([{ ...editing, value }])
  } else {
    replaceDrafts(state, [...state.drafts, { id: ++state.nextDraft, order: nextDraftOrder(), change: { action: 'insert', values } }])
    emit('showChanges')
  }
}

function pasteCells(anchor: CellPosition, rows: Row[] | undefined) {
  const result = pageResult.value
  if (writeBlocked.value || !result) return
  error.value = undefined
  if (!rows || !rows.length) { error.value = t('pasteUnavailable'); return }
  const changes = []
  const encoder = new TextEncoder()
  for (const [offset, row] of rows.entries()) {
    const gridRow = anchor.row + offset
    const key = result.keys[gridRow]
    if (!key || draftPreview.value.deleted.has(gridRow)) { error.value = t('pasteUnavailable'); return }
    for (const [position, value] of row.entries()) {
      const column = anchor.column + position
      const name = result.columns[column]?.name
      if (!name || !result.editable[gridRow]?.[column]
        || (value === null && !fields.value.find((field) => field.name === name)?.nullable)
        || (value !== null && encoder.encode(value).length > 64 * 1024)) {
        error.value = t('pasteUnavailable')
        return
      }
      changes.push({ key, name, value, previous: result.rows[gridRow][column], label: result.rowOffset + gridRow + 1 })
    }
  }
  stageCells(changes)
}

function stageDelete(row: number) {
  const result = pageResult.value
  const key = result?.keys[row]
  if (!key || !result || writeBlocked.value || draftPreview.value.deleted.has(row)) return
  const state = props.state
  const otherRows = state.drafts.filter((draft) => draft.change.action === 'insert' || !sameKey(draft.change.key, key))
  replaceDrafts(state, [...otherRows, { id: ++state.nextDraft, order: nextDraftOrder(), label: result.rowOffset + row + 1, change: { action: 'delete', key } }])
  emit('showChanges')
}

function shortcuts(event: KeyboardEvent) {
  if (!event.metaKey && !event.ctrlKey) return
  if (event.key.toLowerCase() === 'r') {
    event.preventDefault()
    if (!actionBlocked.value) refresh()
  }
}
</script>

<template>
  <div class="table-browser" @keydown="shortcuts">
    <section class="table-main">
      <header class="table-context">
        <div class="table-heading"><Table2 :size="16" /><span>{{ table.schema }}</span><span class="path-separator">/</span><strong>{{ table.name }}</strong></div>
        <div v-if="structure" class="table-properties">
          <span v-if="structure.engine" :title="t('databaseEngine')">{{ structure.engine }}</span>
          <span v-if="structure.collation" :title="t('collation')">{{ structure.collation }}</span>
        </div>
      </header>

      <template v-if="state.view === 'data'">
        <TableFilters v-if="state.filtersOpen" :id="filterFormId" v-model="state.filters" :fields="fields" @apply="applyFilters" />
        <div class="catalog-toolbar data-toolbar">
          <span v-if="pageResult && !loading" class="query-time" :title="t('executionTime')">{{ number.format(pageResult.elapsedMs) }} ms</span>
          <div class="table-navigation">
            <div class="page-controls">
              <select v-model.number="state.perPage" class="select select-xs page-size" :aria-label="t('perPage')" @change="state.page = 0"><option v-for="size in [25, 50, 100, 250]" :key="size" :value="size">{{ size }}</option></select>
              <button class="icon-button" :title="t('previousPage')" :aria-label="t('previousPage')" :disabled="!state.page || loading" @click="state.page--"><ChevronLeft :size="16" /></button>
              <input class="page-input" type="number" min="1" :value="state.page + 1" :aria-label="t('pageNumber')" :disabled="loading" @change="enterPage" @keydown.enter="($event.target as HTMLInputElement).blur()" />
              <button class="icon-button" :title="t('nextPage')" :aria-label="t('nextPage')" :disabled="loading || !pageResult?.hasNext" @click="state.page++"><ChevronRight :size="16" /></button>
            </div>
            <span v-if="loading" class="table-range" role="status">{{ t('loadingPage') }}</span>
            <span v-else-if="pageResult?.rows.length" class="table-range">{{ t('foundRange', { first: number.format(pageResult.rowOffset + 1), last: number.format(pageResult.rowOffset + pageResult.rows.length) }) }} <template v-if="structure?.estimated != null && !state.appliedFilters.length">· {{ t('estimatedTotal', { count: number.format(structure.estimated) }) }}</template></span>
            <span v-else class="table-range">{{ t('noRows') }}</span>
          </div>
          <div class="toolbar-group table-read-actions">
            <button type="button" class="icon-button" :title="t('exportCsv')" :aria-label="t('exportCsv')" :disabled="actionBlocked" @click="emit('export', { kind: 'table', request })"><Download :size="15" /></button>
            <button v-if="state.sort" class="icon-button" :title="t('clearSort')" :aria-label="t('clearSort')" @click="state.sort = null; state.page = 0"><RotateCcw :size="14" /></button>
            <details ref="columnMenu" class="toolbar-menu">
              <summary class="btn btn-xs connect-button"><Columns3 :size="14" /> {{ t('columns') }}</summary>
              <div class="toolbar-popover columns-popover">
                <button class="btn btn-xs btn-ghost" @click="resetColumns">{{ t('allColumns') }}</button>
                <label v-for="field in fields" :key="field.name">
                  <input type="checkbox" class="checkbox checkbox-xs checkbox-primary" :checked="!state.columns.length || state.columns.includes(field.name)" :disabled="state.columns.length === 1 && state.columns[0] === field.name" @change="toggleColumn(field.name)" /> {{ field.name }}
                </label>
              </div>
            </details>
            <button class="btn btn-xs connect-button" :aria-expanded="state.filtersOpen" @click="showFilters"><ListFilter :size="14" /> {{ state.appliedFilters.length ? t('filtersCount', { count: state.appliedFilters.length }) : t('filters') }}</button>
            <button v-if="state.filtersOpen" type="submit" :form="filterFormId" class="btn btn-xs btn-primary" :disabled="actionBlocked"><Check :size="14" /> {{ t('applyFilters') }}</button>
            <button v-else class="btn btn-xs btn-primary" :title="t('refreshData')" :disabled="actionBlocked" @click="refresh"><RefreshCw :size="14" /> {{ t('refresh') }}</button>
          </div>
        </div>
      </template>

      <div v-if="error" class="result-notice error-text" role="alert"><CircleAlert :size="16" /> {{ translatedIssue(error) }}</div>
      <template v-if="state.view === 'data'">
        <p v-if="structure && !structure.writable" class="table-hint">{{ t('readOnlyView') }}</p>
        <p v-else-if="structure && !fields.some((field) => field.primary)" class="table-hint">{{ t('noPrimaryKey') }}</p>
        <p v-if="pageResult?.clipped" class="table-hint">{{ t('clipped') }}</p>
        <ResultGrid v-if="pageResult" v-model:selection="selection" :columns="pageResult.columns" :rows="draftPreview.rows" :first-row="pageResult.rowOffset" :total="pageResult.rowOffset + pageResult.rows.length + (pageResult.hasNext ? 1 : 0)" sortable :sort-disabled="loading" :sort="gridSort" :changes="draftPreview.changes" :deleted="draftPreview.deleted" :editing-enabled="!writeBlocked" @sort="sortBy" @edit="startEdit" @delete="stageDelete" @inspect="inspectCell" @paste="pasteCells" />
        <div v-else class="table-placeholder"></div>
        <CellInspector ref="cellInspector" @close="cellPosition = undefined">
          <button v-for="target in references" :key="target.name" class="btn btn-xs connect-button" @click="emit('reference', target.table, target.filters)">{{ t('followForeignKey', { name: target.name }) }}</button>
        </CellInspector>
      </template>
      <StructureView v-else-if="structure" v-model="state.schemaView" v-model:applying="applyingIndex" :structure="structure" :table="table" :session-id="sessionId" :busy="busy || !!readOnly" @refresh="refresh" @journal="emit('indexJournal', $event)" @open-table="emit('reference', $event, [])" />
      <p v-else-if="!error" class="table-placeholder" role="status">{{ t('loadingSchema') }}</p>

      <footer class="table-footer">
        <div class="toolbar-group" role="group" :aria-label="t('tableViews')">
          <button type="button" class="btn btn-xs connect-button" :aria-pressed="state.view === 'data'" @click="state.view = 'data'"><Table2 :size="14" /> {{ t('data') }}</button>
          <button type="button" class="btn btn-xs connect-button" :aria-pressed="state.view === 'structure' && state.schemaView !== 'definition'" @click="showStructure"><TableProperties :size="14" /> {{ t('structure') }}</button>
          <button v-if="state.view === 'structure'" type="button" class="btn btn-xs connect-button" :aria-pressed="state.schemaView === 'definition'" @click="state.schemaView = 'definition'"><CodeXml :size="14" /> {{ t('definition') }}</button>
        </div>
        <div v-if="state.view === 'data'" class="toolbar-group table-row-actions">
          <button type="button" class="icon-button" :disabled="!selection" :title="t('showCell')" :aria-label="t('showCell')" @click="selection && inspectCell(selection.row, selection.column)"><Maximize2 :size="14" /></button>
          <button type="button" class="icon-button" :disabled="!selectedKey || !structure?.writable || writeBlocked || draftPreview.deleted.has(selection?.row ?? -1)" :title="t('duplicateRow')" :aria-label="t('duplicateRow')" @click="duplicateRow"><CopyPlus :size="15" /></button>
          <button class="icon-button" :disabled="!selectedKey || writeBlocked || draftPreview.deleted.has(selection?.row ?? -1)" :title="t('deleteRow')" :aria-label="t('deleteRow')" @click="selection && stageDelete(selection.row)"><Trash2 :size="15" /></button>
          <button class="btn btn-xs connect-button" :disabled="!structure?.writable || writeBlocked" @click="startInsert"><Plus :size="14" /> {{ t('insertRow') }}</button>
        </div>
      </footer>
    </section>
    <RowEditDialog ref="dialog" @stage="stage" />
  </div>
</template>
