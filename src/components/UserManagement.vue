<script setup lang="ts">
import { computed, onMounted, reactive, ref, shallowRef, watch } from 'vue'
import { ChevronLeft, ChevronRight, CircleAlert, Database, RefreshCw, Search, ShieldCheck, Trash2, UserPlus } from '@lucide/vue'
import { accountsApi, emptyOptions, sameAccount, type Account, type AccountDetail, type AccountEdit, type AccountStatement, type GrantEdit, type Privilege, type Resources } from '../accounts'
import type { ConnectionInfo } from '../api'
import { number, t, translatedIssue, type Message } from '../i18n'
import AccountPrivileges from './AccountPrivileges.vue'

const props = defineProps<{ connection: ConnectionInfo; busy: boolean }>()
const emit = defineEmits<{ journal: [statements: AccountStatement[]] }>()
const applying = defineModel<boolean>('applying', { required: true })
const sections = ['accountGeneral', 'accountGlobal', 'accountDatabase', 'accountResources'] as const
const section = ref<typeof sections[number]>('accountGeneral')
const resourceFields: [keyof Resources, Message][] = [
  ['queries', 'maxQueries'], ['updates', 'maxUpdates'], ['connections', 'maxConnections'], ['simultaneous', 'maxSimultaneous'],
]

const search = ref('')
const page = ref(0)
const list = shallowRef<Account[]>([])
const rights = shallowRef<Privilege[]>([])
const nextPage = ref(false)
const listLoading = ref(false)
const listError = shallowRef<unknown>()
let listRequest = 0

const loading = ref(false)
const error = shallowRef<unknown>()
const feedback = ref('')
const failure = ref('')
const selected = shallowRef<Account>()
const baseline = shallowRef<AccountDetail>()
const creating = ref(false)
const form = reactive({ user: '', host: '', password: '', options: emptyOptions() })
const grants = shallowRef(new Map<string | null, GrantEdit>())
const schema = ref('')
const availableSchemas = shallowRef<string[]>([])
const schemasLoaded = ref(false)
const schemasLoading = ref(false)
const schemasLimited = ref(false)
const schemaError = shallowRef<unknown>()
let detailRequest = 0

const dialog = ref<HTMLDialogElement>()
const dialogMode = ref<'review' | 'delete' | 'discard'>('review')
let discardedAction: (() => void) | undefined
const account = computed<Account>(() => ({ user: form.user, host: form.host.trim() }))
const exists = computed(() => creating.value || !!baseline.value)
const originalOptions = computed(() => baseline.value?.options ?? emptyOptions())
const resourceChanges = computed(() => resourceFields.some(([key]) => form.options.resources[key] !== originalOptions.value.resources[key]))
const lockChanges = computed(() => form.options.locked !== originalOptions.value.locked)
const rename = computed(() => !!selected.value && !sameAccount(account.value, selected.value))
const dirty = computed(() => exists.value && (creating.value || rename.value || !!form.password || resourceChanges.value || lockChanges.value || grants.value.size > 0))
const directSchemas = computed(() => new Map(Object.entries(baseline.value?.schemas ?? {})))
const schemaNames = computed(() => [...new Set([...availableSchemas.value, ...directSchemas.value.keys()])].sort((a, b) => a.localeCompare(b)))
const schemaPrivileges = computed(() => rights.value.filter((right) => right.schema))
const grantEdits = computed(() => [...grants.value.values()])
const reviewItems = computed(() => {
  const items: string[] = []
  if (creating.value) items.push(t('accountCreated'))
  if (rename.value) items.push(t('accountRenamed', { name: accountLabel(account.value) }))
  if (!creating.value && form.password) items.push(t('accountPasswordChanged'))
  if (lockChanges.value) items.push(t(form.options.locked ? 'accountLockedChanged' : 'accountUnlocked'))
  if (resourceChanges.value) items.push(t('accountResourcesChanged'))
  return items
})
const grantSummary = computed(() => grantEdits.value.map((grant) => ({
  scope: grant.schema,
  added: grant.after.filter((right) => !grant.before.includes(right)),
  removed: grant.before.filter((right) => !grant.after.includes(right)),
})))

