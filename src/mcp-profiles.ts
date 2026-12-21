import { invoke } from '@tauri-apps/api/core'
import type { DatabaseEngine, Environment } from './api'
import type { Profile } from './profiles'

export interface McpGrant {
  id: string
  name: string
  engine: DatabaseEngine
  environment: Environment
  readOnly: boolean
}

export interface McpProfile {
  id: string
  name: string
  connections: McpGrant[]
}

export interface McpSettings {
  profiles: McpProfile[]
}

export const mcpProfiles = {
  list: () => invoke<McpSettings>('mcp_profiles'),
  save: (id: string | undefined, name: string, grants: { profile: Profile; readOnly: boolean }[]) =>
    invoke<McpSettings>('mcp_save_profile', {
      input: {
        id,
        name,
        connections: grants.map(({ profile, readOnly }) => ({
          id: profile.id,
          connection: {
            engine: profile.engine, name: profile.name, host: profile.host, port: profile.port,
            user: profile.user, database: profile.database, environment: profile.environment,
            tls: profile.tls, tlsCa: profile.tlsCa, ssh: profile.ssh, readOnly: profile.readOnly,
          },
          rememberPassword: profile.rememberPassword,
          readOnly,
        })),
      },
    }),
  action: (id: string, action: 'rotate' | 'delete') => invoke<McpSettings>('mcp_profile_action', { id, action }),
  token: (id: string) => invoke<string>('mcp_profile_token', { id }),
}
