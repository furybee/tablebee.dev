<script setup lang="ts">
import { computed, ref, shallowRef } from 'vue'
import { Download } from '@lucide/vue'
import type { DatabaseEngine, ExportSource, PageInput, SqlMode, TableRef } from '../api'
import { t } from '../i18n'

const props = defineProps<{ engine: DatabaseEngine }>()
const emit = defineEmits<{ export: [source: ExportSource] }>()
const dialog = ref<HTMLDialogElement>()
const request = shallowRef<PageInput>()
const database = ref<string | null>(null)
const tables = shallowRef<TableRef[]>([])
const selected = ref<string[]>([])
const entire = ref(true)
const filtered = ref(true)
const format = ref<'csv' | 'sql'>('csv')
const mode = ref<SqlMode>('both')
const sqliteBackup = computed(() => !request.value && props.engine === 'sqlite' && entire.value)
const disabled = computed(() => !request.value && !entire.value && !selected.value.length)

function openTable(input: PageInput) {
  request.value = { ...input, columns: [...input.columns], filters: [...input.filters] }
  format.value = 'csv'
  mode.value = 'both'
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
    source = format.value === 'csv' ? { kind: 'table', request: selection } : { kind: 'sqlTable', request: selection, mode: mode.value }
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
    <div class="modal-box connection-box database-box">
      <header class="dialog-heading">
        <div class="connection-symbol"><Download :size="19" /></div>
        <h2 id="data-export-title">{{ t(request ? 'exportTable' : 'dumpDatabase') }}</h2>
      </header>
      <form class="database-form" @submit.prevent="submit">
        <label v-if="request" class="field"><span>{{ t('exportFormat') }}</span>
          <select v-model="format" class="select"><option value="csv">CSV</option><option value="sql">SQL</option></select>
        </label>
        <label v-if="request" class="field"><span>{{ t('exportRows') }}</span>
          <select v-model="filtered" class="select"><option :value="true">{{ t('filteredRows') }}</option><option :value="false">{{ t('allRows') }}</option></select>
        </label>
        <template v-else>
          <label class="field"><span>{{ t('exportScope') }}</span>
            <select v-model="entire" class="select"><option :value="true">{{ t('wholeDatabase') }}</option><option :value="false" :disabled="!tables.length">{{ t('selectedTables') }}</option></select>
          </label>
          <fieldset v-if="!entire" class="transfer-list" :aria-label="t('selectedTables')">
            <label v-for="table in tables" :key="key(table)" class="tls-option">
              <input v-model="selected" type="checkbox" class="checkbox checkbox-xs" :value="key(table)" />
              {{ table.schema }}.{{ table.name }}
            </label>
          </fieldset>
        </template>
        <label v-if="!sqliteBackup && (!request || format === 'sql')" class="field"><span>{{ t('exportContent') }}</span>
          <select v-model="mode" class="select">
            <option value="both">{{ t('structureAndData') }}</option><option value="structure">{{ t('structureOnly') }}</option><option value="data">{{ t('dataOnly') }}</option>
          </select>
        </label>
        <p v-if="sqliteBackup" class="muted">{{ t('sqliteSnapshot') }}</p>
        <p v-if="!request && engine === 'singlestore'" class="muted">{{ t('singlestoreDumpScope') }}</p>
        <div class="dialog-actions">
          <button type="button" class="btn btn-ghost btn-sm" @click="dialog?.close()">{{ t('cancel') }}</button>
          <button type="submit" class="btn btn-primary btn-sm" :disabled="disabled">{{ t('exportConfirm') }}</button>
        </div>
      </form>
    </div>
  </dialog>
</template>
