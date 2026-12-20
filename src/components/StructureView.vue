<script setup lang="ts">
import { computed, ref } from 'vue'
import { ArrowRight, Columns3, Copy, GitFork, Link2, ListTree, Pencil, Plus, Search, Table2, Trash2 } from '@lucide/vue'
import type { IndexField, DdlOutcome, Structure, TableRef } from '../api'
import { number, t } from '../i18n'
import { matchesName } from '../profiles'
import IndexDialog from './IndexDialog.vue'
import SchemaDialog from './SchemaDialog.vue'

const props = defineProps<{ structure: Structure; table: TableRef; sessionId: number; busy: boolean; schemaEditable?: boolean }>()
const emit = defineEmits<{ refresh: []; journal: [outcome: DdlOutcome]; openTable: [table: TableRef] }>()
const view = defineModel<'columns' | 'indexes' | 'foreignKeys' | 'definition' | 'diagram'>({ required: true })
const applying = defineModel<boolean>('applying', { required: true })
const dialog = ref<InstanceType<typeof IndexDialog>>()
const schemaDialog = ref<InstanceType<typeof SchemaDialog>>()
const isTable = computed(() => props.schemaEditable && props.structure.kind === 'BASE TABLE')
const search = ref('')
const copied = ref(false)
const filtered = computed(() => props.structure.fields.filter((field) => matchesName(field.name, search.value)))
const relations = computed(() => {
  const grouped = new Map<string, NonNullable<Structure['foreignKeys']>>()
  for (const key of props.structure.foreignKeys ?? []) {
    const parts = grouped.get(key.name) ?? []
    parts.push(key)
    grouped.set(key.name, parts)
  }
  return grouped
})
const relatedTables = computed(() => {
  const targets = new Map<string, NonNullable<Structure['foreignKeys']>>()
  for (const key of props.structure.foreignKeys ?? []) {
    const target = JSON.stringify([key.referencedSchema, key.referencedTable])
    const parts = targets.get(target) ?? []
    parts.push(key)
    targets.set(target, parts)
  }
  return [...targets.values()]
})
const indexes = computed(() => {
  const grouped = new Map<string, IndexField[]>()
  for (const index of props.structure.indexes) {
    const parts = grouped.get(index.name) ?? []
    parts.push(index)
    grouped.set(index.name, parts)
  }
  return grouped
})

async function copy() {
  try {
    await navigator.clipboard.writeText(props.structure.ddl)
    copied.value = true
  } catch {
    // The definition is selectable when the platform does not grant clipboard access.
  }
}
</script>

