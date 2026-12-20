<script setup lang="ts">
import { ref, shallowRef } from 'vue'
import { Upload } from '@lucide/vue'
import { api, type CsvPreview, type Field, type Separator, type TableRef } from '../api'
import { t, translatedIssue } from '../i18n'
import { insertableFields } from '../table-state'

const props = defineProps<{ sessionId: number; table: TableRef; busy: boolean; capacity: number }>()
const emit = defineEmits<{ stage: [rows: Record<string, string | null>[]] }>()
const dialog = ref<HTMLDialogElement>()
const fields = shallowRef<Field[]>()
const csv = ref('')
const separator = ref<Separator>('comma')
const mapping = ref<(string | null)[]>()
const preview = shallowRef<CsvPreview>()
const error = shallowRef<unknown>()
const busy = ref(false)
const ready = ref(false)

async function open() {
  csv.value = ''
  separator.value = 'comma'
  mapping.value = undefined
  preview.value = undefined
  error.value = undefined
  ready.value = false
  fields.value = undefined
  dialog.value?.showModal()
  busy.value = true
  try {
    const structure = await api.structure(props.sessionId, props.table)
    if (!structure.writable) throw { code: 'readOnlyTable' }
    fields.value = insertableFields(structure.fields)
  } catch (problem) {
    error.value = problem
  } finally { busy.value = false }
}

async function update() {
  if (!csv.value || busy.value) return
  busy.value = true
  error.value = undefined
  ready.value = false
  try {
    const result = await api.previewCsvImport(props.sessionId, { table: props.table, csv: csv.value, separator: separator.value, mapping: mapping.value })
    preview.value = result
    mapping.value = result.mapping
    ready.value = true
  } catch (problem) {
    error.value = problem
  } finally {
    busy.value = false
  }
}

async function pick() {
  if (busy.value) return
  busy.value = true
  error.value = undefined
  try {
    const content = await api.pickImportCsv()
    if (content === null) return
    csv.value = content
    mapping.value = undefined
    preview.value = undefined
  } catch (problem) {
    error.value = problem
    return
  } finally {
    busy.value = false
  }
  await update()
}

function stage() {
  const result = preview.value
  if (!ready.value || !result?.rows.length || result.rejected.length || result.rows.length > props.capacity || props.busy) return
  emit('stage', result.rows)
  dialog.value?.close()
}

defineExpose({ open })
</script>

<template>
  <dialog ref="dialog" class="modal" aria-labelledby="csv-import-title" @cancel="busy && $event.preventDefault()">
    <div class="modal-box connection-box review-box">
      <header class="dialog-heading">
        <div class="connection-symbol"><Upload :size="19" /></div>
        <div><h2 id="csv-import-title">{{ t('importCsv') }}</h2><p class="transfer-target">{{ table.schema }}.{{ table.name }}</p></div>
      </header>
      <div class="database-form">
        <div class="toolbar-group">
          <button type="button" class="btn btn-sm connect-button" :disabled="busy || !fields" @click="pick">{{ t('chooseCsv') }}</button>
          <select v-model="separator" class="select select-sm" :aria-label="t('csvSeparator')" :disabled="busy" @change="mapping = undefined; update()">
            <option value="comma">{{ t('comma') }}</option><option value="semicolon">{{ t('semicolon') }}</option><option value="tab">{{ t('tabSeparator') }}</option>
          </select>
        </div>
        <p v-if="busy && !fields" role="status">{{ t('loadingSchema') }}</p>
        <p v-if="error" class="dialog-error" role="alert">{{ translatedIssue(error) }}</p>
        <template v-if="preview && mapping">
          <div class="transfer-list">
            <label v-for="(header, index) in preview.headers" :key="index" class="field">
              <span>{{ header }}</span>
              <select v-model="mapping[index]" class="select" :disabled="busy" @change="update()">
                <option :value="null">{{ t('skipCsvColumn') }}</option>
                <option v-for="field in fields" :key="field.name" :value="field.name" :disabled="mapping.some((value, other) => index !== other && value === field.name)">{{ field.name }}</option>
              </select>
            </label>
          </div>
          <p role="status">{{ t('importPreviewRows', { count: preview.rowCount, rejected: preview.rejected.length }) }}</p>
          <ul v-if="preview.rejected.length" class="transfer-list dialog-error">
            <li v-for="entry in preview.rejected.slice(0, 20)" :key="entry.line">{{ t('importIssueLine', { line: entry.line, error: translatedIssue(entry.issue) }) }}</li>
          </ul>
          <p v-if="preview.rows.length > capacity" class="dialog-error">{{ t('csvLimit') }}</p>
          <div v-if="preview.sample.length" class="transfer-list csv-preview">
            <table><thead><tr><th v-for="column in mapping.filter(Boolean)" :key="column ?? ''">{{ column }}</th></tr></thead>
              <tbody><tr v-for="(row, index) in preview.sample" :key="index">
                <td v-for="column in mapping.filter(Boolean)" :key="column ?? ''">{{ column && row[column] !== null ? row[column] : 'NULL' }}</td>
              </tr></tbody>
            </table>
          </div>
        </template>
        <div class="dialog-actions">
          <button type="button" class="btn btn-ghost btn-sm" :disabled="busy" @click="dialog?.close()">{{ t('cancel') }}</button>
          <button type="button" class="btn btn-primary btn-sm" :disabled="busy || !ready || props.busy || !preview?.rows.length || !!preview.rejected.length || preview.rows.length > capacity" @click="stage">{{ t('stageCsvImport') }}</button>
        </div>
      </div>
    </div>
  </dialog>
</template>
