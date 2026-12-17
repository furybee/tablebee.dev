<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { ArrowDown, ArrowUp, ArrowUpDown } from '@lucide/vue'
import type { Column, Direction, Row } from '../api'
import { t } from '../i18n'
import { parseTsv, toTsv, type CellPosition } from '../grid-transfer'

const props = defineProps<{
  columns: Column[]; rows: Row[]; firstRow: number; total: number
  sortable?: boolean; sortDisabled?: boolean; sort?: { column: number; direction: Direction }
  changes?: ReadonlySet<string>; deleted?: ReadonlySet<number>; editingEnabled?: boolean
}>()
const selection = defineModel<CellPosition | null>('selection')
const emit = defineEmits<{ sort: [column: number]; edit: [row: number, column: number]; delete: [row: number]; inspect: [row: number, column: number]; paste: [anchor: CellPosition, rows: Row[] | undefined] }>()
const anchor = ref<CellPosition>()
const range = computed(() => {
  const end = selection.value
  if (!end) return
  const start = anchor.value ?? end
  return { top: Math.min(start.row, end.row), bottom: Math.max(start.row, end.row),
    left: Math.min(start.column, end.column), right: Math.max(start.column, end.column) }
})

function inRange(row: number, column: number) {
  const box = range.value
  return !!box && row >= box.top && row <= box.bottom && column >= box.left && column <= box.right
}

function copy(event: ClipboardEvent) {
  const box = range.value
  if (!box || !event.clipboardData) return
  const rows = props.rows.slice(box.top, box.bottom + 1).map((row) => row.slice(box.left, box.right + 1))
  event.clipboardData.setData('text/plain', toTsv(rows))
  event.preventDefault()
}

function paste(event: ClipboardEvent) {
  const box = range.value
  if (!props.editingEnabled || !box || !event.clipboardData) return
  emit('paste', { row: box.top, column: box.left }, parseTsv(event.clipboardData.getData('text/plain')))
  event.preventDefault()
}
const ROW_HEIGHT = 28
const HEADER_HEIGHT = 33
const COLUMN_WIDTH = 174
const GUTTER = 57
const OVERSCAN = 3

const viewport = ref<HTMLElement>()
const left = ref(0)
const top = ref(0)
const width = ref(0)
const height = ref(0)
let observer: ResizeObserver | undefined
let frame = 0

const fromColumn = computed(() => Math.max(0, Math.floor(left.value / COLUMN_WIDTH) - OVERSCAN))
const toColumn = computed(() => Math.min(props.columns.length, Math.ceil((left.value + width.value - GUTTER) / COLUMN_WIDTH) + OVERSCAN))
const visibleColumns = computed(() => props.columns.slice(fromColumn.value, toColumn.value))
const fromRow = computed(() => Math.max(0, Math.floor(top.value / ROW_HEIGHT) - OVERSCAN))
const visibleRows = computed(() => props.rows.slice(fromRow.value, fromRow.value + Math.ceil(height.value / ROW_HEIGHT) + OVERSCAN * 2))
const windowStyle = computed(() => ({
  left: `${GUTTER + fromColumn.value * COLUMN_WIDTH}px`,
  gridTemplateColumns: `repeat(${visibleColumns.value.length}, ${COLUMN_WIDTH}px)`,
}))

function measure() {
  const element = viewport.value
  if (!element) return
  left.value = element.scrollLeft
  top.value = element.scrollTop
  width.value = element.clientWidth
  height.value = element.clientHeight
}

function scroll() {
  if (frame) return
  frame = requestAnimationFrame(() => {
    frame = 0
    measure()
  })
}

function pick(row: number, column: number, extend = false) {
  anchor.value = extend ? anchor.value ?? selection.value ?? { row, column } : undefined
  selection.value = { row, column }
  viewport.value?.focus({ preventScroll: true })
}

function navigate(event: KeyboardEvent) {
  if (!props.rows.length || !props.columns.length || event.target !== viewport.value) return
  const active = selection.value
  const movement: Partial<Record<string, [number, number]>> = {
    ArrowUp: [-1, 0], ArrowDown: [1, 0], ArrowLeft: [0, -1], ArrowRight: [0, 1],
  }
  const step = movement[event.key]
  if (!step) {
    if (event.key === 'Enter' && active && props.editingEnabled) {
      event.preventDefault()
      emit('edit', active.row, active.column)
    } else if ((event.key === 'Enter' || event.key === ' ') && active) {
      event.preventDefault()
      emit('inspect', active.row, active.column)
    } else if (event.key === 'Delete' && active && props.editingEnabled && range.value?.top === range.value?.bottom) {
      event.preventDefault()
      emit('delete', active.row)
    }
    return
  }

  event.preventDefault()
  const row = active ? Math.min(props.rows.length - 1, Math.max(0, active.row + step[0])) : 0
  const column = active ? Math.min(props.columns.length - 1, Math.max(0, active.column + step[1])) : 0
  pick(row, column, event.shiftKey)
  const scroller = viewport.value
  if (!scroller) return
  const rowStart = row * ROW_HEIGHT
  const columnStart = column * COLUMN_WIDTH
  if (rowStart < scroller.scrollTop) scroller.scrollTop = rowStart
  if (rowStart + ROW_HEIGHT + HEADER_HEIGHT > scroller.scrollTop + scroller.clientHeight) {
    scroller.scrollTop = rowStart + ROW_HEIGHT + HEADER_HEIGHT - scroller.clientHeight
  }
  if (columnStart < scroller.scrollLeft) scroller.scrollLeft = columnStart
  if (columnStart + COLUMN_WIDTH + GUTTER > scroller.scrollLeft + scroller.clientWidth) {
    scroller.scrollLeft = columnStart + COLUMN_WIDTH + GUTTER - scroller.clientWidth
  }
}

