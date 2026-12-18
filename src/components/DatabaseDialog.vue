<script setup lang="ts">
import { computed, ref, shallowRef } from 'vue'
import { DatabasePlus } from '@lucide/vue'
import { api, type ConnectionInfo, type DatabaseOptions, type DdlOutcome } from '../api'
import { t, translatedIssue } from '../i18n'

const props = defineProps<{ connection: ConnectionInfo; busy: boolean }>()
const applying = defineModel<boolean>('applying', { required: true })
const emit = defineEmits<{
  created: [sessionId: number, name: string]
  journal: [outcome: DdlOutcome]
}>()
const dialog = ref<HTMLDialogElement>()
const name = ref('')
const encoding = ref('')
const collation = ref('')
const loading = ref(false)
const options = shallowRef<DatabaseOptions>()
const optionsError = shallowRef<unknown>()
const error = shallowRef<unknown>()
let optionsRequest = 0

const configurable = computed(() => props.connection.engine !== 'singlestore')
const collations = computed(() => [...new Set(
  options.value?.collations
    .filter((entry) => !encoding.value || !entry.encoding || entry.encoding === encoding.value)
    .map((entry) => entry.name),
)])
const nameIssue = computed(() => {
  const value = name.value.trim()
  const engine = props.connection.engine
  const tooLong = engine === 'postgres' ? new TextEncoder().encode(value).length > 63 : [...value].length > 64
  if (tooLong || /\p{Cc}/u.test(value)) return 'invalidDatabaseName'
  if (engine === 'singlestore' && value && !/^[a-z_][a-z0-9_]*$/i.test(value)) return 'invalidSingleStoreDatabaseName'
  if (engine !== 'postgres' && /[./\\]/.test(value)) return 'invalidDatabaseName'
})

async function open() {
  if (props.busy || props.connection.readOnly || !dialog.value || dialog.value.open) return
  const request = ++optionsRequest
  const sessionId = props.connection.sessionId
  name.value = ''
  encoding.value = ''
  collation.value = ''
  options.value = undefined
  error.value = undefined
  optionsError.value = undefined
  loading.value = configurable.value
  dialog.value.showModal()
  if (!configurable.value) return
  try {
    const result = await api.databaseOptions(sessionId)
    if (request === optionsRequest && props.connection.sessionId === sessionId) options.value = result
  } catch (problem) {
    if (request === optionsRequest && props.connection.sessionId === sessionId) optionsError.value = problem
  } finally {
    if (request === optionsRequest) loading.value = false
  }
}

function updateEncoding() {
  if (!collations.value.includes(collation.value)) collation.value = ''
}

async function create() {
  const target = props.connection
  const database = name.value.trim()
  if (!database || nameIssue.value || target.readOnly || props.busy || applying.value) return
  applying.value = true
  error.value = undefined
  try {
    const outcome = await api.createDatabase(target.sessionId, {
      name: database, encoding: encoding.value || null, collation: collation.value || null,
    })
    if (props.connection.sessionId !== target.sessionId) return
    emit('journal', outcome)
    if (outcome.issue) {
      error.value = outcome.issue
      return
    }
    dialog.value?.close()
    emit('created', target.sessionId, database)
  } catch (problem) {
    if (props.connection.sessionId === target.sessionId) error.value = problem
  } finally {
    applying.value = false
  }
}

defineExpose({ open })
</script>

<template>
  <dialog ref="dialog" class="modal" aria-labelledby="create-database-title" @cancel="applying && $event.preventDefault()">
    <div class="modal-box connection-box database-box">
      <header class="dialog-heading">
        <div class="connection-symbol"><DatabasePlus :size="19" /></div>
        <div class="database-dialog-heading">
          <h2 id="create-database-title">{{ t('createDatabase') }}</h2>
          <p><span class="environment-tag" :data-environment="connection.environment">{{ t(connection.environment) }}</span>{{ connection.name }}</p>
        </div>
      </header>
      <form class="database-form" @submit.prevent="create">
        <label class="field">
          <span>{{ t('databaseName') }}</span>
          <input v-model="name" class="input" type="text" autocomplete="off" autofocus required :disabled="applying" :aria-invalid="!!nameIssue || undefined" />
        </label>
        <template v-if="configurable">
          <label class="field">
            <span>{{ t('databaseEncoding') }}</span>
            <select v-model="encoding" class="select" :disabled="applying || loading || !options?.encodings.length" @change="updateEncoding">
              <option value="">{{ t('defaultValue') }}</option>
              <option v-for="value in options?.encodings" :key="value" :value="value">{{ value }}</option>
            </select>
          </label>
          <label class="field">
            <span>{{ t('collation') }}</span>
            <select v-model="collation" class="select" :disabled="applying || loading || !collations.length">
              <option value="">{{ t('defaultValue') }}</option>
              <option v-for="value in collations" :key="value" :value="value">{{ value }}</option>
            </select>
          </label>
        </template>
        <p v-if="nameIssue" class="dialog-error" role="alert">{{ t(nameIssue) }}</p>
        <p v-else-if="error || optionsError" class="dialog-error" role="alert">{{ translatedIssue(error || optionsError) }}</p>
        <div class="dialog-actions">
          <button type="button" class="btn btn-ghost btn-sm" :disabled="applying" @click="dialog?.close()">{{ t('cancel') }}</button>
          <button type="submit" class="btn btn-primary btn-sm" :disabled="!name.trim() || !!nameIssue || busy || applying">{{ t(applying ? 'creatingDatabase' : 'createDatabaseConfirm') }}</button>
        </div>
      </form>
    </div>
  </dialog>
</template>
