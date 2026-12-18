<script setup lang="ts">
import { computed, onMounted, ref, shallowRef, watch } from 'vue'
import { ChevronLeft, ChevronRight, Plus, Search, ShieldCheck, Trash2, X } from '@lucide/vue'
import { accessApi, accountLabel, accountsApi, sameAccount, type AccessDetail, type AccessEdit, type AccessKind, type Account, type AccountStatement } from '../accounts'
import type { ConnectionInfo } from '../api'
import { t, translatedIssue } from '../i18n'
import AccountPrivileges from './AccountPrivileges.vue'

const props = defineProps<{ connection: ConnectionInfo; kind: AccessKind; busy: boolean }>()
const emit = defineEmits<{ journal: [statements: AccountStatement[]] }>()
const applying = defineModel<boolean>('applying', { required: true })
const search = ref('')
const page = ref(0)
const next = ref(false)
const entries = shallowRef<Account[]>([])
const selected = shallowRef<Account>()
const detail = shallowRef<AccessDetail>()
const waiting = ref(false)
const detailLoading = ref(false)
const issue = shallowRef<unknown>()
const feedback = ref(false)
const creating = ref(false)
const name = ref('')
const host = ref('%')
const candidates = shallowRef<Account[]>([])
const memberSearch = ref('')
const selectedCandidate = ref('')
const searchingMembers = ref(false)
const searchedMembers = ref(false)
const scope = ref('')
const schemas = ref<string[]>([])
const scopeRights = shallowRef<string[]>()
const pending = shallowRef<AccessEdit>()
const review = ref<HTMLDialogElement>()
let listRequest = 0
let detailRequest = 0

const groups = computed(() => props.kind === 'group')
const postgres = computed(() => props.connection.engine === 'postgres')
const mysql = computed(() => !props.connection.engine || props.connection.engine === 'mysql')
const groupCandidates = computed(() => !groups.value && props.connection.engine === 'singlestore')
const blocked = computed(() => applying.value || props.busy)
const rights = computed(() => detail.value?.privileges.filter(right =>
  scope.value ? right.schema : !postgres.value || !right.schema,
) ?? [])
const originalRights = computed(() => {
  const values = scope.value ? detail.value?.permissions?.schemas[scope.value] : detail.value?.permissions?.global
  return (values ?? []).filter(value => rights.value.some(right => right.name === value))
})
const selectedRights = computed(() => scopeRights.value ?? originalRights.value)

async function loadList() {
  const request = ++listRequest
  waiting.value = true
  try {
    const data = await accessApi.list(props.connection.sessionId, props.kind, search.value.trim(), page.value)
    if (request === listRequest) {
      entries.value = data.entries
      next.value = data.hasNext
    }
  } catch (problem) {
    if (request === listRequest) issue.value = problem
  } finally {
    if (request === listRequest) waiting.value = false
  }
}

async function choose(principal: Account) {
  const request = ++detailRequest
  selected.value = principal
  creating.value = false
  detail.value = undefined
  scopeRights.value = undefined
  candidates.value = []
  searchedMembers.value = false
  selectedCandidate.value = ''
  issue.value = undefined
  detailLoading.value = true
  try {
    const data = await accessApi.detail(props.connection.sessionId, props.kind, principal)
    if (request !== detailRequest) return
    detail.value = data
    if (data.permissions && !schemas.value.length) {
      const result = await accountsApi.schemas(props.connection.sessionId)
      if (request === detailRequest) schemas.value = result.names
    }
  } catch (problem) {
    if (request === detailRequest) issue.value = problem
  } finally {
    if (request === detailRequest) detailLoading.value = false
  }
}

function create() {
  detailRequest++
  detailLoading.value = false
  creating.value = true
  selected.value = undefined
  detail.value = undefined
  scopeRights.value = undefined
  name.value = ''
  host.value = '%'
  issue.value = undefined
  feedback.value = false
}