<template>
  <div class="structure-view">
    <div class="catalog-toolbar">
      <div class="view-switch" role="group" :aria-label="t('structure')">
        <button type="button" :aria-pressed="view === 'columns'" @click="view = 'columns'"><Columns3 :size="14" /> {{ t('columns') }}</button>
        <button type="button" :aria-pressed="view === 'indexes'" @click="view = 'indexes'"><ListTree :size="14" /> {{ t('indexes') }}</button>
        <button type="button" :aria-pressed="view === 'foreignKeys'" @click="view = 'foreignKeys'"><Link2 :size="14" /> {{ t('foreignKeys') }}</button>
        <button type="button" :aria-pressed="view === 'diagram'" :title="t('tableDiagram')" @click="view = 'diagram'"><GitFork :size="14" /> {{ t('tableDiagram') }}</button>
      </div>
      <div v-if="view === 'columns'" class="toolbar-group">
        <label class="search-field structure-search"><Search :size="14" /><input v-model="search" type="search" :placeholder="t('structureFilter')" :aria-label="t('structureFilter')" /></label>
        <button v-if="isTable" class="btn btn-xs btn-primary" :disabled="busy || applying" @click="schemaDialog?.open('addColumn')"><Plus :size="14" /> {{ t('addColumn') }}</button>
      </div>
      <button v-else-if="view === 'foreignKeys' && isTable" class="btn btn-xs btn-primary" :disabled="busy || applying" @click="schemaDialog?.open('addForeignKey')"><Plus :size="14" /> {{ t('addForeignKey') }}</button>
      <button v-else-if="schemaEditable && view === 'indexes' && structure.kind === 'BASE TABLE'" class="btn btn-xs btn-primary" :disabled="busy || applying" @click="dialog?.open('create')"><Plus :size="14" /> {{ t('indexCreate') }}</button>
      <button v-else-if="view === 'definition' && structure.ddl" class="btn btn-xs connect-button" @click="copy"><Copy :size="13" /> {{ t(copied ? 'copied' : 'copySql') }}</button>
    </div>
    <div v-if="view === 'columns'" class="structure-scroll">
      <table class="metadata-table">
        <thead><tr><th>{{ t('position') }}</th><th>{{ t('name') }}</th><th>{{ t('type') }}</th><th v-if="isTable"><span class="sr-only">{{ t('structure') }}</span></th><th>{{ t('nullable') }}</th><th>{{ t('defaultValue') }}</th><th>{{ t('attributes') }}</th><th>{{ t('charset') }}</th><th>{{ t('collation') }}</th><th>{{ t('comment') }}</th></tr></thead>
        <tbody>
          <tr v-for="field in filtered" :key="field.name">
            <td>{{ number.format(field.ordinal) }}</td><th scope="row">{{ field.name }}</th><td><code>{{ field.kind }}</code></td>
            <td v-if="isTable">
              <div class="toolbar-group index-row-actions">
                <button class="icon-button" :title="t('editSchemaColumn')" :aria-label="`${t('editSchemaColumn')} · ${field.name}`" :disabled="busy || applying || field.generated" @click="schemaDialog?.open('modifyColumn', field)"><Pencil :size="14" /></button>
                <button class="icon-button" :title="t('dropSchemaColumn')" :aria-label="`${t('dropSchemaColumn')} · ${field.name}`" :disabled="busy || applying" @click="schemaDialog?.open('dropColumn', field)"><Trash2 :size="14" /></button>
              </div>
            </td>
            <td>{{ t(field.nullable ? 'yes' : 'no') }}</td><td>{{ field.defaultValue ?? '—' }}</td><td>{{ field.extra || '—' }}</td>
            <td>{{ field.charset ?? '—' }}</td><td>{{ field.collation ?? '—' }}</td><td>{{ field.comment || '—' }}</td>
          </tr>
        </tbody>
      </table>
      <p v-if="!filtered.length" class="grid-empty">{{ t(search ? 'noMatches' : 'noColumns') }}</p>
    </div>
    <div v-else-if="view === 'foreignKeys'" class="structure-scroll">
      <table class="metadata-table">
        <thead><tr><th>{{ t('name') }}</th><th>{{ t('columns') }}</th><th>{{ t('targetTable') }}</th><th>{{ t('targetColumn') }}</th><th>{{ t('onDelete') }}</th><th>{{ t('onUpdate') }}</th><th v-if="isTable"><span class="sr-only">{{ t('structure') }}</span></th></tr></thead>
        <tbody><tr v-for="[name, parts] in relations" :key="name">
          <th scope="row">{{ name }}</th>
          <td><code>{{ parts.map((part) => part.column).join(', ') }}</code></td>
          <td><button class="btn btn-xs btn-ghost" @click="emit('openTable', { schema: parts[0].referencedSchema, name: parts[0].referencedTable })">{{ parts[0].referencedSchema }}.{{ parts[0].referencedTable }}</button></td>
          <td><code>{{ parts.map((part) => part.referencedColumn).join(', ') }}</code></td>
          <td>{{ parts[0].onDelete }}</td><td>{{ parts[0].onUpdate }}</td>
          <td v-if="isTable"><button class="icon-button" :title="t('dropForeignKey')" :aria-label="`${t('dropForeignKey')} · ${name}`" :disabled="busy || applying" @click="schemaDialog?.open('dropForeignKey', parts[0])"><Trash2 :size="14" /></button></td>
        </tr></tbody>
      </table>
      <p v-if="!relations.size" class="grid-empty">{{ t('noMatches') }}</p>
    </div>
    <div v-else-if="view === 'indexes'" class="structure-scroll">
      <table class="metadata-table">
        <thead><tr><th>{{ t('name') }}</th><th>{{ t('columns') }}</th><th>{{ t('unique') }}</th><th>{{ t('type') }}</th><th v-if="schemaEditable && structure.kind === 'BASE TABLE'"><span class="sr-only">{{ t('structure') }}</span></th></tr></thead>
        <tbody><tr v-for="[name, parts] in indexes" :key="name">
          <th scope="row">{{ name }}</th>
          <td><span v-for="(part, index) in parts" :key="part.sequence" class="index-column"><template v-if="index">, </template><code>{{ part.column ?? '—' }}<template v-if="part.prefix">({{ part.prefix }})</template></code><small v-if="part.direction === 'D'"> DESC</small></span></td>
          <td>{{ t(parts[0].unique ? 'yes' : 'no') }}</td><td>{{ parts[0].kind }}</td>
          <td v-if="schemaEditable && structure.kind === 'BASE TABLE'">
            <div v-if="schemaEditable && name !== 'PRIMARY'" class="toolbar-group index-row-actions">
              <button type="button" class="icon-button" :title="t('indexRename')" :aria-label="`${t('indexRename')} · ${name}`" :disabled="busy || applying" @click="dialog?.open('rename', name)"><Pencil :size="14" /></button>
              <button type="button" class="icon-button" :title="t('indexDrop')" :aria-label="`${t('indexDrop')} · ${name}`" :disabled="busy || applying" @click="dialog?.open('drop', name)"><Trash2 :size="14" /></button>
            </div>
          </td>
        </tr></tbody>
      </table>
      <p v-if="!structure.indexes.length" class="grid-empty">{{ t('noIndexes') }}</p>
    </div>
    <div v-else-if="view === 'diagram'" class="structure-scroll relation-diagram">
      <article class="relation-card relation-source">
        <h3><Table2 :size="16" /><span>{{ table.schema }}.{{ table.name }}</span></h3>
        <ul><li v-for="field in structure.fields" :key="field.name">
          <span>{{ field.name }}</span><small>{{ field.kind }}</small>
        </li></ul>
      </article>
      <div class="relation-targets">
        <p v-if="!relatedTables.length" class="muted">{{ t('foreignKeys') }} · {{ t('noMatches') }}</p>
        <article v-for="parts in relatedTables" :key="JSON.stringify([parts[0].referencedSchema, parts[0].referencedTable])" class="relation-card">
          <h3><button type="button" class="btn btn-ghost btn-xs" @click="emit('openTable', { schema: parts[0].referencedSchema, name: parts[0].referencedTable })"><Table2 :size="15" /><span>{{ parts[0].referencedSchema }}.{{ parts[0].referencedTable }}</span></button></h3>
          <ul><li v-for="part in parts" :key="JSON.stringify([part.name, part.position])" :title="part.name">
            <code>{{ part.column }}</code><ArrowRight :size="13" /><code>{{ part.referencedColumn }}</code>
          </li></ul>
        </article>
      </div>
    </div>
    <div v-else class="structure-scroll">
      <pre v-if="structure.ddl" class="definition-code">{{ structure.ddl }}</pre>
      <p v-else class="grid-empty">{{ t('definitionUnavailable') }}</p>
    </div>
    <IndexDialog ref="dialog" v-model:applying="applying" :table="table" :session-id="sessionId" :fields="structure.fields" :busy="busy" @refresh="emit('refresh')" @journal="emit('journal', $event)" />
    <SchemaDialog ref="schemaDialog" v-model:applying="applying" :table="table" :schema="table.schema" :session-id="sessionId" :fields="structure.fields" :busy="busy" @refresh="emit('refresh')" @journal="emit('journal', $event)" />
  </div>
</template>
