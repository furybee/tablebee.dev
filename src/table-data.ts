import { computed, onMounted, onUnmounted, ref, shallowRef, watch } from 'vue'
import { api, type PageInput, type Structure, type TablePage, type TableRef } from './api'
import type { TableState } from './table-state'

interface TableDataInput {
  sessionId: number
  table: TableRef
  revision: number
  state: TableState
}

export function tablePageRequest(table: TableRef, state?: TableState): PageInput {
  return {
    table,
    columns: state?.columns ?? [],
    filters: state?.appliedFilters ?? [],
    sort: state?.sort ?? null,
    page: state?.page ?? 0,
    perPage: state?.perPage ?? 100,
  }
}

export function useTableData(props: TableDataInput, beforeRead: () => void, onRead: (page: TablePage) => void) {
  const structure = shallowRef<Structure>()
  const pageResult = shallowRef<TablePage>()
  const error = shallowRef<unknown>()
  const loading = ref(false)
  let loadingVersion = 0
  let structureVersion = 0

  const fields = computed(() => structure.value?.fields ?? [])

  const gridSort = computed(() => {
    const sort = props.state.sort
    const column = sort ? pageResult.value?.columns.findIndex((column) => column.name === sort.column) : undefined
    return sort && column !== undefined && column !== -1 ? { column, direction: sort.direction } : undefined
  })

  const request = computed(() => tablePageRequest(props.table, props.state))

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
    beforeRead()
    try {
      const next = await api.tablePage(props.sessionId, request.value)
      if (version !== loadingVersion) return
      pageResult.value = next
      onRead(next)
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
    if (props.state.schemaView === 'definition' || props.state.schemaView === 'diagram') props.state.schemaView = 'columns'
    props.state.view = 'structure'
  }

  function applyFilters() {
    props.state.page = 0
    props.state.appliedFilters = props.state.filters.filter((filter) => filter.enabled).map(({ column, operator, value, second }) => ({ column, operator, value, second }))
  }

  function applySavedView(view: PageInput) {
    props.state.columns = [...view.columns]
    props.state.appliedFilters = view.filters.map((filter) => ({ ...filter }))
    props.state.filters = view.filters.map((filter, index) => ({ ...filter, id: index + 1, enabled: true }))
    props.state.sort = view.sort ? { ...view.sort } : null
    props.state.perPage = view.perPage
    props.state.page = 0
    props.state.filtersOpen = !!view.filters.length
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


  return {
    structure, pageResult, error, loading, fields, gridSort, request, refresh, showFilters, showStructure,
    applyFilters, applySavedView, toggleColumn, resetColumns, sortBy, enterPage, pageVersion: () => loadingVersion,
  }
}
