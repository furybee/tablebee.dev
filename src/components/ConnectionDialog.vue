<script setup lang="ts">
import { computed, reactive, ref, shallowRef, watch } from 'vue'
import { Database, X } from '@lucide/vue'
import { api, type ConnectionInput } from '../api'
import { t, translatedIssue, type Message } from '../i18n'
import { environments, type Profile } from '../profiles'

const props = defineProps<{ connecting: boolean; error: string }>()
const emit = defineEmits<{ submit: [connection: ConnectionInput, profileId: string | undefined, rememberPassword?: boolean]; dismiss: []; clearError: [] }>()
const dialog = ref<HTMLDialogElement>()
const profileId = ref<string>()
const macOS = /Mac/.test(navigator.platform)
const rememberPassword = ref(false)
const remembered = ref(false)
const tunnelEnabled = ref(false)
const tunnel = reactive({ host: '', port: 22, user: '', identityFile: '', knownHostsFile: '' })
const testing = ref(false)
const testVersion = ref('')
const testError = shallowRef<unknown>()
const fields = ref<Partial<Record<'name' | 'host' | 'port' | 'user', Message>>>({})
const busy = computed(() => props.connecting || testing.value)

const defaults: ConnectionInput = { name: '', host: '127.0.0.1', port: 3306, user: 'root', password: '', database: '', tls: true, environment: 'local' }
const form = reactive<ConnectionInput>({ ...defaults })
watch(form, () => {
  testVersion.value = ''
  testError.value = undefined
  emit('clearError')
})

function open(profile?: Profile) {
  profileId.value = profile?.id
  // Copy only connection fields, so no profile ID enters the IPC payload.
  const source = profile ?? defaults
  Object.assign(form, {
    name: source.name, host: source.host, port: source.port, user: source.user, database: source.database,
    tls: source.tls, environment: source.environment, password: '', readOnly: source.readOnly ?? false,
  })
  remembered.value = !!profile?.rememberPassword
  rememberPassword.value = remembered.value
  tunnelEnabled.value = !!source.ssh
  Object.assign(tunnel, { host: source.ssh?.host ?? '', user: source.ssh?.user ?? '', port: source.ssh?.port ?? 22, identityFile: source.ssh?.identityFile ?? '', knownHostsFile: source.ssh?.knownHostsFile ?? '' })
  fields.value = {}
  testVersion.value = ''
  testError.value = undefined
  dialog.value?.showModal()
}

function close() {
  form.password = ''
  dialog.value?.close()
}

function checkForm(): ConnectionInput | undefined {
  const inputs: ConnectionInput = { ...form, name: form.name.trim(), host: form.host.trim(), user: form.user.trim(), database: form.database.trim(),
    ssh: tunnelEnabled.value ? { ...tunnel, host: tunnel.host.trim(), user: tunnel.user.trim(), identityFile: tunnel.identityFile.trim() || null, knownHostsFile: tunnel.knownHostsFile.trim() || null } : null }
  if (inputs.ssh && (!inputs.ssh.host || !inputs.ssh.user || !Number.isInteger(inputs.ssh.port) || inputs.ssh.port < 1 || inputs.ssh.port > 65535)) {
    testError.value = { code: 'invalidConnection' }
    return
  }
  const errors: typeof fields.value = {}
  if (!inputs.name) errors.name = 'requiredName'
  if (!inputs.host || /[\s/]/.test(inputs.host)) errors.host = 'requiredHost'
  if (!Number.isInteger(inputs.port) || inputs.port < 1 || inputs.port > 65535) errors.port = 'requiredPort'
  if (!inputs.user) errors.user = 'requiredUser'
  fields.value = errors
  if (Object.keys(errors).length) {
    const first = Object.keys(errors)[0]
    dialog.value?.querySelector<HTMLInputElement>(`[name="${first}"]`)?.focus()
    return
  }
  return inputs
}

async function testConnection() {
  const input = checkForm()
  if (!input || busy.value) return
  testing.value = true
  testVersion.value = ''
  testError.value = undefined
  emit('clearError')
  try {
    testVersion.value = await api.testConnection(input, macOS && rememberPassword.value ? profileId.value : undefined)
  } catch (problem) {
    testError.value = problem
  } finally {
    testing.value = false
  }
}

function submit() {
  const input = checkForm()
  if (input && !busy.value) emit('submit', input, profileId.value, macOS && (rememberPassword.value || remembered.value) ? rememberPassword.value : undefined)
}

function dismiss() {
  if (busy.value) return
  close()
  emit('dismiss')
}

defineExpose({ open, close })
</script>

