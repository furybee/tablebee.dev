import type { Routine, TableRef } from './api'

export type SavedTab =
  | { kind: 'sql'; name?: string; sql: string }
  | { kind: 'table'; name?: string; table: TableRef }
  | { kind: 'routine'; name?: string; routine: Routine }

export interface SavedWorkspace { tabs: SavedTab[]; selected: number; schema: string }

const key = 'tablebee.workspaces'

function validTab(tab: SavedTab): boolean {
  if (!tab || typeof tab !== 'object') return false
  if (tab.kind === 'sql') return typeof tab.sql === 'string'
  if (tab.kind === 'table') return typeof tab.table?.schema === 'string' && typeof tab.table?.name === 'string'
  return tab.kind === 'routine' && typeof tab.routine?.schema === 'string' && typeof tab.routine?.name === 'string'
    && (tab.routine.kind === 'FUNCTION' || tab.routine.kind === 'PROCEDURE')
}

export function restoreSavedWorkspace(profile: string): SavedWorkspace | undefined {
  try {
    const value = (JSON.parse(localStorage.getItem(key) ?? '{}') as Record<string, SavedWorkspace>)[profile]
    if (value && Array.isArray(value.tabs) && value.tabs.length && value.tabs.every(validTab) && typeof value.schema === 'string') return value
  } catch { /* Storage is optional. */ }
}

export function persistWorkspace(profile: string, value: SavedWorkspace) {
  try {
    const stored = JSON.parse(localStorage.getItem(key) ?? '{}')
    const entries = [...Object.entries(stored).filter(([id]) => id !== profile).slice(-19), [profile, value] as const]
    let encoded = JSON.stringify(Object.fromEntries(entries))
    while (encoded.length > 1_500_000 && entries.length > 1) {
      entries.shift()
      encoded = JSON.stringify(Object.fromEntries(entries))
    }
    if (encoded.length <= 1_500_000) localStorage.setItem(key, encoded)
  } catch { /* Storage is optional. */ }
}
