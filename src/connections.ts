import { computed, ref, shallowRef, watch } from 'vue'
import type ConnectionDialog from './components/ConnectionDialog.vue'
import { api, type ConnectionInfo, type ConnectionInput } from './api'
import { newProfileId, readConnectionLibrary, storeConnectionLibrary, type Profile } from './profiles'

interface ConnectionActions {
  busy: () => boolean
  beforeChange: () => void
  onActivate: (info: ConnectionInfo, profileId: string, hadProfile: boolean, restoreSchema: boolean) => Promise<void>
  onDisconnect: () => void
  onReselect: () => void
  onSwitchError: (problem: unknown) => void
  onDisconnectError: (problem: unknown) => void
}

export function useConnections(options: ConnectionActions) {
  const connection = shallowRef<ConnectionInfo>()
  const connecting = ref(false)
  const connectError = shallowRef<unknown>()
  const connectionDialog = ref<InstanceType<typeof ConnectionDialog>>()
  const connectionLibrary = shallowRef(readConnectionLibrary())
  watch(connectionLibrary, storeConnectionLibrary, { flush: 'sync' })
  const profiles = computed(() => connectionLibrary.value.profiles)
  const activeProfile = ref<string>()
  const profileSearch = ref('')
  let newConnectionGroup: string | undefined

  function openConnection(profile?: Profile, groupId?: string) {
    newConnectionGroup = groupId
    connectError.value = undefined
    connectionDialog.value?.open(profile)
  }

  function rememberProfile(input: Omit<ConnectionInput, 'password'>, profileId: string, groupId?: string, rememberPassword?: boolean) {
    const { name, host, port, user, database, environment, tls, tlsCa, readOnly, ssh } = input
    const previous = profiles.value.find((profile) => profile.id === profileId)
    const assignedGroup = previous?.groupId ?? groupId
    const profile: Profile = { id: profileId, engine: input.engine ?? 'mysql', name, host, port, user, database, environment, tls, tlsCa, groupId: assignedGroup,
      readOnly, ssh, rememberPassword: rememberPassword ?? previous?.rememberPassword }
    connectionLibrary.value = { ...connectionLibrary.value, profiles: [profile, ...profiles.value.filter((item) => item.id !== profileId)] }
  }

  async function connect(input: ConnectionInput, profileId = newProfileId(), rememberPassword?: boolean) {
    connecting.value = true
    connectError.value = undefined
    try {
      const groupId = newConnectionGroup
      const info = await api.connect(input, profileId, rememberPassword)
      rememberProfile(input, profileId, groupId, rememberPassword)
      await activate(info, profileId)
      connectionDialog.value?.close()
    } catch (problem) {
      connectError.value = problem
    } finally {
      connecting.value = false
    }
  }

  async function switchProfile(profile: Profile) {
    if (profile.id === activeProfile.value) {
      options.onReselect()
      return
    }
    if (options.busy()) return
    connecting.value = true
    options.onSwitchError(undefined)
    try {
      let info = await api.activateProfile(profile.id)
      if (!info && (profile.engine === 'sqlite' || (profile.rememberPassword && /Mac/.test(navigator.platform)))) {
        const { engine, name, host, port, user, database, tls, tlsCa, environment, readOnly, ssh } = profile
        info = await api.connect({ engine, name, host, port, user, database, tls, tlsCa, environment, readOnly, ssh, password: '' }, profile.id, engine === 'sqlite' ? undefined : true)
      }
      if (info) await activate(info, profile.id)
      else openConnection(profile)
    } catch (problem) {
      options.onSwitchError(problem)
      if (profile.engine === 'sqlite' || profile.rememberPassword) {
        openConnection(profile)
        connectError.value = problem
      }
    } finally {
      connecting.value = false
    }
  }

  async function disconnect() {
    try {
      await api.disconnect()
      clearConnection()
    } catch (problem) {
      options.onDisconnectError(problem)
    }
  }

  async function activate(info: ConnectionInfo, profileId: string, restoreSchema = true) {
    const hadProfile = !!activeProfile.value
    options.beforeChange()
    activeProfile.value = profileId
    connection.value = info
    await options.onActivate(info, profileId, hadProfile, restoreSchema)
  }

  function adoptConnection(info: ConnectionInfo, profileId: string) {
    rememberProfile(info, profileId)
    return activate(info, profileId, false)
  }

  function clearConnection() {
    options.beforeChange()
    connection.value = undefined
    activeProfile.value = undefined
    options.onDisconnect()
  }

  return {
    connection, connecting, connectError, connectionDialog, connectionLibrary, activeProfile, profileSearch,
    openConnection, connect, switchProfile, disconnect, adoptConnection, clearConnection,
  }
}
