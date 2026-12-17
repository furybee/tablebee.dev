<script setup lang="ts">
import { computed, ref, shallowRef, useId } from 'vue'
import { CircleAlert, Plus, Trash2 } from '@lucide/vue'
import { api, type ColumnInput, type Field, type ForeignKey, type IndexOutcome, type IndexPreview, type ReferenceAction, type SchemaEdit, type TableRef } from '../api'
import { t, translatedIssue, type Message } from '../i18n'

const props = defineProps<{ sessionId: number; schema: string; table?: TableRef; fields?: Field[]; busy: boolean }>()
const emit = defineEmits<{ refresh: [table: TableRef]; journal: [outcome: IndexOutcome] }>()
const running = defineModel<boolean>('applying', { required: true })
const dialog = ref<HTMLDialogElement>()
const titleId = useId()
const typeList = useId()
const columnList = useId()
const mode = ref<SchemaEdit['action']>('createTable')
const tableName = ref('')
const original = ref('')
const name = ref('')
const columns = ref<(ColumnInput & { id: number; primary: boolean })[]>([])
let serial = 0
const targetSchema = ref('')
const targetName = ref('')
const targetFields = ref<string[]>([])
const pairs = ref<{ id: number; local: string; foreign: string }[]>([])
const onDelete = ref<ReferenceAction>('restrict')
const onUpdate = ref<ReferenceAction>('restrict')
const prepared = shallowRef<{ table: TableRef; edit: SchemaEdit; preview: IndexPreview }>()
const reviewing = ref(false)
const error = shallowRef<unknown>()

const modeTitles: Record<SchemaEdit['action'], Message> = {
  createTable: 'createTable', addColumn: 'addColumn', modifyColumn: 'editSchemaColumn',
  dropColumn: 'dropSchemaColumn', addForeignKey: 'addForeignKey', dropForeignKey: 'dropForeignKey',
}
const title = computed(() => t(modeTitles[mode.value]))
const destructive = computed(() => mode.value === 'dropColumn' || mode.value === 'dropForeignKey')
const target = computed<TableRef>(() => props.table ?? { schema: props.schema, name: tableName.value.trim() })
const commonTypes = ['BIGINT', 'INT', 'VARCHAR(255)', 'TEXT', 'DECIMAL(12,2)', 'BOOLEAN', 'DATE', 'DATETIME', 'TIMESTAMP', 'JSON', 'BLOB']
const rules: [ReferenceAction, string][] = [['restrict', 'RESTRICT'], ['cascade', 'CASCADE'], ['setNull', 'SET NULL'], ['noAction', 'NO ACTION']]

function addColumn(field?: Field, first = false) {
  const expression = /^CURRENT_TIMESTAMP(?:\(\d*\))?$/i.test(field?.defaultValue ?? '')
  columns.value.push({
    id: ++serial, primary: first, name: field?.name ?? (first ? 'id' : ''),
    dataType: field?.kind.toUpperCase() ?? (first ? 'BIGINT' : 'VARCHAR(255)'), nullable: field?.nullable ?? !first,
    default: field?.defaultValue != null
      ? (expression && field.extra.includes('DEFAULT_GENERATED') ? { kind: 'currentTimestamp' } : { kind: 'literal', value: field.defaultValue })
      : { kind: 'none' },
    autoIncrement: field?.extra.includes('auto_increment') ?? first, comment: field?.comment ?? '',
  })
}

function addPair() {
  const local = props.fields?.find((field) => !pairs.value.some((pair) => pair.local === field.name))
  if (local) pairs.value.push({ id: ++serial, local: local.name, foreign: '' })
}

function open(action: SchemaEdit['action'], selected?: Field | ForeignKey) {
  mode.value = action
  original.value = selected?.name ?? ''
  tableName.value = ''
  name.value = ''
  targetSchema.value = props.schema
  targetName.value = ''
  targetFields.value = []
  pairs.value = []
  columns.value = []
  onDelete.value = onUpdate.value = 'restrict'
  prepared.value = undefined
  error.value = undefined
  if (action === 'createTable') addColumn(undefined, true)
  if (action === 'addColumn' || action === 'modifyColumn') addColumn(selected && 'kind' in selected ? selected : undefined)
  if (action === 'addForeignKey') addPair()
  dialog.value?.showModal()
  if (destructive.value) void review()
}

