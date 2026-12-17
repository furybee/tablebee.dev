export interface JournalEntry {
  key: number
  sql: string
  at: Date
  elapsed: number | null
  restorable: boolean
  source: 'sqlQuery' | 'tableRead' | 'tableWrite' | 'accountWrite' | 'schemaWrite'
  state?: string
}
