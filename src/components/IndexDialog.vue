<script setup lang="ts">
import { computed, ref, shallowRef } from 'vue'
import { ArrowDown, ArrowUp, CircleAlert, Plus, Trash2 } from '@lucide/vue'
import { api, type Direction, type Field, type IndexEdit, type IndexKind, type IndexOutcome, type IndexPreview, type TableRef } from '../api'
import { t, translatedIssue } from '../i18n'

const props = defineProps<{ table: TableRef; sessionId: number; fields: Field[]; busy: boolean }>()
const emit = defineEmits<{ journal: [outcome: IndexOutcome]; refresh: [] }>()
const applying = defineModel<boolean>('applying', { required: true })
const dialog = ref<HTMLDialogElement>()
const action = ref<IndexEdit['action']>('create')
const original = ref('')
const name = ref('')
const kind = ref<IndexKind>('index')
const parts = ref<{ id: number; column: string; direction: Direction; prefix: number | '' }[]>([])
let nextPart = 0
const edit = shallowRef<IndexEdit>()
const preview = shallowRef<IndexPreview>()
const reviewing = ref(false)
const error = shallowRef<unknown>()

const title = computed(() => t(action.value === 'create' ? 'indexCreate' : action.value === 'rename' ? 'indexRename' : 'indexDrop'))
const ordered = computed(() => kind.value === 'index' || kind.value === 'unique')
const eligible = computed(() => props.fields.filter((field) => {
  if (kind.value === 'fulltext') return /^(char|varchar|(?:tiny|medium|long)?text)$/.test(field.dataType)
  if (kind.value === 'spatial') return !field.nullable && /^(geometry|point|linestring|polygon|multipoint|multilinestring|multipolygon|geometrycollection)$/.test(field.dataType)
  return true
}))

function prefixAllowed(column: string) {
  return props.fields.some((field) => field.name === column && /^(char|varchar|binary|varbinary|(?:tiny|medium|long)?(?:text|blob))$/.test(field.dataType))
}

function addPart() {
  const available = eligible.value.find((field) => !parts.value.some((part) => part.column === field.name))
  if (available) parts.value.push({ id: ++nextPart, column: available.name, direction: 'asc', prefix: '' })
}

function changeKind() {
  parts.value = []
  addPart()
}

function move(from: number, to: number) {
  const [part] = parts.value.splice(from, 1)
  parts.value.splice(to, 0, part)
}

function open(mode: IndexEdit['action'], current = '') {
  action.value = mode
  original.value = current
  name.value = mode === 'rename' ? current : ''
  kind.value = 'index'
  changeKind()
  edit.value = undefined
  preview.value = undefined
  error.value = undefined
  dialog.value?.showModal()
  if (mode === 'drop') void review()
}

async function review() {
  if (props.busy || reviewing.value) return
  const proposed: IndexEdit = action.value === 'create'
    ? { action: 'create', name: name.value.trim(), kind: kind.value, parts: parts.value.map((part) => ({
      column: part.column, direction: ordered.value ? part.direction : null,
      prefix: ordered.value && prefixAllowed(part.column) && part.prefix !== '' ? part.prefix : null,
    })) }
    : action.value === 'rename' ? { action: 'rename', name: original.value, target: name.value.trim() } : { action: 'drop', name: original.value }
  reviewing.value = true
  error.value = undefined
  try {
    preview.value = await api.prepareIndex(props.sessionId, props.table, proposed)
    edit.value = proposed
  } catch (problem) {
    error.value = problem
  } finally {
    reviewing.value = false
  }
}

async function apply() {
  if (!edit.value || !preview.value || props.busy || applying.value) return
  applying.value = true
  error.value = undefined
  try {
    const outcome = await api.applyIndex(props.sessionId, props.table, edit.value, preview.value)
    emit('journal', outcome)
    if (outcome.issue) {
      error.value = outcome.issue
      return
    }
    dialog.value?.close()
    emit('refresh')
  } catch (problem) {
    error.value = problem
  } finally {
    applying.value = false
  }
}
defineExpose({ open })
</script>

