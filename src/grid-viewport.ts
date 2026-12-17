import { computed, onMounted, onUnmounted, ref } from 'vue'
import type { Column, Row } from './api'

export const ROW_HEIGHT = 28
export const HEADER_HEIGHT = 33
export const COLUMN_WIDTH = 174
export const GUTTER = 57
const OVERSCAN = 3

export function useGridViewport(columns: () => readonly Column[], rows: () => readonly Row[]) {
  const viewport = ref<HTMLElement>()
  const left = ref(0)
  const top = ref(0)
  const width = ref(0)
  const height = ref(0)
  let observer: ResizeObserver | undefined
  let frame = 0

  const fromColumn = computed(() => Math.max(0, Math.floor(left.value / COLUMN_WIDTH) - OVERSCAN))
  const toColumn = computed(() => Math.min(columns().length, Math.ceil((left.value + width.value - GUTTER) / COLUMN_WIDTH) + OVERSCAN))
  const visibleColumns = computed(() => columns().slice(fromColumn.value, toColumn.value))
  const fromRow = computed(() => Math.max(0, Math.floor(top.value / ROW_HEIGHT) - OVERSCAN))
  const visibleRows = computed(() => rows().slice(fromRow.value, fromRow.value + Math.ceil(height.value / ROW_HEIGHT) + OVERSCAN * 2))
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

  function revealCell(row: number, column: number) {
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


  return { viewport, fromColumn, fromRow, visibleColumns, visibleRows, windowStyle, scroll, measure, revealCell }
}