async function fetchTargetFields() {
  const table = { schema: targetSchema.value.trim(), name: targetName.value.trim() }
  targetFields.value = []
  if (!table.schema || !table.name) return
  try {
    const result = await api.browserColumns(props.sessionId, table)
    if (targetSchema.value.trim() === table.schema && targetName.value.trim() === table.name) targetFields.value = result.map(({ name }) => name)
  } catch { /* The review validates the referenced table. */ }
}

function cleanColumn(column: typeof columns.value[number]): ColumnInput {
  const { name, dataType, nullable, default: defaultValue, autoIncrement, comment } = column
  return { name: name.trim(), dataType, nullable, default: { ...defaultValue }, autoIncrement, comment }
}

async function review() {
  if (props.busy || reviewing.value) return
  const table = target.value
  let edit: SchemaEdit
  switch (mode.value) {
    case 'createTable':
      edit = { action: 'createTable', columns: columns.value.map(cleanColumn), primary: columns.value.filter((column) => column.primary).map((column) => column.name.trim()) }
      break
    case 'addColumn': edit = { action: 'addColumn', column: cleanColumn(columns.value[0]) }; break
    case 'modifyColumn': edit = { action: 'modifyColumn', original: original.value, column: cleanColumn(columns.value[0]) }; break
    case 'dropColumn': edit = { action: 'dropColumn', name: original.value }; break
    case 'dropForeignKey': edit = { action: 'dropForeignKey', name: original.value }; break
    case 'addForeignKey':
      edit = { action: 'addForeignKey', name: name.value.trim(), columns: pairs.value.map((part) => part.local),
        referencedTable: { schema: targetSchema.value.trim(), name: targetName.value.trim() }, referencedColumns: pairs.value.map((part) => part.foreign.trim()),
        onDelete: onDelete.value, onUpdate: onUpdate.value }
      break
  }
  reviewing.value = true
  error.value = undefined
  try {
    prepared.value = { table, edit, preview: await api.prepareSchema(props.sessionId, table, edit) }
  } catch (problem) {
    error.value = problem
  } finally {
    reviewing.value = false
  }
}

async function apply() {
  const pending = prepared.value
  if (!pending || props.busy || running.value) return
  running.value = true
  error.value = undefined
  try {
    const outcome = await api.applySchema(props.sessionId, pending.table, pending.edit, pending.preview)
    emit('journal', outcome)
    if (outcome.issue) {
      error.value = outcome.issue
      return
    }
    dialog.value?.close()
    emit('refresh', pending.table)
  } catch (problem) {
    error.value = problem
  } finally {
    running.value = false
  }
}
defineExpose({ open })
</script>