<template>
  <dialog ref="dialog" class="modal" aria-labelledby="index-dialog-title" @cancel="(applying || reviewing) && $event.preventDefault()">
    <article class="modal-box connection-box review-box">
      <h2 id="index-dialog-title">{{ title }}</h2>
      <p class="review-context">{{ table.schema }} / {{ table.name }}</p>
      <p v-if="action === 'drop'" class="review-warning">{{ t('indexDropNotice') }}</p>
      <div v-if="error" class="result-notice error-text" role="alert"><CircleAlert :size="16" /> {{ translatedIssue(error) }}</div>
      <form class="index-form" @submit.prevent="preview ? apply() : review()">
        <pre v-if="preview" class="review-sql">{{ preview.sql }}</pre>
        <template v-else-if="action !== 'drop'">
          <div class="index-fields">
            <label class="field"><span>{{ t(action === 'create' ? 'indexName' : 'indexNewName') }}</span><input v-model="name" class="input" type="text" maxlength="64" required /></label>
            <label v-if="action === 'create'" class="field"><span>{{ t('indexKind') }}</span>
              <select v-model="kind" class="select select-sm" @change="changeKind"><option value="index">{{ t('indexRegular') }}</option><option value="unique">{{ t('indexUnique') }}</option><option value="fulltext">{{ t('indexFulltext') }}</option><option value="spatial">{{ t('indexSpatial') }}</option></select>
            </label>
          </div>
          <div v-if="action === 'create'" class="index-parts">
            <div v-for="(part, index) in parts" :key="part.id" class="index-part">
              <label class="field"><span>{{ t('indexColumn', { position: index + 1 }) }}</span>
                <select v-model="part.column" class="select select-sm" @change="part.prefix = ''" required>
                  <option v-for="field in eligible" :key="field.name" :value="field.name" :disabled="parts.some((item) => item !== part && item.column === field.name)">{{ field.name }}</option>
                </select>
              </label>
              <label v-if="ordered" class="field"><span>{{ t('direction') }}</span><select v-model="part.direction" class="select select-sm"><option value="asc">{{ t('indexAscending') }}</option><option value="desc">{{ t('indexDescending') }}</option></select></label>
              <label v-if="ordered && prefixAllowed(part.column)" class="field"><span>{{ t('prefixLength') }}</span><input v-model.number="part.prefix" class="input" type="number" min="1" max="65535" /></label>
              <div class="toolbar-group index-part-actions">
                <button type="button" class="icon-button" :title="t('indexMoveUp')" :aria-label="t('indexMoveUp')" :disabled="index === 0" @click="move(index, index - 1)"><ArrowUp :size="15" /></button>
                <button type="button" class="icon-button" :title="t('indexMoveDown')" :aria-label="t('indexMoveDown')" :disabled="index + 1 === parts.length" @click="move(index, index + 1)"><ArrowDown :size="15" /></button>
                <button type="button" class="icon-button" :title="t('indexRemoveColumn')" :aria-label="t('indexRemoveColumn')" :disabled="parts.length <= 1" @click="parts.splice(index, 1)"><Trash2 :size="15" /></button>
              </div>
            </div>
            <button type="button" class="btn btn-xs connect-button" :disabled="parts.length >= eligible.length || (kind === 'spatial' && parts.length > 0)" @click="addPart"><Plus :size="14" /> {{ t('indexAddColumn') }}</button>
          </div>
        </template>
        <div class="dialog-actions">
          <button type="button" class="btn btn-sm btn-ghost" :disabled="applying || reviewing" @click="dialog?.close()">{{ t('cancel') }}</button>
          <button v-if="preview && action !== 'drop'" type="button" class="btn btn-sm connect-button" :disabled="applying" @click="preview = undefined">{{ t('accountBack') }}</button>
          <button type="submit" class="btn btn-sm" :class="action === 'drop' && preview ? 'btn-error' : 'btn-primary'" :disabled="busy || applying || reviewing || (action === 'create' && !parts.length)">
            {{ t(applying ? 'indexApplying' : preview ? 'indexApply' : 'indexReview') }}
          </button>
        </div>
      </form>
    </article>
  </dialog>
</template>