<template>
  <dialog ref="dialog" class="modal connection-dialog" aria-labelledby="connection-title" @cancel.prevent="dismiss">
    <article class="modal-box connection-box">
      <div class="dialog-heading">
        <div class="connection-symbol"><Database :size="19" /></div>
        <h2 id="connection-title">{{ t('mysqlConnection') }}</h2>
        <button class="icon-button dialog-close" :title="t('close')" :aria-label="t('close')" :disabled="busy" @click="dismiss"><X :size="17" /></button>
      </div>
      <form class="connection-form" novalidate @submit.prevent="submit">
        <fieldset class="connection-fields" :disabled="busy">
          <label class="field"><span>{{ t('connectionName') }}</span><input v-model="form.name" name="name" class="input" :aria-invalid="!!fields.name" :placeholder="t('localMysql')" required /><small v-if="fields.name" class="error-text">{{ t(fields.name) }}</small></label>
          <label class="field"><span>{{ t('environment') }}</span><select v-model="form.environment" class="select"><option v-for="environment in environments" :key="environment" :value="environment">{{ t(environment) }}</option></select></label>
          <label class="field"><span>{{ t('host') }}</span><input v-model.trim="form.host" name="host" class="input" :aria-invalid="!!fields.host" required /><small v-if="fields.host" class="error-text">{{ t(fields.host) }}</small></label>
          <label class="field"><span>{{ t('port') }}</span><input v-model.number="form.port" name="port" class="input" type="number" min="1" max="65535" :aria-invalid="!!fields.port" required /><small v-if="fields.port" class="error-text">{{ t(fields.port) }}</small></label>
          <label class="field"><span>{{ t('username') }}</span><input v-model.trim="form.user" name="user" class="input" autocomplete="username" :aria-invalid="!!fields.user" required /><small v-if="fields.user" class="error-text">{{ t(fields.user) }}</small></label>
          <label class="field"><span>{{ t('password') }}</span><input v-model="form.password" class="input" type="password" autocomplete="current-password" /></label>
          <label class="field wide"><span>{{ t('defaultDatabase') }} <small>{{ t('optional') }}</small></span><input v-model.trim="form.database" class="input" :placeholder="t('databaseName')" /></label>
          <label class="tls-option wide"><input v-model="form.tls" class="checkbox checkbox-sm checkbox-primary" type="checkbox" /> {{ t('useTls') }}</label>
          <label class="tls-option wide"><input v-model="form.readOnly" class="checkbox checkbox-sm checkbox-primary" type="checkbox" /> {{ t('readOnlyProfile') }}</label>
          <label v-if="macOS" class="tls-option wide"><input v-model="rememberPassword" class="checkbox checkbox-sm checkbox-primary" type="checkbox" /> {{ t('rememberPassword') }}</label>
          <label class="tls-option wide"><input v-model="tunnelEnabled" class="checkbox checkbox-sm checkbox-primary" type="checkbox" /> {{ t('useSsh') }}</label>
          <template v-if="tunnelEnabled">
            <label class="field"><span>{{ t('sshHost') }}</span><input v-model="tunnel.host" class="input" type="text" required /></label>
            <label class="field"><span>{{ t('sshPort') }}</span><input v-model.number="tunnel.port" class="input" type="number" min="1" max="65535" required /></label>
            <label class="field"><span>{{ t('sshUser') }}</span><input v-model="tunnel.user" class="input" type="text" required /></label>
            <label class="field"><span>{{ t('sshKey') }} <small>{{ t('optional') }}</small></span><input v-model="tunnel.identityFile" class="input" type="text" /></label>
            <label class="field wide"><span>{{ t('sshKnownHosts') }} <small>{{ t('optional') }}</small></span><input v-model="tunnel.knownHostsFile" class="input" type="text" placeholder="~/.ssh/known_hosts" /></label>
            <p class="account-help wide">{{ t('sshHelp') }}</p>
          </template>
        </fieldset>
        <div v-if="testVersion" class="connection-success wide" role="status">{{ t('connectionPassed', { version: testVersion }) }}</div>
        <div v-if="testError || error" class="dialog-error wide" role="alert">{{ testError ? translatedIssue(testError) : error }}</div>
        <div class="dialog-actions wide">
          <button type="button" class="btn btn-ghost btn-sm" :disabled="busy" @click="dismiss">{{ t('cancel') }}</button>
          <button type="button" class="btn btn-sm connect-button" :disabled="busy" @click="testConnection">{{ t(testing ? 'testingConnection' : 'testConnection') }}</button>
          <button class="btn btn-primary btn-sm" :disabled="busy">{{ t(connecting ? 'connecting' : 'signIn') }}</button>
        </div>
      </form>
    </article>
    <form method="dialog" class="modal-backdrop" @submit.prevent="dismiss"><button tabindex="-1">{{ t('close') }}</button></form>
  </dialog>
</template>
