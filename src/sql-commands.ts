import { computed, nextTick, ref, shallowRef } from 'vue'
import type ExplainPlan from './components/ExplainPlan.vue'
import type QueryParameters from './components/QueryParameters.vue'
import type QueryReview from './components/QueryReview.vue'
import type SqlEditor from './components/SqlEditor.vue'
import { api, type Bindings, type ConnectionInfo, type ExportSource, type Issue } from './api'
import { dismissDetails } from './details-menu'
import { namedParameters, reviewSql } from './sql'
import type { QueryTab } from './workspace-tabs'

export function useSqlCommands(
  targetConnection: () => ConnectionInfo | undefined,
  activeDatabase: () => string,
  activeQuery: () => QueryTab | undefined,
  tabExists: (id: number) => boolean,
  busy: () => boolean,
  execute: (sql: string, tab: number, parameters?: Bindings) => Promise<void>,
  startCsv: (source: ExportSource) => Promise<void>,
) {
  const editor = ref<InstanceType<typeof SqlEditor>>()
  const queryReview = ref<InstanceType<typeof QueryReview>>()
  const pending = shallowRef<{ connection: ConnectionInfo; schema: string; sql: string; tab: number; wideWrite: boolean; parameters?: Bindings }>()
  const explaining = ref(false)
  const parametersDialog = ref<InstanceType<typeof QueryParameters>>()
  const explainDialog = ref<InstanceType<typeof ExplainPlan>>()
  const plan = shallowRef<{ current: unknown; previous?: unknown }>()
  const plans = new Map<number, unknown>()
  const runMenu = ref<HTMLDetailsElement>()
  const formatMenu = ref<HTMLDetailsElement>()
  dismissDetails(runMenu, formatMenu)
  const canRun = computed(() => Boolean(targetConnection() && !busy() && activeQuery()?.sql.trim()))

  function toggleRunMenu() {
    const menu = runMenu.value
    if (canRun.value && menu) menu.open = !menu.open
  }

  async function readBindings(sql: string): Promise<Bindings | null | undefined> {
    const engine = targetConnection()?.engine
    const names = namedParameters(sql, engine)
    if (!names.length) return undefined
    if (engine === 'postgres') {
      const tab = activeQuery()
      if (tab) tab.problem = { code: 'postgresParameters' }
      return null
    }
    return await parametersDialog.value?.open(names) ?? null
  }

  async function requestExecution(sql?: string) {
    const target = targetConnection()
    const activeSchema = activeDatabase()
    const tab = activeQuery()
    if (!target || !tab || !canRun.value) return
    const selected = sql ?? editor.value?.selectedSql()
    if (selected === undefined) {
      tab.problem = { code: 'editorUnavailable' }
      return
    }
    tab.problem = undefined
    runMenu.value?.removeAttribute('open')
    const review = reviewSql(selected, target.engine)
    if (review.problem) {
      tab.problem = { code: review.problem }
      return
    }
    const parameters = await readBindings(selected)
    if (parameters === null || targetConnection() !== target || activeDatabase() !== activeSchema || activeQuery()?.id !== tab.id) return
    if (review.confirmation) {
      pending.value = { connection: target, schema: activeSchema, sql: selected, tab: tab.id, wideWrite: review.wideWrite, parameters }
      queryReview.value?.open()
      return
    }
    await execute(selected, tab.id, parameters)
  }

  function confirmExecution() {
    const approved = pending.value
    pending.value = undefined
    if (approved && targetConnection() === approved.connection && activeDatabase() === approved.schema && tabExists(approved.tab)) {
      void execute(approved.sql, approved.tab, approved.parameters)
    }
  }

  async function explainSql() {
    const target = targetConnection()
    const tab = activeQuery()
    const activeSchema = activeDatabase()
    const sql = editor.value?.selectedSql()
    if (!target || !tab || !sql || busy()) return
    runMenu.value?.removeAttribute('open')
    const parameters = await readBindings(sql)
    if (parameters === null || targetConnection() !== target || activeDatabase() !== activeSchema || activeQuery()?.id !== tab.id) return
    explaining.value = true
    tab.problem = undefined
    try {
      const result = await api.explain(target.sessionId, sql, parameters ?? {})
      plan.value = { current: result, previous: plans.get(tab.id) }
      plans.set(tab.id, result)
      await nextTick()
      explainDialog.value?.open()
    } catch (problem) {
      tab.problem = problem as Issue
    } finally {
      explaining.value = false
    }
  }

  async function exportQuery() {
    const target = targetConnection()
    const activeSchema = activeDatabase()
    const sql = editor.value?.selectedSql()
    if (!target || !sql || busy()) return
    runMenu.value?.removeAttribute('open')
    const parameters = await readBindings(sql)
    if (parameters === null || targetConnection() !== target || activeDatabase() !== activeSchema) return
    await startCsv({ kind: 'query', sql, parameters: parameters ?? {} })
  }

  function showFormatError(problem: unknown) {
    const tab = activeQuery()
    if (tab) tab.problem = { code: 'formatFailed', detail: problem instanceof Error ? problem.message : String(problem) }
  }

  function formatSql(whole: boolean) {
    formatMenu.value?.removeAttribute('open')
    void editor.value?.formatCurrent(whole)
  }

  function forgetPlan(id: number) {
    plans.delete(id)
  }

  return {
    editor, runMenu, formatMenu, parametersDialog, queryReview, pending, explainDialog, explaining, plan, canRun,
    toggleRunMenu, requestExecution, confirmExecution, explainSql, exportQuery, showFormatError, formatSql, forgetPlan,
  }
}