<template>
  <dialog ref="dialog" class="modal" :aria-labelledby="titleId" @cancel="(running || reviewing) && $event.preventDefault()">
    <article class="modal-box connection-box review-box schema-dialog">
      <h2 :id="titleId">{{ title }}</h2>
      <p class="review-context">{{ target.schema }}<template v-if="target.name"> / {{ target.name }}</template></p>
      <p v-if="destructive" class="review-warning">{{ t('schemaDropNotice') }}</p>
      <div v-if="error" class="result-notice error-text" role="alert"><CircleAlert :size="16" /> {{ translatedIssue(error) }}</div>
      <form class="index-form" @submit.prevent="prepared ? apply() : review()">
        <pre v-if="prepared" class="review-sql">{{ prepared.preview.sql }}</pre>
        <template v-else-if="columns.length">
          <label v-if="mode === 'createTable'" class="field"><span>{{ t('tableName') }}</span><input v-model="tableName" class="input" type="text" maxlength="64" required /></label>
          <datalist :id="typeList"><option v-for="type in commonTypes" :key="type" :value="type" /></datalist>
          <div v-for="(column, index) in columns" :key="column.id" class="schema-column">
            <label class="field"><span>{{ t('column') }}</span><input v-model="column.name" type="text" class="input" maxlength="64" required /></label>
            <label class="field"><span>{{ t('type') }}</span><input v-model="column.dataType" type="text" class="input" :list="typeList" required /></label>
            <label class="field"><span>{{ t('defaultValue') }}</span><select :value="column.default.kind" class="select select-sm" @change="column.default = ($event.target as HTMLSelectElement).value === 'literal' ? { kind: 'literal', value: '' } : { kind: ($event.target as HTMLSelectElement).value as 'none' | 'null' | 'currentTimestamp' }">
              <option value="none">{{ t('columnDefaultNone') }}</option><option value="null">NULL</option>
              <option value="literal">{{ t('columnDefaultLiteral') }}</option><option value="currentTimestamp">{{ t('columnDefaultCurrent') }}</option>
            </select></label>
            <label v-if="column.default.kind === 'literal'" class="field"><span>{{ t('editValue') }}</span><input v-model="column.default.value" type="text" class="input" /></label>
            <label class="field"><span>{{ t('comment') }}</span><input v-model="column.comment" type="text" class="input" maxlength="1024" /></label>
            <div class="toolbar-group schema-column-options">
              <label class="tls-option"><input v-model="column.nullable" type="checkbox" class="checkbox checkbox-xs checkbox-primary" :disabled="column.primary" /> {{ t('nullable') }}</label>
              <label v-if="mode === 'createTable'" class="tls-option"><input v-model="column.primary" type="checkbox" class="checkbox checkbox-xs checkbox-primary" @change="column.primary && (column.nullable = false)" /> {{ t('primaryColumn') }}</label>
              <label class="tls-option"><input v-model="column.autoIncrement" type="checkbox" class="checkbox checkbox-xs checkbox-primary" /> AUTO_INCREMENT</label>
              <button v-if="columns.length > 1" type="button" class="icon-button" :title="t('dropSchemaColumn')" :aria-label="t('dropSchemaColumn')" @click="columns.splice(index, 1)"><Trash2 :size="15" /></button>
            </div>
          </div>
          <button v-if="mode === 'createTable'" class="btn btn-xs connect-button schema-add" type="button" @click="addColumn()"><Plus :size="14" /> {{ t('addColumn') }}</button>
        </template>
        <template v-else-if="mode === 'addForeignKey'">
          <div class="index-fields">
            <label class="field"><span>{{ t('name') }}</span><input v-model="name" class="input" type="text" maxlength="64" required /></label>
            <label class="field"><span>{{ t('databaseName') }}</span><input v-model="targetSchema" class="input" type="text" required @blur="fetchTargetFields" /></label>
            <label class="field"><span>{{ t('targetTable') }}</span><input v-model="targetName" class="input" type="text" required @blur="fetchTargetFields" /></label>
          </div>
          <datalist :id="columnList"><option v-for="field in targetFields" :key="field" :value="field" /></datalist>
          <div v-for="(pair, index) in pairs" :key="pair.id" class="index-part">
            <label class="field"><span>{{ t('localColumn') }}</span><select v-model="pair.local" class="select select-sm"><option v-for="field in fields" :key="field.name" :value="field.name">{{ field.name }}</option></select></label>
            <label class="field"><span>{{ t('targetColumn') }}</span><input v-model="pair.foreign" class="input" type="text" :list="columnList" required /></label>
            <button type="button" class="icon-button" :disabled="pairs.length <= 1" :title="t('indexRemoveColumn')" :aria-label="t('indexRemoveColumn')" @click="pairs.splice(index, 1)"><Trash2 :size="15" /></button>
          </div>
          <button type="button" class="btn btn-xs connect-button schema-add" :disabled="pairs.length >= (fields?.length ?? 0)" @click="addPair"><Plus :size="14" /> {{ t('addKeyColumn') }}</button>
          <div class="index-fields">
            <label class="field"><span>{{ t('onDelete') }}</span><select v-model="onDelete" class="select select-sm"><option v-for="[value, label] in rules" :key="value" :value="value">{{ label }}</option></select></label>
            <label class="field"><span>{{ t('onUpdate') }}</span><select v-model="onUpdate" class="select select-sm"><option v-for="[value, label] in rules" :key="value" :value="value">{{ label }}</option></select></label>
          </div>
        </template>
        <div class="dialog-actions">
          <button type="button" class="btn btn-sm btn-ghost" :disabled="running || reviewing" @click="dialog?.close()">{{ t('cancel') }}</button>
          <button v-if="prepared && !destructive" type="button" class="btn btn-sm connect-button" :disabled="running" @click="prepared = undefined">{{ t('accountBack') }}</button>
          <button type="submit" class="btn btn-sm" :class="prepared && destructive ? 'btn-error' : 'btn-primary'" :disabled="busy || running || reviewing">{{ t(prepared ? 'indexApply' : 'schemaReview') }}</button>
        </div>
      </form>
    </article>
  </dialog>
</template>
