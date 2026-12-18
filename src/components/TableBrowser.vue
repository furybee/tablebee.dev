<script setup lang="ts">
import { computed, ref, useId } from 'vue'
import { Bookmark, Check, ChevronLeft, ChevronRight, CircleAlert, CodeXml, Columns3, CopyPlus, Download, ListFilter, Maximize2, Plus, RefreshCw, RotateCcw, Table2, TableProperties, Trash2, Upload } from '@lucide/vue'
import { api, type DatabaseEngine, type ExportSource, type Filter, type DdlOutcome, type Row, type RowFormat, type TablePage, type TableRef } from '../api'
import { dismissDetails } from '../details-menu'
import type { CellPosition } from '../grid-transfer'
import { clipboardRows } from '../copy-rows'
import { useTableData } from '../table-data'
import { number, t, translatedIssue } from '../i18n'
import { editsFromPaste, nextDraftOrder, overlayDuplicateValues, previewDrafts, replaceDrafts, sameKey, stageCellDrafts, type CellEdit, type TableState } from '../table-state'
import CellInspector from './CellInspector.vue'
import ResultGrid from './ResultGrid.vue'
import RowEditDialog from './RowEditDialog.vue'
import type { SelectedRow } from './RowDetails.vue'
import StructureView from './StructureView.vue'
import TableFilters from './TableFilters.vue'
import ExportDialog from './ExportDialog.vue'
import CsvImportDialog from './CsvImportDialog.vue'
import TableViewsDialog from './TableViewsDialog.vue'

const props = defineProps<{ table: TableRef; sessionId: number; state: TableState; busy: boolean; revision: number; readOnly?: boolean; sqlite?: boolean; schemaEditable?: boolean; engine: DatabaseEngine }>()
const emit = defineEmits<{ read: [page: TablePage]; showChanges: []; indexJournal: [outcome: DdlOutcome]; export: [source: ExportSource]; reference: [table: TableRef, filters: Filter[]] }>()
const applyingIndex = defineModel<boolean>('applyingIndex', { required: true })
const copyingRow = ref(false)
const columnMenu = ref<HTMLDetailsElement>()
const filterFormId = useId()
dismissDetails(columnMenu)
const dialog = ref<InstanceType<typeof RowEditDialog>>()
const exportingDialog = ref<InstanceType<typeof ExportDialog>>()
const importingDialog = ref<InstanceType<typeof CsvImportDialog>>()
const viewsDialog = ref<InstanceType<typeof TableViewsDialog>>()
const cellInspector = ref<InstanceType<typeof CellInspector>>()
const cellPosition = ref<CellPosition>()
const selection = ref<CellPosition | null>(null)
let editing: Omit<CellEdit, 'value'> | undefined

const {
  structure, pageResult, error, loading, fields, gridSort, request, refresh, showFilters, showStructure,
  applyFilters, applySavedView, toggleColumn, resetColumns, sortBy, enterPage, pageVersion,
} = useTableData(props, () => {
  selection.value = null
  cellInspector.value?.close()
}, (page) => emit('read', page))


const insertableFields = computed(() => fields.value.filter((field) => !field.generated && !/^(?:bit|(?:var)?binary|(?:tiny|long|medium)?blob|geometry|point|linestring|polygon|multipoint|multilinestring|multipolygon|geometrycollection)$/.test(field.dataType)))
const actionBlocked = computed(() => loading.value || props.busy)
const writeBlocked = computed(() => actionBlocked.value || props.readOnly || copyingRow.value)
const selectedKey = computed(() => selection.value ? pageResult.value?.keys[selection.value.row] : undefined)
const draftPreview = computed(() => previewDrafts(pageResult.value, props.state.drafts))
const copyFormats = computed<RowFormat[]>(() => {
  if (pageResult.value?.keys.some((key) => key)) return ['json', 'csv', 'insert']
  return pageResult.value?.clipped ? [] : ['json', 'csv']
})

async function copyRows(indices: number[], format: RowFormat) {
  const result = pageResult.value
  if (!result || copyingRow.value) return
  const keys = indices.map((index) => result.keys[index])
  const version = pageVersion()
  copyingRow.value = true
  try {
    let text
    if (keys.every((key) => key != null)) {
      text = await api.copyRows(props.sessionId, { table: props.table, keys, format })
    } else if (format !== 'insert' && !result.clipped) {
      text = clipboardRows(result.columns, indices.map((index) => result.rows[index]), format)
    } else {
      error.value = t('copyRowsUnavailable')
      return
    }
    if (version === pageVersion()) await navigator.clipboard.writeText(text)
  } catch (problem) {
    if (version === pageVersion()) error.value = problem
  } finally { copyingRow.value = false }
}

function stageImport(rows: Record<string, string | null>[]) {
  if (writeBlocked.value || props.state.drafts.length + rows.length > 500) return
  const drafts = rows.map((values) => ({
    id: ++props.state.nextDraft, order: nextDraftOrder(), change: { action: 'insert' as const, values },
  }))
  replaceDrafts(props.state, [...props.state.drafts, ...drafts])
  emit('showChanges')
}

