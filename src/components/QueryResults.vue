<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ChevronLeft, ChevronRight, CircleAlert, Download, Table2 } from '@lucide/vue'
import { PAGE_ROWS, type ExportSource, type RowFormat } from '../api'
import type { CellPosition } from '../grid-transfer'
import { clipboardRows } from '../copy-rows'
import { number, t, translatedIssue } from '../i18n'
import type { QueryResultView } from '../query'
import CellInspector from './CellInspector.vue'
import ResultGrid from './ResultGrid.vue'
import type { SelectedRow } from './RowDetails.vue'

const props = defineProps<{
  result: QueryResultView
  tabId: number
  connected: boolean
  exportBlocked: boolean
}>()
const emit = defineEmits<{ export: [source: Extract<ExportSource, { kind: 'cached' }>] }>()

const { id, status, set, setIndex, page, pageCount, rows, error, isActiveRun, sort, sorting, selectPage, selectSet, sortBy } = props.result
const inspector = ref<InstanceType<typeof CellInspector>>()
const selection = ref<CellPosition | null>(null)
const firstRow = computed(() => page.value * PAGE_ROWS)
const lastRow = computed(() => Math.min(set.value?.rowCount ?? 0, firstRow.value + PAGE_ROWS))
watch([() => props.tabId, id, setIndex, page, sort], () => { selection.value = null })

const selectedRow = computed<SelectedRow | undefined>(() => {
  const position = selection.value
  const columns = set.value?.columns
  if (!position || !columns) return
  const values = rows.value[position.row]
  if (values) return { columns, values, number: firstRow.value + position.row + 1, column: position.column }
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

function enterPage(event: Event) {
  const input = event.target as HTMLInputElement
  selectPage(Math.trunc(input.valueAsNumber) - 1)
  input.value = String(page.value + 1)
}

function inspect(row: number, column: number) {
  const field = set.value?.columns[column]
  const value = rows.value[row]?.[column]
  if (!field || value === undefined) return
  const clipped = !!set.value?.clipped && typeof value === 'string' && value.endsWith('…')
  void inspector.value?.open({ title: field.name, value, clipped })
}

function inspectSelectedField(column: number) {
  if (selection.value) inspect(selection.value.row, column)
}
async function copyRows(indices: number[], format: RowFormat) {
  const current = set.value
  if (!current || current.clipped || format === 'insert') return
  try {
    await navigator.clipboard.writeText(clipboardRows(current.columns, indices.map((index) => rows.value[index]), format))
  } catch (problem) { error.value = problem }
}

defineExpose({ selectedRow, inspectSelectedField })
</script>

<template>
  <section class="result-panel" :aria-label="t('results')">
    <div class="section-bar results-bar">
      <h2>{{ t('results') }}</h2>
      <div v-if="status && status.sets.length > 1" class="result-set-picker">
        <label class="sr-only" for="result-set">{{ t('resultSet') }}</label>
        <select id="result-set" class="select select-xs" :value="setIndex" @change="selectSet(Number(($event.target as HTMLSelectElement).value))">
          <option v-for="(_, index) in status.sets" :key="index" :value="index">{{ t('resultNumber', { number: index + 1 }) }}</option>
        </select>
      </div>
      <button v-if="id !== undefined && set?.columns.length" class="icon-button" :title="t('exportResult')" :aria-label="t('exportResult')" :disabled="exportBlocked || sorting" @click="emit('export', { kind: 'cached', id, set: setIndex })"><Download :size="15" /></button>
      <div v-if="isActiveRun || sorting" class="progress-label" role="status"><span class="loading loading-spinner loading-xs"></span> {{ t(sorting ? 'sorting' : 'reading') }}</div>
    </div>
    <div v-if="error || status?.message" class="result-notice" :class="{ 'error-text': error || status?.state === 'error' }" role="status">
      <CircleAlert :size="16" /><span>{{ translatedIssue(error || status?.message) }}<template v-if="status?.sessionReset"> {{ t('sessionReset') }}</template></span>
    </div>
    <div v-else-if="status?.sessionReset" class="result-notice" role="status"><CircleAlert :size="16" /> {{ t('sessionReset') }}</div>
    <div v-if="status?.warning" class="result-notice" role="status"><CircleAlert :size="16" /> {{ translatedIssue(status.warning) }}</div>
    <div v-if="set?.clipped" class="result-notice" role="status"><CircleAlert :size="16" /> {{ t('clipped') }}</div>
    <ResultGrid v-if="set?.columns.length" :key="`${id}:${setIndex}`" v-model:selection="selection" :columns="set.columns" :rows="rows" :first-row="firstRow" :total="set.rowCount" :copy-formats="set.clipped ? [] : ['json', 'csv']" sortable :sort-disabled="isActiveRun || sorting" :sort="sort" @sort="sortBy" @inspect="inspect" @copy-rows="copyRows" />
    <div v-else class="result-placeholder">
      <div class="placeholder-icon"><Table2 :size="24" :stroke-width="1.5" /></div>
      <template v-if="set && set.affectedRows !== null"><h3>{{ t('executed') }}</h3><p>{{ t(set.affectedRows === '1' ? 'affectedRow' : 'affectedRows', { count: number.format(BigInt(set.affectedRows)) }) }}</p></template>
      <template v-else-if="isActiveRun"><h3>{{ t('waiting') }}</h3><p>{{ t('waitingForRows') }}</p></template>
      <template v-else><h3>{{ t('noResults') }}</h3><p>{{ t(connected ? 'runForResults' : 'connectForResults') }}</p></template>
    </div>
    <CellInspector :key="`${id}:${setIndex}:${page}`" ref="inspector" />
    <div v-if="set?.columns.length" class="paging-bar">
      <span v-if="set.rowCount">{{ pagingLabel }}</span>
      <span v-else>{{ t('noRows') }}</span>
      <div class="page-controls">
        <button class="icon-button" :title="t('previousPage')" :aria-label="t('previousPage')" :disabled="page === 0" @click="selectPage(page - 1)"><ChevronLeft :size="16" /></button>
        <input class="page-input" type="number" min="1" :max="pageCount" :value="page + 1" :aria-label="t('pageNumber')" @change="enterPage" @keydown.enter="($event.target as HTMLInputElement).blur()" />
        <span>/ {{ number.format(pageCount) }}</span>
        <button class="icon-button" :title="t('nextPage')" :aria-label="t('nextPage')" :disabled="page + 1 >= pageCount" @click="selectPage(page + 1)"><ChevronRight :size="16" /></button>
      </div>
    </div>
  </section>
</template>
