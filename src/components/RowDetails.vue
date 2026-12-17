<script setup lang="ts">
import { computed, ref } from 'vue'
import { Maximize2, Search, X } from '@lucide/vue'
import type { Column, Row } from '../api'
import { number, t } from '../i18n'
import { matchesName } from '../profiles'

export interface SelectedRow { columns: Column[]; values: Row; number: number; column: number }

const props = defineProps<{ row?: SelectedRow }>()
const emit = defineEmits<{ close: []; inspect: [column: number] }>()
const search = ref('')
const fields = computed(() => {
  const row = props.row
  if (!row) return []
  return row.columns.map((column, index) => ({ column, index, value: row.values[index] }))
    .filter(({ column }) => matchesName(column.name, search.value))
})
</script>

<template>
  <aside id="row-details-panel" class="row-details" :aria-label="t('rowDetails')">
    <header class="section-bar">
      <h2>{{ t('details') }}</h2>
      <span v-if="row" class="row-details-number">{{ t('rowNumber', { number: number.format(row.number) }) }}</span>
      <button type="button" class="icon-button" :title="t('close')" :aria-label="t('close')" @click="emit('close')"><X :size="15" /></button>
    </header>
    <div v-if="row" class="row-details-search">
      <label class="search-field">
        <Search :size="14" />
        <input v-model="search" type="search" :placeholder="t('filterRowFields')" :aria-label="t('filterRowFields')" />
      </label>
    </div>
    <p v-if="!row" class="sidebar-note">{{ t('selectRowForDetails') }}</p>
    <p v-else-if="!fields.length" class="sidebar-note">{{ t('noMatches') }}</p>
    <dl v-else class="row-details-fields">
      <div v-for="{ column, index, value } in fields" :key="index" class="row-details-field" :class="{ 'row-details-active': row?.column === index }">
        <dt><span :title="column.name">{{ column.name }}</span><small :title="column.kind">{{ column.kind }}</small></dt>
        <dd>
          <code :class="{ 'null-cell': value === null, 'row-details-empty': value === '' }">{{ value === null ? 'NULL' : value === '' ? t('emptyString') : value }}</code>
          <button type="button" class="icon-button" :title="t('showCell')" :aria-label="t('inspectRowField', { name: column.name })" @click="emit('inspect', index)"><Maximize2 :size="13" /></button>
        </dd>
      </div>
    </dl>
  </aside>
</template>
