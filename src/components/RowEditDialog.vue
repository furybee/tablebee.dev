<script setup lang="ts">
import { computed, nextTick, ref, useId } from 'vue'
import { CopyPlus, Pencil, Plus } from '@lucide/vue'
import type { Field } from '../api'
import { t } from '../i18n'

type Mode = 'default' | 'value' | 'null'
interface Entry { field: Field; mode: Mode; text: string; defaultAllowed: boolean }
const emit = defineEmits<{ stage: [values: Record<string, string | null>] }>()
const dialog = ref<HTMLDialogElement>()
const titleId = useId()
const entries = ref<Entry[]>([])
const inserting = ref(false)
const duplicating = ref(false)
const heading = computed(() => inserting.value
  ? t(duplicating.value ? 'duplicateRow' : 'insertRow')
  : t('editColumn', { name: entries.value[0]?.field.name ?? '' }))

function show() {
  void nextTick(() => {
    dialog.value?.showModal()
    dialog.value?.querySelector<HTMLElement>('.edit-input')?.focus()
  })
}

function edit(field: Field, current: string | null) {
  inserting.value = false
  duplicating.value = false
  entries.value = [{ field, mode: current === null ? 'null' : 'value', text: current ?? '', defaultAllowed: false }]
  show()
}

function insert(fields: Field[], copied?: Record<string, string | null>) {
  inserting.value = true
  duplicating.value = copied !== undefined
  entries.value = fields.map((field) => {
    const defaultAllowed = field.nullable || field.defaultValue !== null || field.extra.includes('auto_increment')
    const value = copied && Object.hasOwn(copied, field.name) ? copied[field.name] : undefined
    const mode: Mode = value === null ? 'null' : value !== undefined ? 'value' : defaultAllowed ? 'default' : 'value'
    return { field, defaultAllowed, mode, text: value ?? '' }
  })
  show()
}

function close() { dialog.value?.close() }

function submit() {
  const values = Object.fromEntries(entries.value
    .filter((entry) => entry.mode !== 'default')
    .map((entry) => [entry.field.name, entry.mode === 'null' ? null : entry.text]))
  close()
  emit('stage', values)
}

defineExpose({ edit, insert })
</script>

<template>
  <dialog ref="dialog" class="modal" :aria-labelledby="titleId">
    <article class="modal-box connection-box row-edit-box">
      <div class="dialog-heading">
        <div class="connection-symbol"><CopyPlus v-if="duplicating" :size="18" /><Plus v-else-if="inserting" :size="18" /><Pencil v-else :size="16" /></div>
        <h2 :id="titleId">{{ heading }}</h2>
      </div>
      <form class="row-edit-form" @submit.prevent="submit">
        <div class="row-edit-fields">
          <div v-for="(entry, index) in entries" :key="entry.field.name" class="row-edit-field">
            <label :for="`${titleId}-field-${index}`"><strong>{{ entry.field.name }}</strong> <code>{{ entry.field.kind }}</code></label>
            <div class="row-edit-controls">
              <select v-model="entry.mode" class="select select-sm" :aria-label="t('editValue')">
                <option v-if="entry.defaultAllowed" value="default">{{ t('useDefault') }}</option>
                <option value="value">{{ t('editValue') }}</option>
                <option v-if="entry.field.nullable" value="null">{{ t('editNull') }}</option>
              </select>
              <textarea v-if="entry.mode === 'value'" :id="`${titleId}-field-${index}`" v-model="entry.text" class="textarea edit-input" rows="2" maxlength="65536" />
            </div>
          </div>
        </div>
        <div class="dialog-actions">
          <button type="button" class="btn btn-ghost btn-sm" @click="close">{{ t('cancel') }}</button>
          <button class="btn btn-primary btn-sm">{{ t(inserting ? 'stageInsert' : 'stageChange') }}</button>
        </div>
      </form>
    </article>
    <form method="dialog" class="modal-backdrop"><button tabindex="-1">{{ t('close') }}</button></form>
  </dialog>
</template>
