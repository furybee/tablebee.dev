<script setup lang="ts">
import { computed, ref, shallowRef } from 'vue'
import { CopyPlus, Eraser, Trash2 } from '@lucide/vue'
import { api, type DdlOutcome, type TableAction, type TableRef } from '../api'
import { useDdlReview } from '../ddl-review'
import { t, translatedIssue } from '../i18n'

const props = defineProps<{ sessionId: number; busy: boolean }>()
const emit = defineEmits<{ journal: [outcome: DdlOutcome]; applied: [table: TableRef, edit: TableAction] }>()
const applying = defineModel<boolean>('applying', { required: true })
const dialog = ref<HTMLDialogElement>()
const table = shallowRef<TableRef>()
const action = ref<TableAction['action']>('clone')
const name = ref('')
const data = ref(false)
const edit = computed<TableAction>(() => action.value === 'clone' ? { action: 'clone', name: name.value.trim(), data: data.value } : { action: action.value })
const invalidName = computed(() => action.value === 'clone' && (!name.value.trim() || name.value.trim() === table.value?.name))
const { prepared, reviewing, error, reset, review, apply } = useDdlReview(
  () => ({ sessionId: props.sessionId, busy: props.busy }), applying,
  { prepare: api.prepareTableAction, apply: api.applyTableAction },
  (outcome) => emit('journal', outcome),
  (target) => {
    if (prepared.value) emit('applied', target, prepared.value.edit)
    dialog.value?.close()
  },
)
const locked = computed(() => applying.value || reviewing.value)

function open(target: TableRef, choice: TableAction['action']) {
  if (props.busy) return
  table.value = target
  action.value = choice
  name.value = ''
  data.value = false
  reset()
  dialog.value?.showModal()
  if (choice !== 'clone') void review(target, edit.value)
}
function submit() {
  if (prepared.value) void apply()
  else if (table.value && !invalidName.value) void review(table.value, edit.value)
}

defineExpose({ open })
</script>

<template>
  <dialog ref="dialog" class="modal" aria-labelledby="table-action-title" @cancel="locked && $event.preventDefault()">
    <article class="modal-box connection-box review-box">
      <header class="dialog-heading">
        <div class="connection-symbol"><CopyPlus v-if="action === 'clone'" :size="18" /><Eraser v-else-if="action === 'truncate'" :size="18" /><Trash2 v-else :size="18" /></div>
        <div><h2 id="table-action-title">{{ t(action === 'clone' ? 'cloneTable' : action === 'truncate' ? 'truncateTable' : 'dropTableObject') }}</h2>
          <p v-if="table" class="transfer-target">{{ table.schema }}.{{ table.name }}</p></div>
      </header>
      <form class="database-form" @submit.prevent="submit">
        <template v-if="action === 'clone'">
          <label class="field"><span>{{ t('cloneTableName') }}</span><input v-model="name" class="input" type="text" required autofocus :disabled="locked || !!prepared" /></label>
          <label class="tls-option"><input v-model="data" type="checkbox" class="checkbox checkbox-sm" :disabled="locked || !!prepared" />{{ t('cloneTableRows') }}</label>
          <p class="muted">{{ t('cloneTableHelp') }}</p>
        </template>
        <p v-else class="review-warning">{{ t(action === 'truncate' ? 'truncateTableHelp' : 'dropTableHelp') }}</p>
        <p v-if="reviewing" role="status">{{ t('loadingSchema') }}</p>
        <pre v-if="prepared" class="review-sql">{{ prepared.preview.sql }}</pre>
        <p v-if="error" class="dialog-error" role="alert">{{ translatedIssue(error) }}</p>
        <div class="dialog-actions">
          <button type="button" class="btn btn-ghost btn-sm" :disabled="locked" @click="dialog?.close()">{{ t('cancel') }}</button>
          <button v-if="action === 'clone' && prepared" type="button" class="btn btn-ghost btn-sm" :disabled="locked" @click="reset">{{ t('editTableAction') }}</button>
          <button type="submit" class="btn btn-sm" :class="prepared && action !== 'clone' ? 'btn-error' : 'btn-primary'" :disabled="props.busy || locked || invalidName">{{ t(prepared ? 'confirmSend' : 'reviewQuery') }}</button>
        </div>
      </form>
    </article>
  </dialog>
</template>
