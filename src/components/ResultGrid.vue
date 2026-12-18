<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { ArrowDown, ArrowUp, ArrowUpDown } from '@lucide/vue'
import type { Column, Direction, Row, RowFormat } from '../api'
import { t } from '../i18n'
import { COLUMN_WIDTH, GUTTER, HEADER_HEIGHT, ROW_HEIGHT, useGridViewport } from '../grid-viewport'
import { parseTsv, toTsv, type CellPosition } from '../grid-transfer'

const props = defineProps<{
  columns: Column[]; rows: Row[]; firstRow: number; total: number
  sortable?: boolean; sortDisabled?: boolean; sort?: { column: number; direction: Direction }
  changes?: ReadonlySet<string>; deleted?: ReadonlySet<number>; editingEnabled?: boolean
  copyFormats?: RowFormat[]
}>()
const selection = defineModel<CellPosition | null>('selection')
const emit = defineEmits<{ sort: [column: number]; edit: [row: number, column: number]; delete: [row: number]; inspect: [row: number, column: number]; paste: [anchor: CellPosition, rows: Row[] | undefined]; copyRows: [rows: number[], format: RowFormat] }>()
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
const { viewport, fromColumn, fromRow, visibleColumns, visibleRows, windowStyle, scroll, measure, revealCell } =
  useGridViewport(() => props.columns, () => props.rows)

function pick(row: number, column: number, extend = false) {
  anchor.value = extend ? anchor.value ?? selection.value ?? { row, column } : undefined
  selection.value = { row, column }
  viewport.value?.focus({ preventScroll: true })
}

function navigate(event: KeyboardEvent) {
  if (!props.rows.length || !props.columns.length || event.target !== viewport.value) return
  const active = selection.value
  if (active && (event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10'))) {
    if (!props.copyFormats?.length) return
    event.preventDefault()
    const box = viewport.value?.getBoundingClientRect()
    showCopyMenu(active.row, (box?.left ?? 0) + 10, (box?.top ?? 0) + 10)
    return
  }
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
  revealCell(row, column)
}

watch(() => props.firstRow, () => {
  anchor.value = undefined
  selection.value = null
  copyMenu.value = undefined
  if (viewport.value) viewport.value.scrollTop = 0
  measure()
})

const menuElement = ref<HTMLDivElement>()
const copyMenu = ref<{ x: number; y: number; rows: number[] }>()
function showCopyMenu(row: number, x: number, y: number) {
  const box = range.value
  const rows = box && row >= box.top && row <= box.bottom
    ? Array.from({ length: box.bottom - box.top + 1 }, (_, index) => box.top + index)
    : [row]
  copyMenu.value = { x: Math.max(0, Math.min(x, innerWidth - 205)), y: Math.max(0, Math.min(y, innerHeight - 130)), rows }
  requestAnimationFrame(() => menuElement.value?.querySelector('button')?.focus())
}
function contextMenu(event: MouseEvent, row: number) {
  if (!props.copyFormats?.length) return
  event.preventDefault()
  showCopyMenu(row, event.clientX, event.clientY)
}
function dismissMenu(event: PointerEvent) {
  if (!menuElement.value?.contains(event.target as Node)) copyMenu.value = undefined
}
function chooseCopy(rows: number[], format: RowFormat) {
  emit('copyRows', rows, format)
  copyMenu.value = undefined
  viewport.value?.focus({ preventScroll: true })
}
onMounted(() => window.addEventListener('pointerdown', dismissMenu))
onUnmounted(() => window.removeEventListener('pointerdown', dismissMenu))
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
          @contextmenu="contextMenu($event, fromRow + index)"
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
    <Teleport to="body">
      <div v-if="copyMenu" ref="menuElement" class="row-copy-menu" role="group" :aria-label="t('copyRowsAs')"
        :style="{ left: `${copyMenu.x}px`, top: `${copyMenu.y}px` }"
        @keydown.esc.stop.prevent="copyMenu = undefined; viewport?.focus()">
        <button v-for="format in copyFormats" :key="format" type="button" class="btn btn-ghost btn-sm"
          @click="chooseCopy(copyMenu.rows, format)">{{ t(format === 'json' ? 'copyJson' : format === 'csv' ? 'copyCsv' : 'copyInsert') }}</button>
      </div>
    </Teleport>
  </div>
</template>