function accountLabel(value: Account) {
  return `${value.user || '∅'}@${value.host}`
}

async function loadList() {
  const request = ++listRequest
  listLoading.value = true
  listError.value = undefined
  try {
    const data = await accountsApi.list(props.connection.sessionId, search.value.trim(), page.value)
    if (request === listRequest) {
      list.value = data.accounts
      nextPage.value = data.hasNext
      rights.value = data.privileges
      listError.value = data.issue
    }
  } catch (problem) {
    if (request === listRequest) {
      list.value = []
      nextPage.value = false
      listError.value = problem
    }
  } finally {
    if (request === listRequest) listLoading.value = false
  }
}

function resetPage(value: string) {
  search.value = value
  page.value = 0
}

watch([search, page], (_, __, onCleanup) => {
  listRequest += 1
  listLoading.value = true
  const timer = window.setTimeout(loadList, 180)
  onCleanup(() => window.clearTimeout(timer))
})
onMounted(loadList)

async function loadSchemas() {
  if (schemasLoaded.value || schemasLoading.value) return
  schemasLoading.value = true
  schemaError.value = undefined
  try {
    const result = await accountsApi.schemas(props.connection.sessionId)
    availableSchemas.value = result.names
    schemasLimited.value = result.limited
    schemasLoaded.value = true
  } catch (problem) {
    schemaError.value = problem
  } finally {
    schemasLoading.value = false
  }
}

function showSection(next: typeof section.value) {
  section.value = next
  if (next === 'accountDatabase') void loadSchemas()
}

function askDiscard(action: () => void) {
  if (!dirty.value) {
    action()
    return
  }
  discardedAction = action
  dialogMode.value = 'discard'
  dialog.value?.showModal()
}

function clearDraft() {
  form.user = ''
  form.host = ''
  form.password = ''
  form.options = emptyOptions()
  baseline.value = undefined
  selected.value = undefined
  creating.value = false
  grants.value = new Map()
  error.value = undefined
  schema.value = ''
}

async function loadAccount(value: Account, resetSection = true) {
  const request = ++detailRequest
  clearDraft()
  if (resetSection) section.value = 'accountGeneral'
  selected.value = value
  loading.value = true
  try {
    const data = await accountsApi.detail(props.connection.sessionId, value)
    if (request !== detailRequest) return
    baseline.value = data
    form.user = value.user
    form.host = value.host
    form.options = { locked: data.options.locked, resources: { ...data.options.resources } }
  } catch (problem) {
    if (request === detailRequest) error.value = problem
  } finally {
    if (request === detailRequest) loading.value = false
  }
}

function choose(value: Account) {
  if (sameAccount(value, selected.value)) return
  askDiscard(() => {
    feedback.value = ''
    failure.value = ''
    void loadAccount(value)
  })
}

function create() {
  if (creating.value) return
  askDiscard(() => {
    detailRequest += 1
    loading.value = false
    clearDraft()
    feedback.value = ''
    failure.value = ''
    section.value = 'accountGeneral'
    creating.value = true
  })
}

function reload() {
  const current = selected.value
  askDiscard(() => {
    feedback.value = ''
    failure.value = ''
    if (current) void loadAccount(current, false)
    schemasLoaded.value = false
    if (section.value === 'accountDatabase') void loadSchemas()
    void loadList()
  })
}

function originalRights(scope: string | null) {
  return (scope === null ? baseline.value?.global : directSchemas.value.get(scope)) ?? []
}

function selectedRights(scope: string | null) {
  return grants.value.get(scope)?.after ?? originalRights(scope)
}

function toggleRight(scope: string | null, name: string, checked: boolean) {
  const before = originalRights(scope)
  const after = new Set(selectedRights(scope))
  if (checked) after.add(name)
  else after.delete(name)
  const next = new Map(grants.value)
  if (before.length === after.size && before.every((right) => after.has(right))) next.delete(scope)
  else next.set(scope, { schema: scope, before, after: [...after].sort() })
  grants.value = next
}

