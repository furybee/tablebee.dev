import { onMounted, onUnmounted, ref } from 'vue'
import { isTauri } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import type { ConnectionInfo, TableRef } from './api'
import type { JournalEntry } from './journal'

type ConnectionEvent =
  | { type: 'connected'; info: ConnectionInfo; profileId: string }
  | { type: 'disconnected' }
  | { type: 'database'; sessionId: number; schema: string }
  | { type: 'catalog'; sessionId: number }

interface JournalEvent {
  sessionId: number
  source: JournalEntry['source']
  statements: { sql: string; elapsedMs: number | null; state?: string }[]
}

interface QueryEvent {
  sessionId: number
  id: number
  running: boolean
}

interface TableEvent {
  sessionId: number
  table?: TableRef
  structure?: boolean
  dropped?: boolean
}

interface McpEventHandlers {
  activeSession: () => number | undefined
  onConnect: (info: ConnectionInfo, profileId: string) => Promise<void>
  onDisconnect: () => void
  onDatabase: (sessionId: number, schema: string) => void
  onCatalogChange: () => void
  onJournal: (event: JournalEvent) => void
  onTableChange: (event: TableEvent) => void
}

export function useMcpEvents(handlers: McpEventHandlers) {
  const runningQuery = ref<number>()
  const listeners: Promise<() => void>[] = []

  onMounted(() => {
    if (!isTauri()) return
    listeners.push(
      listen<ConnectionEvent>('tablebee:mcp-connection', ({ payload }) => {
        if (payload.type === 'connected') {
          runningQuery.value = undefined
          void handlers.onConnect(payload.info, payload.profileId)
        } else if (payload.type === 'disconnected') {
          runningQuery.value = undefined
          handlers.onDisconnect()
        } else if (payload.type === 'database') {
          handlers.onDatabase(payload.sessionId, payload.schema)
        } else if (payload.sessionId === handlers.activeSession()) {
          handlers.onCatalogChange()
        }
      }),
      listen<JournalEvent>('tablebee:mcp-journal', ({ payload }) => {
        if (payload.sessionId === handlers.activeSession()) handlers.onJournal(payload)
      }),
      listen<QueryEvent>('tablebee:mcp-query', ({ payload }) => {
        if (payload.sessionId !== handlers.activeSession()) return
        if (payload.running) runningQuery.value = payload.id
        else if (runningQuery.value === payload.id) runningQuery.value = undefined
      }),
      listen<TableEvent>('tablebee:mcp-data', ({ payload }) => {
        if (payload.sessionId === handlers.activeSession()) handlers.onTableChange(payload)
      }),
    )
    for (const listener of listeners) void listener.catch(() => {})
  })
  onUnmounted(() => {
    for (const listener of listeners) void listener.then((unlisten) => unlisten()).catch(() => {})
  })

  return runningQuery
}
