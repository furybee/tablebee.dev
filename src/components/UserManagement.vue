<script setup lang="ts">
import { computed, ref, shallowRef } from 'vue'
import { CircleAlert, Database, ShieldCheck, Trash2, UserPlus } from '@lucide/vue'
import { accountLabel, accountsApi, sameAccount, type Account, type AccountEdit, type AccountStatement } from '../accounts'
import { useAccountDraft, resourceFields } from '../account-draft'
import { useAccountDirectory } from '../account-directory'
import type { ConnectionInfo } from '../api'
import { number, t, translatedIssue } from '../i18n'
import AccountPrivileges from './AccountPrivileges.vue'
import AccountDirectory from './AccountDirectory.vue'

const props = defineProps<{ connection: ConnectionInfo; busy: boolean }>()
const emit = defineEmits<{ journal: [statements: AccountStatement[]] }>()
const applying = defineModel<boolean>('applying', { required: true })
const mysql = computed(() => !props.connection.engine || props.connection.engine === 'mysql')
const postgres = computed(() => props.connection.engine === 'postgres')
const singleStore = computed(() => props.connection.engine === 'singlestore')
type Section = 'accountGeneral' | 'accountGlobal' | 'accountDatabase' | 'accountResources'
const sections = computed<Section[]>(() => mysql.value
  ? ['accountGeneral', 'accountGlobal', 'accountDatabase', 'accountResources']
  : ['accountGeneral', 'accountGlobal', 'accountDatabase'])
const section = ref<Section>('accountGeneral')
const loading = ref(false)
const error = shallowRef<unknown>()
const feedback = ref('')
const failure = ref('')
const schema = ref('')
let detailRequest = 0

const dialog = ref<HTMLDialogElement>()
const dialogMode = ref<'review' | 'delete' | 'discard'>('review')
let discardedAction: (() => void) | undefined
const directory = useAccountDirectory(() => props.connection.sessionId)
const { rights, availableSchemas, schemasLoaded, schemasLoading, schemasLimited, schemaError, loadList, loadSchemas } = directory
const draft = useAccountDraft(() => props.connection.engine ?? 'mysql')
const { selected, baseline, creating, form, account, exists, dirty, directSchemas, reviewItems, grantSummary, selectedRights, toggleRight } = draft
const schemaNames = computed(() => [...new Set([...availableSchemas.value, ...directSchemas.value.keys()])].sort((a, b) => a.localeCompare(b)))
const globalPrivileges = computed(() => postgres.value ? rights.value.filter((right) => !right.schema) : rights.value)
const schemaPrivileges = computed(() => rights.value.filter((right) => right.schema))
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
  draft.clearDraft()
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
    draft.setLoadedAccount(value, data)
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

function openReview() {
  if (!dirty.value || props.busy || applying.value) return
  const problem = draft.validate()
  error.value = problem?.message
  if (problem) {
    section.value = problem.section
    return
  }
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
    : draft.reviewEdit()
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
      <AccountDirectory :directory="directory" :selected="selected" :applying="applying" @choose="choose" @reload="reload" />

      <div class="account-editor">
        <p v-if="loading" class="account-editor-note" role="status">{{ t('accountLoadingDetail') }}</p>
        <p v-else-if="!exists && !error" class="account-editor-note">{{ t('accountChoose') }}</p>
        <div v-if="error" class="account-alert error-text" role="alert"><CircleAlert :size="16" /> {{ translatedIssue(error) }}</div>

        <template v-if="exists">
          <div class="account-editor-heading"><strong>{{ creating ? t('newAccount') : accountLabel(selected!) }}</strong></div>
          <div class="account-sections" role="group" :aria-label="t('settingsUsers')">
            <button v-for="part in sections" :key="part" type="button" :aria-pressed="section === part" @click="showSection(part)">{{ t(part === 'accountDatabase' && postgres ? 'schemaPrivileges' : part) }}</button>
          </div>

          <fieldset class="account-fields" :disabled="applying">
            <div v-if="section === 'accountGeneral'" class="account-identity">
              <label class="field"><span>{{ t('accountUser') }}</span><input v-model="form.user" :readonly="singleStore && !creating" class="input" type="text" autocomplete="off" spellcheck="false" maxlength="64" required /></label>
              <label v-if="!postgres" class="field"><span>{{ t('accountHost') }}</span><input v-model="form.host" :readonly="singleStore && !creating" class="input" type="text" autocomplete="off" spellcheck="false" :placeholder="'127.0.0.1'" maxlength="255" required /><small>{{ t('accountHostHelp') }}</small></label>
              <label v-if="!singleStore || creating || baseline?.plugin === 'NATIVE'" class="field account-password"><span>{{ t(creating ? 'accountPassword' : 'accountNewPassword') }}</span><input v-model="form.password" class="input" type="password" autocomplete="new-password" maxlength="4096" :required="creating" /><small v-if="!creating">{{ t('accountPasswordHelp') }}</small></label>
              <p v-if="baseline?.plugin" class="account-help account-password">{{ t('accountAuthentication') }} · <code>{{ baseline.plugin }}</code></p>
              <label class="account-lock"><input v-model="form.options.locked" type="checkbox" class="checkbox checkbox-sm checkbox-primary" /><span>{{ t('accountLocked') }}<small>{{ t('accountLockedHelp') }}</small></span></label>
            </div>

            <template v-else-if="section === 'accountGlobal'">
              <p class="account-help">{{ t(postgres ? 'roleFlagsHelp' : 'accountGlobalHelp') }}</p>
              <AccountPrivileges :privileges="globalPrivileges" :value="selectedRights(null)" @change="(name, checked) => toggleRight(null, name, checked)" />
            </template>

            <template v-else-if="section === 'accountDatabase'">
              <p class="account-help">{{ t(postgres ? 'pgSchemaPrivilegesHelp' : 'accountDatabaseHelp') }}</p>
              <label class="field account-schema"><span>{{ t(postgres ? 'postgresSchema' : 'databaseName') }}</span>
                <select v-model="schema" class="select select-sm">
                  <option value="">{{ t(postgres ? 'chooseSchema' : 'chooseDatabase') }}</option>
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
