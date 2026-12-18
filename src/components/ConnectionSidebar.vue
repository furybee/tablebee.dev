<script setup lang="ts">
import { computed, ref, shallowRef } from 'vue'
import { Cable, ChevronDown, ChevronRight, Ellipsis, Folder, FolderInput, FolderOpen, FolderPlus, Pencil, Plus, Search, Trash2 } from '@lucide/vue'
import { number, t } from '../i18n'
import { databaseEngines, matchesName, newProfileId, type ConnectionGroup, type ConnectionLibrary, type Profile } from '../profiles'

const props = defineProps<{ activeProfile?: string; busy: boolean }>()
const emit = defineEmits<{ create: [groupId?: string]; edit: [profile: Profile]; select: [profile: Profile] }>()
const library = defineModel<ConnectionLibrary>({ required: true })
const search = defineModel<string>('search', { required: true })
const filter = computed(() => search.value.trim())
const sections = computed(() => {
  const { groups, profiles } = library.value
  const root: Profile[] = []
  const byGroup = new Map(groups.map((group) => [group.id, [] as Profile[]]))
  const matchingGroups = new Set(groups.filter((group) => filter.value && matchesName(group.name, filter.value)).map((group) => group.id))
  for (const profile of profiles) {
    if (!matchesName(profile.name, filter.value) && !matchingGroups.has(profile.groupId ?? '')) continue
    const bucket = byGroup.get(profile.groupId ?? '') ?? root
    bucket.push(profile)
  }
  const visible = groups.flatMap((group) => {
    const children = byGroup.get(group.id)!
    return !filter.value || matchingGroups.has(group.id) || children.length
      ? [{ group, key: group.id, profiles: children }]
      : []
  })
  return root.length ? [...visible, { group: undefined, key: null, profiles: root }] : visible
})

const groupDialog = ref<HTMLDialogElement>()
const groupEditId = ref<string>()
const groupName = ref('')
const removingGroup = ref(false)
const nameClash = ref(false)
const actionsDialog = ref<HTMLDialogElement>()
const selectedProfile = shallowRef<Profile>()
const moveDialog = ref<HTMLDialogElement>()
const moving = shallowRef<Profile>()
const destination = ref('')

function openGroup(group?: ConnectionGroup) {
  groupEditId.value = group?.id
  groupName.value = group?.name ?? ''
  removingGroup.value = false
  nameClash.value = false
  groupDialog.value?.showModal()
}

function saveGroup() {
  const name = groupName.value.trim()
  if (!name) return
  const { groups, profiles } = library.value
  if (groups.some((group) => group.id !== groupEditId.value && group.name.toLowerCase() === name.toLowerCase())) {
    nameClash.value = true
    return
  }
  library.value = {
    profiles,
    groups: groupEditId.value
      ? groups.map((group) => group.id === groupEditId.value ? { ...group, name } : group)
      : [...groups, { id: newProfileId(), name, collapsed: false }],
  }
  groupDialog.value?.close()
}

function toggleGroup(group: ConnectionGroup) {
  library.value = {
    ...library.value,
    groups: library.value.groups.map((item) => item.id === group.id ? { ...item, collapsed: !item.collapsed } : item),
  }
}

function deleteGroup() {
  const { groups, profiles } = library.value
  library.value = {
    groups: groups.filter((group) => group.id !== groupEditId.value),
    profiles: profiles.map((profile) => profile.groupId === groupEditId.value ? { ...profile, groupId: undefined } : profile),
  }
  groupDialog.value?.close()
}

function createInGroup() {
  groupDialog.value?.close()
  emit('create', groupEditId.value)
}

function openMove(profile: Profile) {
  moving.value = profile
  destination.value = profile.groupId ?? ''
  moveDialog.value?.showModal()
}

function openActions(profile: Profile) {
  selectedProfile.value = profile
  actionsDialog.value?.showModal()
}

function chooseAction(action: 'move' | 'edit') {
  const profile = selectedProfile.value
  if (!profile) return
  actionsDialog.value?.close()
  if (action === 'move') openMove(profile)
  else emit('edit', profile)
}