async function findMembers() {
  const principal = selected.value
  searchingMembers.value = true
  selectedCandidate.value = ''
  candidates.value = []
  try {
    const query = memberSearch.value.trim()
    const matches = groupCandidates.value
      ? (await accessApi.list(props.connection.sessionId, 'group', query, 0)).entries
      : await accountsApi.list(props.connection.sessionId, query, 0).then(result => {
        if (result.issue) throw result.issue
        return result.accounts
      })
    if (selected.value !== principal) return
    searchedMembers.value = true
    candidates.value = matches.filter(member => (groupCandidates.value || !sameAccount(member, principal))
      && !detail.value?.members.some(current => sameAccount(member, current)))
  } catch (problem) {
    if (selected.value === principal) issue.value = problem
  } finally {
    searchingMembers.value = false
  }
}

function setRight(right: string, checked: boolean) {
  const next = new Set(selectedRights.value)
  if (checked) next.add(right)
  else next.delete(right)
  scopeRights.value = next.size === originalRights.value.length && originalRights.value.every(right => next.has(right))
    ? undefined : [...next].sort()
}

function ask(edit: AccessEdit) {
  if (blocked.value) return
  pending.value = edit
  review.value?.showModal()
}

function askCreate() {
  const user = name.value.trim()
  const accountHost = mysql.value ? host.value.trim() : ''
  if (!user || (mysql.value && !accountHost)) return
  ask({ action: 'create', principal: { user, host: accountHost } })
}

function askMember(member: Account | undefined, enabled: boolean) {
  if (selected.value && member) ask({ action: 'membership', principal: selected.value, member, enabled })
}

function askGrants() {
  if (selected.value && scopeRights.value) ask({
    action: 'grants', principal: selected.value,
    grants: [{ schema: scope.value || null, before: originalRights.value, after: scopeRights.value }],
  })
}

async function apply() {
  const edit = pending.value
  if (!edit || blocked.value) return
  applying.value = true
  issue.value = undefined
  feedback.value = false
  try {
    const outcome = await accessApi.edit(props.connection.sessionId, props.kind, edit)
    emit('journal', outcome.journal)
    review.value?.close()
    if (outcome.account) await choose(outcome.account)
    else if (!outcome.failure && edit.action === 'delete') {
      selected.value = undefined
      detail.value = undefined
    }
    await loadList()
    if (outcome.failure) issue.value = outcome.failure
    else {
      creating.value = false
      feedback.value = true
    }
  } catch (problem) {
    review.value?.close()
    issue.value = problem
  } finally {
    applying.value = false
  }
}

const changes = computed(() => {
  const edit = pending.value
  if (edit?.action !== 'grants') return []
  return edit.grants.map(({ schema, before, after }) => ({
    schema, added: after.filter(right => !before.includes(right)), removed: before.filter(right => !after.includes(right)),
  }))
})

function filterEntries(value: string) {
  search.value = value
  page.value = 0
}

watch([search, page], (_value, _old, onCleanup) => {
  listRequest++
  const timer = window.setTimeout(loadList, 160)
  onCleanup(() => window.clearTimeout(timer))
})
onMounted(loadList)
</script>