const selectedRow = computed<SelectedRow | undefined>(() => {
  const position = selection.value
  const result = pageResult.value
  if (!position || !result || loading.value || props.state.view !== 'data') return
  const values = draftPreview.value.rows[position.row]
  if (values) return { columns: result.columns, values, number: result.rowOffset + position.row + 1, column: position.column }
})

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
  const version = pageVersion()
  copyingRow.value = true
  error.value = undefined
  try {
    const values = await api.duplicateRowValues(props.sessionId, props.table, key)
    if (version !== pageVersion() || actionBlocked.value || props.readOnly) return
    if (!overlayDuplicateValues(props.state.drafts, key, values)) return
    editing = undefined
    dialog.value?.insert(insertableFields.value, values)
  } catch (problem) {
    if (version === pageVersion()) error.value = problem
  } finally {
    copyingRow.value = false
  }
}

function stageCells(cells: readonly CellEdit[]) {
  if (stageCellDrafts(props.state, cells)) emit('showChanges')
  else error.value = t('pasteUnavailable')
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
  const changes = editsFromPaste(result, fields.value, draftPreview.value.deleted, anchor, rows)
  if (!changes) {
    error.value = t('pasteUnavailable')
    return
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
        <TableFilters v-if="state.filtersOpen" :id="filterFormId" v-model="state.filters" :fields="fields" :sqlite="sqlite" @apply="applyFilters" />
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
            <button type="button" class="icon-button" :title="t('exportTable')" :aria-label="t('exportTable')" :disabled="actionBlocked" @click="exportingDialog?.openTable(request)"><Download :size="15" /></button>
            <button type="button" class="icon-button" :title="t('importCsv')" :aria-label="t('importCsv')" :disabled="writeBlocked || !structure?.writable" @click="importingDialog?.open()"><Upload :size="15" /></button>
            <button type="button" class="icon-button" :title="t('savedViews')" :aria-label="t('savedViews')" :disabled="actionBlocked" @click="viewsDialog?.open()"><Bookmark :size="15" /></button>
            <button v-if="state.sort" class="icon-button" :title="t('clearSort')" :aria-label="t('clearSort')" @click="state.sort = null; state.page = 0"><RotateCcw :size="14" /></button>
            <details ref="columnMenu" class="toolbar-menu">
              <summary class="btn btn-xs connect-button"><Columns3 :size="14" /> {{ t('columns') }}</summary>
              <div class="toolbar-popover columns-popover">
                <button class="btn btn-xs btn-ghost" @click="resetColumns(); columnMenu?.removeAttribute('open')">{{ t('allColumns') }}</button>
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
        <p v-if="structure && (readOnly || !structure.writable)" class="table-hint">{{ t('readOnlyView') }}</p>
        <p v-else-if="structure && !fields.some((field) => field.primary)" class="table-hint">{{ t('noPrimaryKey') }}</p>
        <p v-if="pageResult?.clipped" class="table-hint">{{ t('clipped') }}</p>
        <ResultGrid v-if="pageResult" v-model:selection="selection" :columns="pageResult.columns" :rows="draftPreview.rows" :first-row="pageResult.rowOffset" :total="pageResult.rowOffset + pageResult.rows.length + (pageResult.hasNext ? 1 : 0)" sortable :sort-disabled="loading" :sort="gridSort" :changes="draftPreview.changes" :deleted="draftPreview.deleted" :editing-enabled="!writeBlocked" :copy-formats="copyFormats" @copy-rows="copyRows" @sort="sortBy" @edit="startEdit" @delete="stageDelete" @inspect="inspectCell" @paste="pasteCells" />
        <div v-else class="table-placeholder"></div>
        <CellInspector ref="cellInspector" @close="cellPosition = undefined">
          <button v-for="target in references" :key="target.name" class="btn btn-xs connect-button" @click="emit('reference', target.table, target.filters)">{{ t('followForeignKey', { name: target.name }) }}</button>
        </CellInspector>
      </template>
      <StructureView v-else-if="structure" v-model="state.schemaView" v-model:applying="applyingIndex" :structure="structure" :table="table" :session-id="sessionId" :busy="busy || !!readOnly" :schema-editable="schemaEditable" @refresh="refresh" @journal="emit('indexJournal', $event)" @open-table="emit('reference', $event, [])" />
      <p v-else-if="!error" class="table-placeholder" role="status">{{ t('loadingSchema') }}</p>

      <footer class="table-footer">
        <div class="toolbar-group" role="group" :aria-label="t('tableViews')">
          <button type="button" class="btn btn-xs connect-button" :aria-pressed="state.view === 'data'" @click="state.view = 'data'"><Table2 :size="14" /> {{ t('data') }}</button>
          <button type="button" class="btn btn-xs connect-button" :aria-pressed="state.view === 'structure' && state.schemaView !== 'definition'" @click="showStructure"><TableProperties :size="14" /> {{ t('structure') }}</button>
          <button v-if="state.view === 'structure' && structure?.ddl" type="button" class="btn btn-xs connect-button" :aria-pressed="state.schemaView === 'definition'" @click="state.schemaView = 'definition'"><CodeXml :size="14" /> {{ t('definition') }}</button>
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
    <ExportDialog ref="exportingDialog" :engine="engine" @export="emit('export', $event)" />
    <CsvImportDialog ref="importingDialog" :session-id="sessionId" :table="table" :fields="insertableFields" :busy="writeBlocked" :capacity="500 - state.drafts.length" @stage="stageImport" />
    <TableViewsDialog ref="viewsDialog" :session-id="sessionId" :request="request" @apply="applySavedView" />
  </div>
</template>