function moveProfile() {
  const id = moving.value?.id
  const groupId = destination.value || undefined
  if (!id || (groupId && !library.value.groups.some((group) => group.id === groupId))) return
  library.value = {
    groups: library.value.groups.map((group) => group.id === groupId ? { ...group, collapsed: false } : group),
    profiles: library.value.profiles.map((profile) => profile.id === id ? { ...profile, groupId } : profile),
  }
  moveDialog.value?.close()
}
</script>

<template>
  <div class="connection-sidebar">
    <div class="section-bar connection-section-bar">
      <h2>{{ t('connections') }}</h2>
      <div class="connection-actions">
        <button type="button" class="icon-button" :title="t('newConnectionGroup')" :aria-label="t('newConnectionGroup')" @click="openGroup()"><FolderPlus :size="16" /></button>
        <button v-if="library.profiles.length || library.groups.length" type="button" class="icon-button" :title="t('newConnection')" :aria-label="t('newConnection')" :disabled="props.busy" @click="emit('create')"><Plus :size="17" /></button>
      </div>
    </div>

    <div v-if="library.profiles.length || library.groups.length" class="explorer-fields">
      <label class="search-field"><Search :size="14" /><input v-model="search" type="search" :placeholder="t('filterConnections')" :aria-label="t('filterConnections')" /></label>
    </div>
    <div v-else class="sidebar-empty">
      <Cable :size="18" class="sidebar-empty-icon" />
      <p>{{ t('noConnections') }}</p>
      <button type="button" class="btn btn-sm connect-button" :disabled="props.busy" @click="emit('create')"><Plus :size="14" /> {{ t('newConnection') }}</button>
    </div>

    <p v-if="filter && !sections.length" class="sidebar-note" role="status">{{ t('noMatches') }}</p>
    <div v-else-if="sections.length" class="connection-list">
      <section v-for="section in sections" :key="section.key ?? ''" class="connection-group" :aria-label="section.group?.name ?? t('ungroupedConnections')">
        <div v-if="section.group" class="connection-group-header">
          <button type="button" class="connection-group-toggle" :aria-expanded="!section.group.collapsed || !!filter" :aria-controls="'connections-group-' + section.group.id" :disabled="!!filter" :title="section.group.name" @click="toggleGroup(section.group)">
            <ChevronRight v-if="section.group.collapsed && !filter" :size="12" /><ChevronDown v-else :size="12" />
            <Folder v-if="section.group.collapsed && !filter" :size="15" /><FolderOpen v-else :size="15" />
            <span>{{ section.group.name }}</span>
          </button>
          <button type="button" class="icon-button" :title="t('editConnectionGroup', { name: section.group.name })" :aria-label="t('editConnectionGroup', { name: section.group.name })" @click="openGroup(section.group)"><Ellipsis :size="16" /></button>
        </div>
        <h3 v-else-if="library.groups.length" class="ungrouped-connections">{{ t('ungroupedConnections') }}</h3>
        <div :id="section.group && 'connections-group-' + section.group.id" v-show="!section.group?.collapsed || filter" :class="{ 'grouped-profiles': section.group }">
          <ul v-if="section.profiles.length" class="connection-profiles">
            <li v-for="profile in section.profiles" :key="profile.id" class="profile-item">
              <button type="button" class="object-button" :class="{ 'object-active': props.activeProfile === profile.id }" :title="`${profile.name} · ${databaseEngines[profile.engine]} · ${profile.engine === 'sqlite' ? profile.database : profile.host} · ${t(profile.environment)}`" :disabled="props.busy" @click="emit('select', profile)">
                <span class="status-dot" :class="{ connected: props.activeProfile === profile.id }"></span><span class="connection-profile-name">{{ profile.name }}</span><small class="environment-tag" :data-environment="profile.environment">{{ t(profile.environment) }}</small>
              </button>
              <div class="connection-actions profile-actions">
                <button v-if="library.groups.length" type="button" class="icon-button profile-action-direct" :title="t('moveConnectionNamed', { name: profile.name })" :aria-label="t('moveConnectionNamed', { name: profile.name })" @click="openMove(profile)"><FolderInput :size="14" /></button>
                <button type="button" class="icon-button profile-action-direct" :title="t('editConnectionNamed', { name: profile.name })" :aria-label="t('editConnectionNamed', { name: profile.name })" :disabled="props.busy" @click="emit('edit', profile)"><Pencil :size="14" /></button>
                <button type="button" class="icon-button profile-action-compact" :title="t('connectionActions', { name: profile.name })" :aria-label="t('connectionActions', { name: profile.name })" @click="openActions(profile)"><Ellipsis :size="16" /></button>
              </div>
            </li>
          </ul>
          <p v-else class="connection-group-empty">{{ t('connectionGroupEmpty') }}</p>
        </div>
      </section>
    </div>

    <dialog ref="groupDialog" class="modal" aria-labelledby="group-dialog-title">
      <article class="modal-box connection-box group-dialog-box">
        <h2 id="group-dialog-title">{{ t(removingGroup ? 'deleteConnectionGroup' : groupEditId ? 'renameConnectionGroup' : 'newConnectionGroup') }}</h2>
        <template v-if="removingGroup">
          <p>{{ t('deleteConnectionGroupHelp') }}</p>
          <div class="dialog-actions">
            <button type="button" class="btn btn-sm btn-ghost" autofocus @click="removingGroup = false">{{ t('cancel') }}</button>
            <button type="button" class="btn btn-sm btn-error" @click="deleteGroup">{{ t('deleteConnectionGroup') }}</button>
          </div>
        </template>
        <form v-else @submit.prevent="saveGroup">
          <label class="field"><span>{{ t('connectionGroupName') }}</span><input v-model="groupName" type="text" class="input" maxlength="64" required autofocus :aria-invalid="nameClash" @input="nameClash = false" /></label>
          <p v-if="nameClash" class="error-text" role="alert">{{ t('connectionGroupExists') }}</p>
          <div class="dialog-actions group-dialog-actions">
            <button v-if="groupEditId" type="button" class="icon-button group-delete" :title="t('deleteConnectionGroup')" :aria-label="t('deleteConnectionGroup')" @click="removingGroup = true"><Trash2 :size="16" /></button>
            <button v-if="groupEditId" type="button" class="btn btn-sm connect-button" :disabled="props.busy" @click="createInGroup"><Plus :size="14" /> {{ t('newConnection') }}</button>
            <button type="button" class="btn btn-sm btn-ghost" @click="groupDialog?.close()">{{ t('cancel') }}</button>
            <button type="submit" class="btn btn-sm btn-primary" :disabled="!groupName.trim()">{{ t('save') }}</button>
          </div>
        </form>
      </article>
    </dialog>

    <dialog ref="actionsDialog" class="modal" aria-labelledby="profile-actions-title">
      <article class="modal-box connection-box group-dialog-box">
        <h2 id="profile-actions-title">{{ t('connectionActions', { name: selectedProfile?.name ?? '' }) }}</h2>
        <div class="toolbar-group">
          <button type="button" class="btn btn-sm connect-button" :disabled="props.busy" @click="chooseAction('edit')"><Pencil :size="14" /> {{ t('editConnectionNamed', { name: selectedProfile?.name ?? '' }) }}</button>
          <button v-if="library.groups.length" type="button" class="btn btn-sm connect-button" @click="chooseAction('move')"><FolderInput :size="14" /> {{ t('moveConnection') }}</button>
        </div>
        <div class="dialog-actions">
          <button type="button" class="btn btn-sm btn-ghost" @click="actionsDialog?.close()">{{ t('cancel') }}</button>
        </div>
      </article>
    </dialog>

    <dialog ref="moveDialog" class="modal" aria-labelledby="move-dialog-title">
      <article class="modal-box connection-box group-dialog-box">
        <h2 id="move-dialog-title">{{ t('moveConnectionNamed', { name: moving?.name ?? '' }) }}</h2>
        <form @submit.prevent="moveProfile">
          <label class="field"><span>{{ t('connectionGroup') }}</span>
            <select v-model="destination" class="select" autofocus>
              <option value="">{{ t('ungroupedConnections') }}</option>
              <option v-for="group in library.groups" :key="group.id" :value="group.id">{{ group.name }}</option>
            </select>
          </label>
          <div class="dialog-actions">
            <button type="button" class="btn btn-sm btn-ghost" @click="moveDialog?.close()">{{ t('cancel') }}</button>
            <button type="submit" class="btn btn-sm btn-primary" :disabled="destination === (moving?.groupId ?? '')">{{ t('move') }}</button>
          </div>
        </form>
      </article>
    </dialog>
  </div>
</template>
