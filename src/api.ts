import { invoke } from '@tauri-apps/api/core'
import type { Message } from './i18n'

export type Environment = 'local' | 'testing' | 'development' | 'staging' | 'production'
export type DatabaseEngine = 'mysql' | 'singlestore' | 'postgres' | 'sqlite'

export interface ConnectionInput {
  engine: DatabaseEngine
  name: string
  host: string
  port: number
  user: string
  password: string
  database: string
  tls: boolean
  createFile?: boolean
  tlsCa?: string
  environment: Environment
  readOnly?: boolean
  ssh?: { host: string; port: number; user: string; identityFile: string | null; knownHostsFile?: string | null } | null
}

export type ConnectionInfo = Omit<ConnectionInput, 'password' | 'createFile'> & { version: string; sessionId: number; schema?: string }

export interface ObjectList {
  schemas: string[]
  objects: DatabaseObject[]
  routines: Routine[]
  limited: boolean
}

export interface TableRef { schema: string; name: string }
export interface DatabaseObject extends TableRef { kind: string; engine: string | null; collation: string | null }
export interface Routine extends TableRef { kind: 'FUNCTION' | 'PROCEDURE'; oid?: string }

export interface Field extends Column {
  dataType: string; nullable: boolean; defaultValue: string | null; extra: string
  collation: string | null; charset: string | null; comment: string; ordinal: number; primary: boolean; generated: boolean
}

export type IndexKind = 'index' | 'unique' | 'fulltext' | 'spatial'
export type IndexEdit =
  | { action: 'create'; name: string; kind: IndexKind; parts: { column: string; direction: Direction | null; prefix: number | null }[] }
  | { action: 'rename'; name: string; target: string }
  | { action: 'drop'; name: string }
export type TableAction = { action: 'clone'; name: string; data: boolean } | { action: 'truncate' } | { action: 'drop' }
export interface DdlPreview { sql: string; fingerprint: string }
export interface DdlOutcome { sql: string; elapsedMs: number; issue: Issue | null }
export interface DatabaseOptions { encodings: string[]; collations: { name: string; encoding: string | null }[] }
export interface NewDatabase { name: string; encoding: string | null; collation: string | null }

export interface IndexField {
  name: string; column: string | null; sequence: number; unique: boolean; kind: string
  direction: string | null; prefix: number | null
}

export interface Structure {
  fields: Field[]; indexes: IndexField[]; ddl: string; engine: string | null; collation: string | null
  kind: string; estimated: number | null; writable: boolean
  foreignKeys?: ForeignKey[]
}

export interface ForeignKey {
  name: string; column: string; position: number; referencedSchema: string; referencedTable: string
  referencedColumn: string; onDelete: string; onUpdate: string
}
export type ReferenceAction = 'restrict' | 'cascade' | 'setNull' | 'noAction'
export type ColumnDefault = { kind: 'none' | 'null' | 'currentTimestamp' } | { kind: 'literal'; value: string }
export interface ColumnInput { name: string; dataType: string; nullable: boolean; default: ColumnDefault; autoIncrement: boolean; comment: string }
export type SchemaEdit =
  | { action: 'createTable'; columns: ColumnInput[]; primary: string[] }
  | { action: 'addColumn'; column: ColumnInput }
  | { action: 'modifyColumn'; original: string; column: ColumnInput }
  | { action: 'dropColumn'; name: string }
  | { action: 'addForeignKey'; name: string; columns: string[]; referencedTable: TableRef; referencedColumns: string[]; onDelete: ReferenceAction; onUpdate: ReferenceAction }
  | { action: 'dropForeignKey'; name: string }
export type Bindings = Record<string, string | null>
export type SqlMode = 'structure' | 'data' | 'both'
export type ExportSource =
  | { kind: 'table'; request: PageInput }
  | { kind: 'query'; sql: string; parameters: Bindings }
  | { kind: 'cached'; id: number; set: number }
  | { kind: 'jsonTable'; request: PageInput }
  | { kind: 'sqlTable'; request: PageInput; mode: SqlMode | null; dropExisting?: boolean }
  | { kind: 'dump'; database: string | null; tables: TableRef[]; mode: SqlMode }
