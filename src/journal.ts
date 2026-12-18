import { shallowRef } from 'vue'
import type { AccountStatement } from './accounts'
import type { DdlOutcome, TablePage } from './api'

export interface JournalEntry {
  key: number
  sql: string
  at: Date
  elapsed: number | null
  restorable: boolean
  source: 'sqlQuery' | 'tableRead' | 'tableWrite' | 'accountWrite' | 'schemaWrite'
  state?: string
}

export function useSqlJournal() {
  let historySequence = 0
  const history = shallowRef<JournalEntry[]>([])

  function addJournal(sql: string, source: JournalEntry['source'], elapsed: number | null, state?: string, allowRestore = true) {
    const key = ++historySequence
    history.value = [...history.value, { key, sql: sql.slice(0, 8192), restorable: allowRestore && source === 'sqlQuery' && sql.length <= 8192, at: new Date(), elapsed, source, state }].slice(-60)
    return key
  }

  function logRead(result: TablePage) {
    addJournal(result.sql, 'tableRead', result.elapsedMs, 'complete')
  }

  function logAccountWrite(statements: AccountStatement[]) {
    for (const statement of statements) {
      addJournal(statement.sql, 'accountWrite', statement.elapsedMs, statement.state)
    }
  }

  function logSchemaWrite(outcome: DdlOutcome) {
    addJournal(outcome.sql, 'schemaWrite', outcome.elapsedMs, outcome.issue ? 'error' : 'complete')
  }

  function finishEntry(key: number, elapsed: number | null, state: string) {
    history.value = history.value.map((item) => item.key === key ? { ...item, elapsed, state } : item)
  }

  return { history, addJournal, finishEntry, logRead, logAccountWrite, logSchemaWrite }
}