function validate() {
  if (
    ((creating.value || rename.value) && (!form.user.trim() || Array.from(form.user).length > 32 || !account.value.host || Array.from(account.value.host).length > 255))
    || (creating.value && !form.password) || new TextEncoder().encode(form.password).length > 4096
    || /[\u0000-\u001F\u007F]/.test(form.user + form.host) || form.password.includes('\0')
  ) {
    section.value = 'accountGeneral'
    return t('invalidAccount')
  }
  if (resourceFields.some(([key]) => {
    const value = form.options.resources[key]
    return !Number.isInteger(value) || value < 0 || value > 4_294_967_295
  })) {
    section.value = 'accountResources'
    return t('accountResourcesInvalid')
  }
}

function openReview() {
  if (!dirty.value || props.busy || applying.value) return
  error.value = validate()
  if (error.value) return
  dialogMode.value = 'review'
  dialog.value?.showModal()
}

function openDelete() {
  dialogMode.value = 'delete'
  dialog.value?.showModal()
}

async function confirm() {
  if (dialogMode.value === 'discard') {
    dialog.value?.close()
    discardedAction?.()
    discardedAction = undefined
    return
  }
  if (props.busy || applying.value) return
  const deleting = dialogMode.value === 'delete'
  const edit: AccountEdit = deleting
    ? { action: 'delete', account: selected.value! }
    : { action: 'save', original: selected.value ?? null, account: account.value, password: form.password || null, before: originalOptions.value, options: form.options, grants: grantEdits.value }
  applying.value = true
  error.value = undefined
  failure.value = ''
  feedback.value = ''
  try {
    const result = await accountsApi.edit(props.connection.sessionId, edit)
    emit('journal', result.journal)
    dialog.value?.close()
    if (result.failure && !result.completed && result.journal.at(-1)?.state === 'error') {
      error.value = result.failure
      return
    }
    clearDraft()
    if (result.failure) {
      failure.value = translatedIssue(result.failure)
      if (result.completed) feedback.value = t('accountPartial', { count: number.value.format(result.completed) })
    } else {
      feedback.value = t(deleting ? 'accountDeleted' : 'accountUpdated')
    }
    await Promise.all([loadList(), result.account ? loadAccount(result.account) : Promise.resolve()])
  } catch (problem) {
    dialog.value?.close()
    error.value = problem
  } finally {
    applying.value = false
  }
}
</script>