export type RowFormat = 'json' | 'csv' | 'insert'
export type Separator = 'comma' | 'semicolon' | 'tab'
export interface CsvPreview {
  headers: string[]
  mapping: (string | null)[]
  rowCount: number
  rejected: { line: number; issue: Issue }[]
  sample: Record<string, string | null>[]
  rows: Record<string, string | null>[]
}
export interface SavedTableView { name: string; view: PageInput }
export interface ExportStatus { id: string; state: 'running' | 'complete' | 'cancelled' | 'error'; rows: number; pages?: number | null; bytes?: number | null; containsPreviews: boolean; issue: Issue | null }
export type Direction = 'asc' | 'desc'
export type Operator = 'eq' | 'ne' | 'gt' | 'ge' | 'lt' | 'le' | 'isNull' | 'notNull' | 'like' | 'notLike'
  | 'contains' | 'notContains' | 'in' | 'notIn' | 'between' | 'notBetween' | 'regexp' | 'notRegexp' | 'is' | 'isNot'

export interface Filter { column: string; operator: Operator; value: string; second: string }
export interface TableSort { column: string; direction: Direction }
export interface PageInput {
  table: TableRef; columns: string[]; filters: Filter[]; sort: TableSort | null; page: number; perPage: number
}

export type Key = ReadonlyArray<{ type: string; value: string | number | number[] | [boolean, ...number[]] }>

export interface TablePage {
  columns: Column[]; rows: Row[]; keys: (Key | null)[]; editable: boolean[][]
  rowOffset: number; hasNext: boolean; clipped: boolean; sql: string; elapsedMs: number
}

export type TableChange =
  | { action: 'update'; key: Key; column: string; previous: string | null; value: string | null }
  | { action: 'delete'; key: Key }
  | { action: 'insert'; values: Record<string, string | null> }

export interface StagedChange { table: TableRef; change: TableChange }
export interface Mutation { statements: string[]; elapsedMs: number }

export interface Column {
  name: string
  kind: string
}

export interface ResultSet {
  columns: Column[]
  rowCount: number
  affectedRows: string | null
  clipped: boolean
}

export interface Issue { code: Message; detail?: string }

export interface QueryStatus {
  id: number
  revision: number
  state: 'running' | 'complete' | 'cancelled' | 'limited' | 'error'
  elapsedMs: number
  sets: ResultSet[]
  message: Issue | null
  warning: Issue | null
  sessionReset: boolean
}

export type Row = (string | null)[]

export const PAGE_ROWS = 100

