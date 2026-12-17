import { computed, shallowReactive, ref, shallowRef, watch } from 'vue'
import { api, PAGE_ROWS, type Bindings, type Direction, type QueryStatus, type Row } from './api'

function pause() {
  return new Promise<void>((resolve) => setTimeout(resolve, 150))
}

interface QuerySort { column: number; direction: Direction }
interface Run {
  id?: number
  status?: QueryStatus
  setIndex: number
  page: number
  error?: unknown
  sorts: Record<number, QuerySort | undefined>
  sortVersion: number
  sorting: boolean
}

interface PageRequest {
  id: number
  set: number
  page: number
  version: number
  count: number
}

export function useQuery(activeTab: () => number) {
  const tabs = shallowReactive(new Map<number, Run>())
  const selected = computed(() => tabs.get(activeTab()))
  const owner = ref<number>()
  const rows = shallowRef<Row[]>([])
  const generalError = shallowRef<unknown>()
  const busy = computed(() => owner.value !== undefined)
  const cancelling = ref(false)
  const ownsResult = computed(() => !!selected.value)
  const state = computed(() => selected.value?.status)
  const setIndex = computed(() => selected.value?.setIndex ?? 0)
  const page = computed(() => selected.value?.page ?? 0)
  const id = computed(() => selected.value?.id)
  const runningId = computed(() => owner.value === undefined ? undefined : tabs.get(owner.value)?.id)
  const isActiveRun = computed(() => owner.value === activeTab())
  const set = computed(() => state.value?.sets[setIndex.value])
  const sort = computed(() => selected.value?.sorts[setIndex.value])
  const sorting = computed(() => selected.value?.sorting ?? false)
  const error = computed({
    get: () => selected.value?.error ?? generalError.value,
    set: (problem: unknown) => { generalError.value = problem },
  })
  const pageCount = computed(() => Math.max(1, Math.ceil((set.value?.rowCount ?? 0) / PAGE_ROWS)))

  let wanted: PageRequest | undefined
  let reading = false
  let generation = 0

  const pageKey = computed(() => {
    const count = Math.min(PAGE_ROWS, (set.value?.rowCount ?? 0) - page.value * PAGE_ROWS)
    return id.value !== undefined && count > 0
      ? [id.value, setIndex.value, page.value, selected.value?.sortVersion ?? 0, count].join('/')
      : ''
  })

  watch(pageKey, (key, previous) => {
    if (!key) {
      wanted = undefined
      rows.value = []
      return
    }

    const [run, setNumber, pageNumber, version, count] = key.split('/').map(Number)
    if (!previous || previous.slice(0, previous.lastIndexOf('/')) !== key.slice(0, key.lastIndexOf('/'))) {
      rows.value = []
    }
    wanted = { id: run, set: setNumber, page: pageNumber, version, count }
    void readLatest()
  })

  async function readLatest() {
    if (reading) return
    reading = true
    try {
      while (wanted) {
        const request = wanted
        try {
          const loaded = await api.page(request.id, request.set, request.page)
          const latest = wanted as PageRequest | undefined
          if (latest && latest.id === request.id && latest.set === request.set &&
            latest.page === request.page && latest.version === request.version) rows.value = loaded
        } catch (problem) {
          if (wanted === request && selected.value) selected.value.error = problem
        }
        if (wanted === request) wanted = undefined
      }
    } finally {
      reading = false
    }
  }

  function clear() {
    generation += 1
    wanted = undefined
    tabs.clear()
    rows.value = []
    generalError.value = undefined
    owner.value = undefined
    cancelling.value = false
  }

  function close(tab: number) {
    const run = tabs.get(tab)
    tabs.delete(tab)
    if (run?.id !== undefined) void api.release(run.id).catch(() => undefined)
  }

  async function run(sql: string, tab: number, parameters?: Bindings) {
    if (!sql.trim() || busy.value) return
    const previous = tabs.get(tab)?.id ?? null
    const record = shallowReactive<Run>({ setIndex: 0, page: 0, sorts: {}, sortVersion: 0, sorting: false })
    const call = ++generation
    tabs.delete(tab)
    tabs.set(tab, record)
    generalError.value = undefined
    owner.value = tab
    try {
      const current = await api.start(sql, previous, parameters)
      if (call !== generation) return
      record.id = current
      while (tabs.size > 8) {
        const oldest = tabs.keys().next().value
        if (oldest === undefined) break
        close(oldest)
      }
      while (call === generation) {
        const next = await api.status(current, record.status?.revision ?? 0)
        if (call !== generation) break
        if (next) {
          record.status = next
          if (next.state !== 'running') return next
        }
        await pause()
      }
    } catch (problem) {
      if (call === generation) record.error = problem
    } finally {
      if (call === generation) {
        owner.value = undefined
        cancelling.value = false
      }
    }
  }

  async function cancel() {
    const current = runningId.value
    if (current === undefined || cancelling.value) return
    cancelling.value = true
    try {
      await api.cancel(current)
    } catch (problem) {
      error.value = problem
      cancelling.value = false
    }
  }

  function selectSet(index: number) {
    if (!selected.value) return
    selected.value.setIndex = index
    selected.value.page = 0
  }

  function selectPage(index: number) {
    if (selected.value && Number.isFinite(index)) selected.value.page = Math.max(0, Math.min(pageCount.value - 1, index))
  }

  async function sortBy(column: number) {
    const record = selected.value
    if (!record || record.id === undefined || isActiveRun.value || record.sorting) return
    const index = record.setIndex
    const previous = record.sorts[index]
    const direction = previous?.column !== column ? 'asc' : previous.direction === 'asc' ? 'desc' : undefined
    record.sorting = true
    record.error = undefined
    try {
      await api.sort(record.id, index, direction ? column : null, direction === 'desc')
      record.sorts = { ...record.sorts, [index]: direction ? { column, direction } : undefined }
      record.page = 0
      record.sortVersion += 1
    } catch (problem) {
      record.error = problem
    } finally {
      record.sorting = false
    }
  }

  const results = {
    id, ownsResult, status: state, set, setIndex, page, pageCount, rows, error,
    isActiveRun, sort, sorting, selectSet, selectPage, sortBy,
  }
  return { owner, busy, cancelling, runningId, results, run, cancel, clear, close }
}

export type QueryResultView = ReturnType<typeof useQuery>['results']
