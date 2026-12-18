import type { ConnectionInput, DatabaseEngine, Environment } from './api'

export const environments = ['local', 'testing', 'development', 'staging', 'production'] as const
export const databaseEngines: Record<DatabaseEngine, string> = { mysql: 'MySQL', singlestore: 'SingleStore', postgres: 'PostgreSQL', sqlite: 'SQLite' }
export type Profile = Omit<ConnectionInput, 'password' | 'createFile'> & { id: string; groupId?: string; rememberPassword?: boolean }
export interface ConnectionGroup { id: string; name: string; collapsed: boolean }
export interface ConnectionLibrary { profiles: Profile[]; groups: ConnectionGroup[] }

const storeKey = 'tablebee.profiles'
const legacyKey = 'tablebee.connection'

export function newProfileId(): string {
  return Array.from(crypto.getRandomValues(new Uint32Array(4)), (word) => word.toString(16).padStart(8, '0')).join('')
}

function readProfile(value: unknown): Profile | undefined {
  if (!value || typeof value !== 'object') return
  const data = value as Partial<Profile>
  if (data.engine === 'sqlite') {
    if (typeof data.database !== 'string' || !data.database) return
    return {
      engine: 'sqlite', database: data.database, host: '', port: 0, user: '', tls: false,
      id: typeof data.id === 'string' ? data.id : newProfileId(),
      name: typeof data.name === 'string' && data.name.trim() ? data.name : data.database.split(/[/\\]/).pop() || 'SQLite',
      environment: environments.includes(data.environment as Environment) ? data.environment! : 'local',
      groupId: typeof data.groupId === 'string' ? data.groupId : undefined,
      readOnly: data.readOnly === true,
    }
  }
  if (typeof data.host !== 'string' || typeof data.user !== 'string' || !Number.isInteger(data.port)
    || data.port === undefined || data.port < 1 || data.port > 65535) return

  const engine = data.engine === 'singlestore' || data.engine === 'postgres' ? data.engine : 'mysql'
  return {
    engine,
    id: typeof data.id === 'string' ? data.id : newProfileId(),
    name: typeof data.name === 'string' && data.name.trim() ? data.name : data.host,
    host: data.host,
    port: data.port,
    user: data.user,
    database: typeof data.database === 'string' ? data.database : '',
    tls: typeof data.tls === 'boolean' ? data.tls : true,
    tlsCa: typeof data.tlsCa === 'string' ? data.tlsCa : undefined,
    environment: environments.includes(data.environment as Environment) ? data.environment! : 'local',
    groupId: typeof data.groupId === 'string' ? data.groupId : undefined,
    readOnly: engine === 'mysql' && data.readOnly === true,
    rememberPassword: data.rememberPassword === true,
    ssh: data.ssh && typeof data.ssh.host === 'string' && typeof data.ssh.user === 'string'
      && Number.isInteger(data.ssh.port) ? data.ssh : undefined,
  }
}

function readGroup(value: unknown): ConnectionGroup | undefined {
  if (!value || typeof value !== 'object') return
  const data = value as Partial<ConnectionGroup>
  if (typeof data.id !== 'string' || typeof data.name !== 'string' || !data.name.trim()) return
  return { id: data.id, name: data.name.trim(), collapsed: data.collapsed === true }
}

export function readConnectionLibrary(): ConnectionLibrary {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(storeKey) ?? 'null')
    if (Array.isArray(saved)) return { profiles: saved.flatMap((item) => readProfile(item) ?? []), groups: [] }
    if (saved && typeof saved === 'object' && 'profiles' in saved && Array.isArray(saved.profiles)) {
      return {
        profiles: saved.profiles.flatMap((item) => readProfile(item) ?? []),
        groups: 'groups' in saved && Array.isArray(saved.groups) ? saved.groups.flatMap((item) => readGroup(item) ?? []) : [],
      }
    }
    const prior = readProfile(JSON.parse(localStorage.getItem(legacyKey) ?? 'null'))
    if (prior) return { profiles: [prior], groups: [] }
  } catch { /* Preferences can be unavailable. */ }
  return { profiles: [], groups: [] }
}

export function storeConnectionLibrary(library: ConnectionLibrary) {
  try { localStorage.setItem(storeKey, JSON.stringify(library)) } catch { /* Preferences can be unavailable. */ }
}

export function matchesName(name: string, search: string): boolean {
  const filter = search.trim().toLocaleLowerCase()
  if (!filter) return true
  const initials = name.replace(/([a-z\d])([A-Z])/g, '$1_$2')
    .split(/[^\p{L}\p{N}]+/u)
    .map((word) => word[0] ?? '')
    .join('')
    .toLocaleLowerCase()
  return name.toLocaleLowerCase().includes(filter) || initials.includes(filter)
}