export const api = {
  testConnection: (input: ConnectionInput, savedProfile?: string) => invoke<string>('test_connection', { input, savedProfile }),
  pickSqliteFile: (create: boolean) => invoke<string | null>('pick_sqlite_file', { create }),
  pickImportCsv: () => invoke<string | null>('pick_import_csv'),
  previewCsvImport: (sessionId: number, input: { table: TableRef; csv: string; separator: Separator; mapping?: (string | null)[] }) =>
    invoke<CsvPreview>('preview_csv_import', { sessionId, input }),
  copyRows: (sessionId: number, input: { table: TableRef; keys: Key[]; format: RowFormat }) =>
    invoke<string>('copy_rows', { sessionId, input }),
  listTableViews: (sessionId: number, table: TableRef) => invoke<SavedTableView[]>('list_table_views', { sessionId, table }),
  saveTableView: (sessionId: number, saved: SavedTableView) => invoke<void>('save_table_view', { sessionId, saved }),
  deleteTableView: (sessionId: number, table: TableRef, name: string) => invoke<void>('delete_table_view', { sessionId, table, name }),
  pickTlsCa: () => invoke<string | null>('pick_tls_ca'),
  columns: (schema: string, table: string) => invoke<string[]>('list_columns', { schema, table }),
  browserColumns: (sessionId: number, table: TableRef) => invoke<Column[]>('browser_columns', { sessionId, table }),
  connect: (input: ConnectionInput, profileId: string, rememberPassword?: boolean) => invoke<ConnectionInfo>('connect', { input, profileId, rememberPassword }),
  activateProfile: (profileId: string) => invoke<ConnectionInfo | null>('activate_profile', { profileId }),
  disconnect: () => invoke<void>('disconnect'),
  objects: (schema: string | null) => invoke<ObjectList>('list_objects', { schema }),
  activateDatabase: (sessionId: number, schema: string) => invoke<void>('activate_database', { sessionId, schema }),
  databaseOptions: (sessionId: number) => invoke<DatabaseOptions>('database_options', { sessionId }),
  createDatabase: (sessionId: number, database: NewDatabase) => invoke<DdlOutcome>('create_database', { sessionId, database }),
  structure: (sessionId: number, table: TableRef) => invoke<Structure>('table_structure', { sessionId, table }),
  prepareIndex: (sessionId: number, table: TableRef, edit: IndexEdit) => invoke<DdlPreview>('prepare_index', { sessionId, table, edit }),
  applyIndex: (sessionId: number, table: TableRef, edit: IndexEdit, reviewed: DdlPreview) => invoke<DdlOutcome>('apply_index', { sessionId, table, edit, reviewed }),
  prepareTableAction: (sessionId: number, table: TableRef, edit: TableAction) => invoke<DdlPreview>('prepare_table_action', { sessionId, table, edit }),
  applyTableAction: (sessionId: number, table: TableRef, edit: TableAction, reviewed: DdlPreview) => invoke<DdlOutcome>('apply_table_action', { sessionId, table, edit, reviewed }),
  prepareSchema: (sessionId: number, table: TableRef, edit: SchemaEdit) => invoke<DdlPreview>('prepare_schema', { sessionId, table, edit }),
  applySchema: (sessionId: number, table: TableRef, edit: SchemaEdit, reviewed: DdlPreview) => invoke<DdlOutcome>('apply_schema', { sessionId, table, edit, reviewed }),
  cell: (sessionId: number, table: TableRef, column: string, key: Key) => invoke<{ value: string | null; clipped: boolean }>('table_cell', { sessionId, table, column, key }),
  duplicateRowValues: (sessionId: number, table: TableRef, key: Key) => invoke<Record<string, string | null>>('duplicate_row_values', { sessionId, table, key }),
  exportCsv: (sessionId: number, source: ExportSource) => invoke<ExportStatus | null>('export_csv', { sessionId, source }),
  exportStatus: () => invoke<ExportStatus | null>('export_status'),
  cancelExport: (id: string) => invoke<void>('cancel_export', { id }),
  explain: (sessionId: number, sql: string, parameters: Bindings) => invoke<unknown>('explain_query', { sessionId, sql, parameters }),
  tablePage: (sessionId: number, request: PageInput) => invoke<TablePage>('table_page', { sessionId, request }),
  applyChanges: (sessionId: number, changes: StagedChange[]) => invoke<Mutation>('apply_table_changes', { sessionId, changes }),
  routine: (sessionId: number, routine: Routine) => invoke<{ sql: string }>('routine_definition', { sessionId, routine }),
  start: (sql: string, previous: number | null, parameters?: Bindings) => invoke<number>('start_query', { sql, previous, parameters }),
  release: (id: number) => invoke<void>('release_query', { id }),
  sort: (id: number, set: number, column: number | null, descending: boolean) => invoke<void>('sort_query', { id, set, column, descending }),
  cancel: (id: number) => invoke<void>('cancel_query', { id }),
  status: (id: number, afterRevision: number) =>
    invoke<QueryStatus | null>('query_status', { id, afterRevision }),
  async page(id: number, set: number, page: number): Promise<Row[]> {
    const data = await invoke<ArrayBuffer>('read_page', { id, set, page })
    return JSON.parse(new TextDecoder().decode(data)) as Row[]
  },
}
