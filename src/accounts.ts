import { invoke } from '@tauri-apps/api/core'
import type { Issue } from './api'

export interface Account { user: string; host: string }
export interface Resources { queries: number; updates: number; connections: number; simultaneous: number }
export interface AccountOptions { locked: boolean; resources: Resources }
export type Group = 'data' | 'structure' | 'routines' | 'server' | 'delegation'
export interface Privilege { name: string; group: Group; schema: boolean }
export interface PatternGrant { pattern: string; privileges: string[] }

export interface AccountDetail {
  plugin: string
  options: AccountOptions
  global: string[]
  schemas: Record<string, string[]>
  patterns: PatternGrant[]
}

export interface GrantEdit {
  schema: string | null
  before: string[]
  after: string[]
}

export function emptyOptions(): AccountOptions {
  return { locked: false, resources: { queries: 0, updates: 0, connections: 0, simultaneous: 0 } }
}

export function sameAccount(left: Account | undefined, right: Account | undefined) {
  return left?.user === right?.user && left?.host === right?.host
}

export type AccountEdit =
  | { action: 'save'; original: Account | null; account: Account; password: string | null; before: AccountOptions; options: AccountOptions; grants: GrantEdit[] }
  | { action: 'delete'; account: Account }

export interface AccountStatement {
  sql: string
  elapsedMs: number
  state: 'complete' | 'error' | 'unconfirmed' | 'rolledBack'
}

export const accountsApi = {
  list: (sessionId: number, search: string, page: number) => invoke<{ accounts: Account[]; hasNext: boolean; privileges: Privilege[]; issue: Issue | null }>('list_accounts', { sessionId, search, page }),
  schemas: (sessionId: number) => invoke<{ names: string[]; limited: boolean }>('account_schemas', { sessionId }),
  detail: (sessionId: number, account: Account) => invoke<AccountDetail>('account_detail', { sessionId, account }),
  edit: (sessionId: number, edit: AccountEdit) => invoke<{ account: Account | null; completed: number; failure: Issue | null; journal: AccountStatement[] }>('edit_account', { sessionId, edit }),
}

export function accountLabel(value: Account) {
  return `${value.user || '∅'}${value.host ? '@' + value.host : ''}`
}

export type AccessKind = 'role' | 'group'
export type AccessEdit =
  | { action: 'create' | 'delete'; principal: Account }
  | { action: 'membership'; principal: Account; member: Account; enabled: boolean }
  | { action: 'grants'; principal: Account; grants: GrantEdit[] }
export interface AccessDetail { members: Account[]; roles: string[]; permissions: AccountDetail | null; privileges: Privilege[] }

export const accessApi = {
  list: (sessionId: number, kind: AccessKind, search: string, page: number) => invoke<{ entries: Account[]; hasNext: boolean }>('list_access', { sessionId, kind, search, page }),
  detail: (sessionId: number, kind: AccessKind, principal: Account) => invoke<AccessDetail>('access_detail', { sessionId, kind, principal }),
  edit: (sessionId: number, kind: AccessKind, edit: AccessEdit) => invoke<{ account: Account | null; completed: number; failure: Issue | null; journal: AccountStatement[] }>('edit_access', { sessionId, kind, edit }),
}