onMounted(() => {
  if (!viewport.value) return
  observer = new ResizeObserver(measure)
  observer.observe(viewport.value)
  measure()
})
onUnmounted(() => {
  observer?.disconnect()
  if (frame) cancelAnimationFrame(frame)
})

watch(() => props.firstRow, () => {
  anchor.value = undefined
  selection.value = null
  if (viewport.value) viewport.value.scrollTop = 0
  measure()
})
</script>

<template>
  <div
    ref="viewport"
    class="grid-viewport"
    role="grid"
    :aria-label="t('sqlResults')"
    :aria-rowcount="total + 1"
    :aria-colcount="columns.length + 1"
    tabindex="0"
    @scroll.passive="scroll"
    @keydown="navigate"
    @copy="copy"
    @paste="paste"
  >
    <div class="grid-plane" :style="{ width: `${GUTTER + columns.length * COLUMN_WIDTH}px`, minWidth: '100%' }">
      <div class="data-header" role="row" aria-rowindex="1" :style="{ height: `${HEADER_HEIGHT}px` }">
        <span class="row-index" role="columnheader" :style="{ width: `${GUTTER}px` }">#</span>
        <div class="data-window" role="presentation" :style="windowStyle">
          <span
            v-for="(column, index) in visibleColumns"
            :key="fromColumn + index"
            class="column-label"
            role="columnheader"
            :aria-colindex="fromColumn + index + 2"
            :aria-sort="sort?.column === fromColumn + index ? (sort.direction === 'asc' ? 'ascending' : 'descending') : undefined"
            :title="`${column.name} · ${column.kind}`"
          >
            <button v-if="sortable" class="grid-sort-button" type="button" :disabled="sortDisabled" :aria-label="t('sortColumn', { name: column.name })" @click="emit('sort', fromColumn + index)">
              <strong>{{ column.name }}</strong>
              <small>{{ column.kind }}</small>
              <ArrowUp v-if="sort?.column === fromColumn + index && sort.direction === 'asc'" :size="12" />
              <ArrowDown v-else-if="sort?.column === fromColumn + index" :size="12" />
              <ArrowUpDown v-else class="grid-sort-idle" :size="12" />
            </button>
            <template v-else><strong>{{ column.name }}</strong><small>{{ column.kind }}</small></template>
          </span>
        </div>
      </div>
      <div class="data-body" role="presentation" :style="{ height: `${rows.length * ROW_HEIGHT}px` }">
        <div
          v-for="(row, index) in visibleRows"
          :key="firstRow + fromRow + index"
          role="row"
          class="data-row"
          :class="{ striped: (fromRow + index) % 2 !== 0, 'row-deleted': deleted?.has(fromRow + index), 'row-current': selection?.row === fromRow + index }"
          :aria-rowindex="firstRow + fromRow + index + 2"
          :style="{ top: `${(fromRow + index) * ROW_HEIGHT}px`, height: `${ROW_HEIGHT}px` }"
        >
          <span class="row-index" role="rowheader" :style="{ width: `${GUTTER}px` }" @click="pick(fromRow + index, selection?.column ?? 0)">{{ firstRow + fromRow + index + 1 }}</span>
          <div class="data-window" role="presentation" :style="windowStyle">
            <span
              v-for="(_, columnIndex) in visibleColumns"
              :key="fromColumn + columnIndex"
              class="data-cell"
              role="gridcell"
              :aria-colindex="fromColumn + columnIndex + 2"
              :aria-selected="inRange(fromRow + index, fromColumn + columnIndex)"
              :class="{
                'null-cell': row[fromColumn + columnIndex] === null,
                'cell-selected': inRange(fromRow + index, fromColumn + columnIndex),
                'cell-edited': changes?.has(`${fromRow + index}:${fromColumn + columnIndex}`),
              }"
              @click="pick(fromRow + index, fromColumn + columnIndex, $event.shiftKey)"
              @dblclick="editingEnabled ? emit('edit', fromRow + index, fromColumn + columnIndex) : emit('inspect', fromRow + index, fromColumn + columnIndex)"
              @auxclick.middle.prevent="emit('inspect', fromRow + index, fromColumn + columnIndex)"
              :title="row[fromColumn + columnIndex] ?? 'NULL'"
            >{{ row[fromColumn + columnIndex] ?? 'NULL' }}</span>
          </div>
        </div>
      </div>
      <div v-if="!rows.length" class="grid-empty">{{ t(total ? 'loadingPage' : 'noRows') }}</div>
    </div>
  </div>
</template>