<template>
  <section class="account-manager" :aria-label="t('settingsUsers')">
    <div class="account-header">
      <div>
        <h2>{{ t('settingsUsers') }}</h2>
        <p :title="t('accountTarget')"><Database :size="14" /> {{ connection.name }} <span>·</span> <code>{{ connection.host }}:{{ connection.port }}</code> <span class="environment-tag" :data-environment="connection.environment">{{ t(connection.environment) }}</span></p>
      </div>
      <button type="button" class="btn btn-sm connect-button" :disabled="creating || applying" @click="create"><UserPlus :size="16" /> {{ t('newAccount') }}</button>
    </div>

    <div v-if="failure" class="account-alert error-text" role="alert"><CircleAlert :size="16" /> {{ failure }}</div>
    <p v-if="feedback" class="account-status" role="status">{{ feedback }}</p>

    <div class="account-workspace">
      <aside class="account-directory" :aria-label="t('accountList')">
        <div class="account-list-header">
          <label class="search-field"><Search :size="15" /><input :value="search" type="search" maxlength="255" :placeholder="t('accountSearchPlaceholder')" :aria-label="t('accountSearch')" @input="resetPage(($event.target as HTMLInputElement).value)" /></label>
          <button type="button" class="icon-button" :title="t('accountReload')" :aria-label="t('accountReload')" :disabled="applying || listLoading" @click="reload"><RefreshCw :size="15" /></button>
        </div>
        <div v-if="listError" class="account-list-note error-text" role="alert">{{ translatedIssue(listError) }}</div>
        <p v-else-if="listLoading" class="account-list-note" role="status">{{ t('accountLoading') }}</p>
        <p v-else-if="!list.length" class="account-list-note">{{ t('accountNoResults') }}</p>
        <ul v-else class="account-list">
          <li v-for="item in list" :key="JSON.stringify(item)">
            <button type="button" :aria-pressed="sameAccount(item, selected)" :disabled="applying" :title="accountLabel(item)" @click="choose(item)">
              <strong>{{ item.user || '∅' }}</strong><code>{{ item.host }}</code>
            </button>
          </li>
        </ul>
        <div v-if="page || nextPage" class="account-list-pager">
          <button type="button" class="icon-button" :disabled="page === 0 || listLoading" :title="t('previousPage')" :aria-label="t('previousPage')" @click="page--"><ChevronLeft :size="16" /></button>
          <span>{{ number.format(page + 1) }}</span>
          <button type="button" class="icon-button" :disabled="!nextPage || listLoading" :title="t('nextPage')" :aria-label="t('nextPage')" @click="page++"><ChevronRight :size="16" /></button>
        </div>
      </aside>

      <div class="account-editor">
        <p v-if="loading" class="account-editor-note" role="status">{{ t('accountLoadingDetail') }}</p>
        <p v-else-if="!exists && !error" class="account-editor-note">{{ t('accountChoose') }}</p>
        <div v-if="error" class="account-alert error-text" role="alert"><CircleAlert :size="16" /> {{ translatedIssue(error) }}</div>

        <template v-if="exists">
          <div class="account-editor-heading"><strong>{{ creating ? t('newAccount') : accountLabel(selected!) }}</strong></div>
          <div class="account-sections" role="group" :aria-label="t('settingsUsers')">
            <button v-for="part in sections" :key="part" type="button" :aria-pressed="section === part" @click="showSection(part)">{{ t(part) }}</button>
          </div>

          <fieldset class="account-fields" :disabled="applying">
            <div v-if="section === 'accountGeneral'" class="account-identity">
              <label class="field"><span>{{ t('accountUser') }}</span><input v-model="form.user" class="input" type="text" autocomplete="off" spellcheck="false" maxlength="64" required /></label>
              <label class="field"><span>{{ t('accountHost') }}</span><input v-model="form.host" class="input" type="text" autocomplete="off" spellcheck="false" :placeholder="'127.0.0.1'" maxlength="255" required /><small>{{ t('accountHostHelp') }}</small></label>
              <label class="field account-password"><span>{{ t(creating ? 'accountPassword' : 'accountNewPassword') }}</span><input v-model="form.password" class="input" type="password" autocomplete="new-password" maxlength="4096" :required="creating" /><small v-if="!creating">{{ t('accountPasswordHelp') }}</small></label>
              <p v-if="baseline?.plugin" class="account-help account-password">{{ t('accountAuthentication') }} · <code>{{ baseline.plugin }}</code></p>
              <label class="account-lock"><input v-model="form.options.locked" type="checkbox" class="checkbox checkbox-sm checkbox-primary" /><span>{{ t('accountLocked') }}<small>{{ t('accountLockedHelp') }}</small></span></label>
            </div>

            <template v-else-if="section === 'accountGlobal'">
              <p class="account-help">{{ t('accountGlobalHelp') }}</p>
              <AccountPrivileges :privileges="rights" :value="selectedRights(null)" @change="(name, checked) => toggleRight(null, name, checked)" />
            </template>

            <template v-else-if="section === 'accountDatabase'">
              <p class="account-help">{{ t('accountDatabaseHelp') }}</p>
              <label class="field account-schema"><span>{{ t('databaseName') }}</span>
                <select v-model="schema" class="select select-sm">
                  <option value="">{{ t('chooseDatabase') }}</option>
                  <option v-for="name in schemaNames" :key="name" :value="name">{{ name }}</option>
                </select>
              </label>
              <p v-if="schemasLimited" class="account-help">{{ t('accountSchemaLimit') }}</p>
              <p v-if="schemasLoading" class="account-help" role="status">{{ t('loadingSchema') }}</p>
              <p v-if="schemaError" class="account-help error-text" role="alert">{{ translatedIssue(schemaError) }}</p>
              <AccountPrivileges v-if="schema" :privileges="schemaPrivileges" :value="selectedRights(schema)" @change="(name, checked) => toggleRight(schema, name, checked)" />
              <p v-else-if="!schemasLoading && !schemaError" class="account-help">{{ t('accountChooseSchema') }}</p>
              <details v-if="baseline?.patterns.length" class="account-patterns">
                <summary>{{ t('accountPatternGrants') }}</summary>
                <dl><template v-for="grant in baseline.patterns" :key="grant.pattern"><dt><code>{{ grant.pattern }}</code></dt><dd><code>{{ grant.privileges.join(', ') }}</code></dd></template></dl>
              </details>
            </template>

            <template v-else>
              <p class="account-help">{{ t('accountResourceHelp') }}</p>
              <div class="account-limits">
                <label v-for="[key, label] in resourceFields" :key="key" class="field"><span>{{ t(label) }}</span><input v-model.number="form.options.resources[key]" class="input" type="number" min="0" max="4294967295" step="1" required /></label>
              </div>
            </template>
          </fieldset>

          <div class="account-editor-actions">
            <button v-if="selected" type="button" class="btn btn-sm account-delete" :disabled="busy || applying" @click="openDelete"><Trash2 :size="15" /> {{ t('accountDelete') }}</button>
            <div class="account-apply-actions">
              <button v-if="dirty" type="button" class="btn btn-sm btn-ghost" :disabled="applying" @click="askDiscard(() => selected ? loadAccount(selected, false) : clearDraft())">{{ t('cancel') }}</button>
              <button type="button" class="btn btn-sm btn-primary" :disabled="!dirty || busy || applying" @click="openReview"><ShieldCheck :size="16" /> {{ t('accountReview') }}</button>
            </div>
          </div>
        </template>
      </div>
    </div>

    <dialog ref="dialog" class="modal account-review" aria-labelledby="account-review-title" @cancel="applying && $event.preventDefault()">
      <div class="modal-box">
        <h2 id="account-review-title">{{ t(dialogMode === 'delete' ? 'accountDelete' : dialogMode === 'discard' ? 'accountDiscard' : 'accountReview') }}</h2>
        <template v-if="dialogMode === 'discard'"><p>{{ t('accountDiscardHelp') }}</p></template>
        <template v-else>
          <p class="account-review-target"><strong>{{ connection.name }}</strong> · <code>{{ connection.host }}:{{ connection.port }}</code> <span class="environment-tag" :data-environment="connection.environment">{{ t(connection.environment) }}</span></p>
          <p><code>{{ accountLabel(selected ?? account) }}</code></p>
          <p v-if="dialogMode === 'delete'">{{ t('accountDeleteHelp') }}</p>
          <template v-else>
            <ul v-if="reviewItems.length" class="account-review-items"><li v-for="item in reviewItems" :key="item">{{ item }}</li></ul>
            <dl v-if="grantSummary.length" class="account-review-grants">
              <template v-for="{ scope, added, removed } in grantSummary" :key="scope ?? '*.*'">
                <dt>{{ scope ?? t('accountGlobal') }}</dt>
                <dd v-if="added.length">{{ t('accountGrant') }} <code>{{ added.join(', ') }}</code></dd>
                <dd v-if="removed.length">{{ t('accountRevoke') }} <code>{{ removed.join(', ') }}</code></dd>
              </template>
            </dl>
            <p class="account-help">{{ t('accountReviewHelp') }}</p>
          </template>
        </template>
        <div class="dialog-actions">
          <button type="button" class="btn btn-sm btn-ghost" :disabled="applying" @click="dialog?.close()">{{ t('accountBack') }}</button>
          <button type="button" class="btn btn-sm" :class="dialogMode === 'delete' ? 'btn-error' : 'btn-primary'" :disabled="applying || (dialogMode !== 'discard' && busy)" @click="confirm">{{ t(applying ? 'accountApplying' : dialogMode === 'delete' ? 'accountDeleteConfirm' : dialogMode === 'discard' ? 'accountDiscard' : 'accountApply') }}</button>
        </div>
      </div>
    </dialog>
  </section>
</template>