<template>
  <section class="account-manager" :aria-label="t(groups ? 'settingsGroups' : 'settingsRoles')">
    <div class="account-header">
      <div>
        <h2>{{ t(groups ? 'settingsGroups' : 'settingsRoles') }}</h2>
        <p>{{ connection.name }} · {{ t(groups ? 'groupMembersHelp' : 'roleMembersHelp') }}</p>
        <p v-if="mysql">{{ t('mysqlRoleActivation') }}</p>
      </div>
      <button type="button" class="btn btn-sm connect-button" :disabled="blocked || creating || !!scopeRights" @click="create"><Plus :size="16" />{{ t(groups ? 'newAccessGroup' : 'newRole') }}</button>
    </div>
    <p v-if="issue" class="account-alert error-text" role="alert">{{ translatedIssue(issue) }}</p>
    <p v-if="feedback" class="account-status" role="status">{{ t('accessApplied') }}</p>
    <div class="account-workspace">
      <aside class="account-directory">
        <div class="account-list-header">
          <label class="search-field"><Search :size="15" /><input :value="search" type="search" :aria-label="t('accountSearch')" maxlength="255" @input="filterEntries(($event.target as HTMLInputElement).value)" /></label>
        </div>
        <p v-if="waiting" class="account-list-note" role="status">{{ t('accountLoading') }}</p>
        <p v-else-if="!entries.length" class="account-list-note">{{ t('accessNoEntries') }}</p>
        <ul v-else class="account-list">
          <li v-for="entry in entries" :key="JSON.stringify(entry)">
            <button type="button" :disabled="applying || !!scopeRights" :aria-pressed="sameAccount(entry, selected)" @click="choose(entry)">
              <strong>{{ entry.user }}</strong><code v-if="entry.host">{{ entry.host }}</code>
            </button>
          </li>
        </ul>
        <div v-if="page || next" class="account-list-pager">
          <button type="button" class="icon-button" :aria-label="t('previousPage')" :disabled="waiting || !page" @click="page--"><ChevronLeft :size="15" /></button>
          <span>{{ page + 1 }}</span>
          <button type="button" class="icon-button" :aria-label="t('nextPage')" :disabled="waiting || !next" @click="page++"><ChevronRight :size="15" /></button>
        </div>
      </aside>

      <div class="account-editor access-editor">
        <form v-if="creating" class="access-form" @submit.prevent="askCreate">
          <label class="field"><span>{{ t(groups ? 'groupName' : 'roleName') }}</span><input v-model="name" class="input" required :maxlength="mysql ? 32 : postgres ? 63 : 255" /></label>
          <label v-if="mysql" class="field"><span>{{ t('accountHost') }}</span><input v-model="host" class="input" required maxlength="255" /></label>
          <div class="toolbar-group"><button type="button" class="btn btn-sm btn-ghost" @click="creating = false">{{ t('cancel') }}</button><button class="btn btn-sm btn-primary" :disabled="blocked || !name.trim()">{{ t('accessReview') }}</button></div>
        </form>
        <p v-else-if="detailLoading" class="account-editor-note" role="status">{{ t('accountLoadingDetail') }}</p>
        <p v-else-if="!selected || !detail" class="account-editor-note">{{ t('accessSelection') }}</p>
        <template v-else>
          <div class="access-heading">
            <h3>{{ accountLabel(selected) }}</h3>
            <button type="button" class="btn btn-sm account-delete" :disabled="blocked || !!scopeRights" @click="ask({ action: 'delete', principal: selected })"><Trash2 :size="15" />{{ t(groups ? 'dropAccessGroup' : 'dropRole') }}</button>
          </div>
          <section class="access-section">
            <h4>{{ t(groupCandidates ? 'settingsGroups' : 'accessMembers') }}</h4>
            <p v-if="!detail.members.length" class="account-help">{{ t('accessNoMembers') }}</p>
            <ul v-else class="access-members">
              <li v-for="member in detail.members" :key="JSON.stringify(member)"><code>{{ accountLabel(member) }}</code><button type="button" class="icon-button" :disabled="blocked || !!scopeRights" :aria-label="t('accessRemove', { name: accountLabel(member) })" @click="askMember(member, false)"><X :size="15" /></button></li>
            </ul>
            <form class="access-search" @submit.prevent="findMembers">
              <label class="search-field"><Search :size="15" /><input v-model="memberSearch" type="search" :placeholder="t(groupCandidates ? 'accessFindGroup' : 'accessSearchMember')" :aria-label="t(groupCandidates ? 'accessFindGroup' : 'accessSearchMember')" /></label>
              <button class="btn btn-sm connect-button" :disabled="searchingMembers || !!scopeRights">{{ t('accessSearchMembersButton') }}</button>
            </form>
            <p v-if="searchedMembers && !candidates.length" class="account-help">{{ t('accessNoEntries') }}</p>
            <div v-if="candidates.length" class="access-search">
              <select v-model="selectedCandidate" class="select select-sm" :aria-label="t('accessMember')">
                <option value="">{{ t('accessMember') }}</option><option v-for="member in candidates" :key="JSON.stringify(member)" :value="JSON.stringify(member)">{{ accountLabel(member) }}</option>
              </select>
              <button type="button" class="btn btn-sm connect-button" :disabled="blocked || !selectedCandidate || !!scopeRights" @click="askMember(candidates.find(member => JSON.stringify(member) === selectedCandidate), true)">{{ t(groupCandidates ? 'accessAddGroup' : 'accessAdd') }}</button>
            </div>
          </section>
          <section v-if="groups" class="access-section">
            <h4>{{ t('accessAssignedRoles') }}</h4>
            <p class="account-help">{{ t('groupRolesHelp') }}</p>
            <p v-if="!detail.roles.length" class="account-help">{{ t('accessNoRoles') }}</p>
            <ul v-else class="access-members"><li v-for="role in detail.roles" :key="role"><code>{{ role }}</code></li></ul>
          </section>
          <section v-else-if="detail.permissions" class="access-section">
            <h4>{{ t(scope ? 'schemaPrivileges' : 'accountGlobal') }}</h4>
            <label class="field account-schema"><span>{{ t(postgres ? 'postgresSchema' : 'databaseName') }}</span>
              <select v-model="scope" class="select select-sm" :disabled="!!scopeRights">
                <option value="">{{ t('accountGlobal') }}</option>
                <option v-for="schema in schemas" :key="schema" :value="schema">{{ schema }}</option>
              </select>
            </label>
            <fieldset :disabled="blocked">
              <AccountPrivileges :privileges="rights" :value="selectedRights" @change="setRight" />
            </fieldset>
            <div v-if="scopeRights" class="toolbar-group">
              <button type="button" class="btn btn-sm btn-ghost" @click="scopeRights = undefined">{{ t('cancel') }}</button>
              <button type="button" class="btn btn-sm btn-primary" :disabled="blocked" @click="askGrants"><ShieldCheck :size="15" />{{ t('accessReview') }}</button>
            </div>
          </section>
        </template>
      </div>
    </div>
    <dialog ref="review" class="modal account-review" aria-labelledby="access-review-title" @cancel="applying && $event.preventDefault()">
      <div v-if="pending" class="modal-box">
        <h2 id="access-review-title">{{ t('accessReview') }}</h2>
        <p><code>{{ accountLabel(pending.principal) }}</code> · {{ connection.name }}</p>
        <p v-if="pending.action === 'create'">{{ t(groups ? 'newAccessGroup' : 'newRole') }}</p>
        <p v-if="pending.action === 'delete'">{{ t('accessDeleteHelp') }}</p>
        <p v-if="pending.action === 'membership'">{{ t(pending.enabled ? 'accessAdded' : 'accessRemoved', { name: accountLabel(pending.member) }) }}</p>
        <ul v-if="pending.action === 'grants'" class="account-review-items">
          <template v-for="change in changes" :key="change.schema ?? 'global'">
            <li v-if="change.added.length">{{ t('accessGrant', { rights: change.added.join(', ') }) }}</li>
            <li v-if="change.removed.length">{{ t('accessRevoke', { rights: change.removed.join(', ') }) }}</li>
          </template>
        </ul>
        <div class="dialog-actions">
          <button type="button" class="btn btn-sm btn-ghost" :disabled="applying" @click="review?.close()">{{ t('cancel') }}</button>
          <button type="button" class="btn btn-sm" :class="pending.action === 'delete' ? 'btn-error' : 'btn-primary'" :disabled="blocked" @click="apply">{{ t(applying ? 'accountApplying' : 'accountApply') }}</button>
        </div>
      </div>
    </dialog>
  </section>
</template>
