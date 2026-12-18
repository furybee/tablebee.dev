<script setup lang="ts">
import { ref } from 'vue'
import { CircleAlert } from '@lucide/vue'
import { t } from '../i18n'
import type { ConnectionInfo } from '../api'

defineProps<{ sql: string; connection?: ConnectionInfo; database?: string; wideWrite: boolean }>()
const emit = defineEmits<{ confirm: []; dismiss: [] }>()
const dialog = ref<HTMLDialogElement>()

function open() { dialog.value?.showModal() }
function close() { dialog.value?.close() }

function confirm() {
  close()
  emit('confirm')
}
function dismiss() {
  close()
  emit('dismiss')
}
defineExpose({ open, close })
</script>

<template>
  <dialog ref="dialog" class="modal" aria-labelledby="review-title" @cancel.prevent="dismiss">
    <article class="modal-box connection-box review-box">
      <div class="dialog-heading">
        <div class="connection-symbol"><CircleAlert :size="19" /></div>
        <h2 id="review-title">{{ t('reviewQuery') }}</h2>
      </div>
      <p>{{ t('reviewStatement') }}</p>
      <p v-if="wideWrite" class="review-warning">{{ t('wideWrite') }}</p>
      <div v-if="connection" class="review-context">
        <span class="environment-tag" :data-environment="connection.environment">{{ t(connection.environment) }}</span>
        <span v-if="connection.engine === 'sqlite'">{{ connection.database }}</span>
        <span v-else>{{ connection.user }}{{ '@' }}{{ connection.host }}:{{ connection.port }}<template v-if="connection.engine === 'postgres'"> / {{ connection.database }}</template><template v-if="database"> / {{ database }}</template></span>
      </div>
      <pre class="review-sql">{{ sql }}</pre>
      <div class="dialog-actions">
        <button type="button" class="btn btn-ghost btn-sm" autofocus @click="dismiss">{{ t('cancel') }}</button>
        <button type="button" class="btn btn-primary btn-sm" @click="confirm">{{ t('confirmSend') }}</button>
      </div>
    </article>
    <form method="dialog" class="modal-backdrop" @submit.prevent="dismiss"><button tabindex="-1">{{ t('close') }}</button></form>
  </dialog>
</template>
