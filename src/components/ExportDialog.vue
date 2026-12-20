<script setup lang="ts">
import { computed, ref, shallowRef } from 'vue'
import { Database, Download, Table2 } from '@lucide/vue'
import type { DatabaseEngine, ExportSource, PageInput, SqlMode, TableRef } from '../api'
import { t } from '../i18n'

const props = defineProps<{ engine: DatabaseEngine }>()
const emit = defineEmits<{ export: [source: ExportSource] }>()
const dialog = ref<HTMLDialogElement>()
const request = shallowRef<PageInput>()
const tableView = ref(false)
const database = ref<string | null>(null)
const tables = shallowRef<TableRef[]>([])
const selected = ref<string[]>([])
const entire = ref(true)
const filtered = ref(true)
const formats = ['csv', 'json', 'sql'] as const
const format = ref<(typeof formats)[number]>('csv')
const mode = ref<SqlMode>('both')
const includeStructure = ref(true)
const includeData = ref(true)
const includeDrop = ref(false)
const scoped = computed(() => !!request.value && !!(request.value.filters.length || (format.value !== 'sql' && request.value.columns.length)))
const sqliteBackup = computed(() => !request.value && props.engine === 'sqlite' && entire.value)
const invalidDrop = computed(() => includeDrop.value && includeData.value && !includeStructure.value)
const disabled = computed(() => request.value
  ? format.value === 'sql' && (invalidDrop.value || !(includeStructure.value || includeData.value || includeDrop.value))
  : !entire.value && !selected.value.length,
)

function openTable(input: PageInput, isView = false) {
  request.value = { ...input, columns: [...input.columns], filters: [...input.filters] }
  tableView.value = isView
  format.value = 'csv'
  includeStructure.value = true
  includeData.value = !isView
  includeDrop.value = false
  filtered.value = true
  dialog.value?.showModal()
}

function openDump(name: string | null, available: TableRef[]) {
  request.value = undefined
  database.value = name
  tables.value = available
  selected.value = []
  entire.value = true
  mode.value = 'both'
  dialog.value?.showModal()
}

function key(table: TableRef) { return JSON.stringify([table.schema, table.name]) }

function submit() {
  if (disabled.value) return
  let source: ExportSource
  if (request.value) {
    const selection = { ...request.value, page: 0, filters: filtered.value ? request.value.filters : [], columns: filtered.value ? request.value.columns : [] }
    if (format.value === 'sql') {
      const mode = includeStructure.value ? (includeData.value ? 'both' : 'structure') : includeData.value ? 'data' : null
      source = { kind: 'sqlTable', request: selection, mode, dropExisting: includeDrop.value }
    } else {
      source = { kind: format.value === 'csv' ? 'table' : 'jsonTable', request: selection }
    }
  } else {
    source = { kind: 'dump', database: database.value, tables: entire.value ? [] : tables.value.filter((table) => selected.value.includes(key(table))), mode: sqliteBackup.value ? 'both' : mode.value }
  }
  dialog.value?.close()
  emit('export', source)
}

defineExpose({ openTable, openDump })
</script>

<template>
  <dialog ref="dialog" class="modal" aria-labelledby="data-export-title">
    <div class="modal-box connection-box database-box" :class="{ 'table-export-box': request }">
      <header class="dialog-heading">
        <div class="connection-symbol"><Download :size="19" /></div>
        <h2 id="data-export-title">{{ t(request ? 'exportTable' : 'dumpDatabase') }}</h2>
      </header>
      <form class="database-form" @submit.prevent="submit">
        <div v-if="request" class="table-export-layout">
          <div class="table-export-target"><Table2 :size="17" /><div>
            <span>{{ request.table.schema }}</span>
            <strong>{{ request.table.name }}</strong>
          </div></div>
          <div class="table-export-options">
            <fieldset class="export-formats" :aria-label="t('exportFormat')">
              <label v-for="option in formats" :key="option">
                <input v-model="format" class="sr-only" type="radio" name="table-export-format" :value="option" /><span>{{ option.toUpperCase() }}</span>
              </label>
            </fieldset>
            <fieldset v-if="format === 'sql'" class="export-contents" :aria-label="t('exportContent')">
              <label class="tls-option"><input v-model="includeStructure" type="checkbox" class="checkbox checkbox-sm" /> {{ t('structure') }}</label>
              <label class="tls-option"><input v-model="includeData" type="checkbox" class="checkbox checkbox-sm" :disabled="tableView" /> {{ t('data') }}</label>
              <label class="tls-option"><input v-model="includeDrop" type="checkbox" class="checkbox checkbox-sm" /> {{ t('exportDrop') }}</label>
            </fieldset>
            <p v-if="format === 'sql' && includeDrop" class="review-warning" role="status">{{ t(invalidDrop ? 'exportDropDataInvalid' : includeStructure ? 'exportDropWarning' : 'exportDropOnlyWarning') }}</p>
            <label v-if="scoped && (format !== 'sql' || includeData)" class="field"><span>{{ t('exportRows') }}</span>
              <select v-model="filtered" class="select"><option :value="true">{{ t('filteredRows') }}</option><option :value="false">{{ t('allRows') }}</option></select>
            </label>
          </div>
        </div>
        <template v-else>
          <p v-if="database" class="transfer-target"><Database :size="14" />{{ database }}</p>
          <label class="field"><span>{{ t('exportScope') }}</span>
            <select v-model="entire" class="select"><option :value="true">{{ t('wholeDatabase') }}</option><option :value="false" :disabled="!tables.length">{{ t('selectedTables') }}</option></select>
          </label>
          <fieldset v-if="!entire" class="transfer-list" :aria-label="t('selectedTables')">
            <label v-for="table in tables" :key="key(table)" class="tls-option">
              <input v-model="selected" type="checkbox" class="checkbox checkbox-xs" :value="key(table)" />
              {{ table.schema }}.{{ table.name }}
            </label>
          </fieldset>
          <label v-if="!sqliteBackup" class="field"><span>{{ t('exportContent') }}</span>
            <select v-model="mode" class="select">
              <option value="both">{{ t('structureAndData') }}</option><option value="structure">{{ t('structureOnly') }}</option><option value="data">{{ t('dataOnly') }}</option>
            </select>
          </label>
          <p v-if="sqliteBackup" class="muted">{{ t('sqliteSnapshot') }}</p>
          <p v-if="engine === 'singlestore'" class="muted">{{ t('singlestoreDumpScope') }}</p>
        </template>
        <div class="dialog-actions">
          <button type="button" class="btn btn-ghost btn-sm" @click="dialog?.close()">{{ t('cancel') }}</button>
          <button type="submit" class="btn btn-primary btn-sm" :disabled="disabled">{{ t('exportConfirm') }}</button>
        </div>
      </form>
    </div>
  </dialog>
</template>
