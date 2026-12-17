<script setup lang="ts">
import { ref } from 'vue'
import type { Bindings } from '../api'
import { t } from '../i18n'
const dialog = ref<HTMLDialogElement>()
const values = ref<{ name: string; value: string; null: boolean }[]>([])
let finish: ((bindings?: Bindings) => void) | undefined
function open(names: string[]) {
  finish?.()
  values.value = names.map((name) => ({ name, value: '', null: false }))
  return new Promise<Bindings | undefined>((resolve) => {
    finish = resolve
    dialog.value?.showModal()
  })
}
function close() { finish?.(); finish = undefined; values.value = [] }
function submit() {
  finish?.(Object.fromEntries(values.value.map(({ name, value, null: isNull }) => [name, isNull ? null : value])))
  finish = undefined
  dialog.value?.close()
}
defineExpose({ open })
</script>
<template>
  <dialog ref="dialog" class="modal" aria-labelledby="bindings-title" @close="close">
    <article class="modal-box connection-box">
      <h2 id="bindings-title">{{ t('queryParameters') }}</h2>
      <form class="index-form" @submit.prevent="submit">
        <div v-for="parameter in values" :key="parameter.name" class="index-fields">
          <label class="field"><span>:{{ parameter.name }}</span><input v-model="parameter.value" class="input" type="text" :disabled="parameter.null" /></label>
          <label class="tls-option"><input v-model="parameter.null" class="checkbox checkbox-sm checkbox-primary" type="checkbox" /> NULL</label>
        </div>
        <div class="dialog-actions">
          <button type="button" class="btn btn-sm btn-ghost" @click="dialog?.close()">{{ t('cancel') }}</button>
          <button type="submit" class="btn btn-sm btn-primary">{{ t('confirmSend') }}</button>
        </div>
      </form>
    </article>
  </dialog>
</template>
