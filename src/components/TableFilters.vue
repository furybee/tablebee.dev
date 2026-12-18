<script setup lang="ts">
import { computed } from 'vue'
import { Plus, X } from '@lucide/vue'
import type { Field, Operator } from '../api'
import { t, type Message } from '../i18n'
import type { FilterDraft } from '../table-state'

const props = defineProps<{ fields: Field[]; sqlite?: boolean }>()
const filters = defineModel<FilterDraft[]>({ required: true })
const emit = defineEmits<{ apply: [] }>()
const operators: [Operator, Message][] = [
  ['eq', 'opEq'], ['ne', 'opNe'], ['gt', 'opGt'], ['ge', 'opGe'], ['lt', 'opLt'], ['le', 'opLe'],
  ['isNull', 'opIsNull'], ['notNull', 'opNotNull'], ['like', 'opLike'], ['notLike', 'opNotLike'],
  ['contains', 'opContains'], ['notContains', 'opNotContains'], ['in', 'opIn'], ['notIn', 'opNotIn'],
  ['between', 'opBetween'], ['notBetween', 'opNotBetween'], ['is', 'opIs'], ['isNot', 'opIsNot'],
  ['regexp', 'opRegexp'], ['notRegexp', 'opNotRegexp'],
]

const availableOperators = computed(() => props.sqlite
  ? operators.filter(([operator]) => operator !== 'regexp' && operator !== 'notRegexp')
  : operators)

function remove(index: number) {
  filters.value.splice(index, 1)
  emit('apply')
}
</script>

<template>
  <form class="table-filters" :aria-label="t('filters')" @submit.prevent="emit('apply')">
    <div v-for="(filter, index) in filters" :key="filter.id" class="filter-row">
      <input v-model="filter.enabled" type="checkbox" class="checkbox checkbox-xs checkbox-primary" :aria-label="t('enableFilter')" />
      <select v-model="filter.column" class="select select-xs filter-select" :aria-label="t('column')">
        <option v-for="field in fields" :key="field.name" :value="field.name">{{ field.name }}</option>
      </select>
      <select v-model="filter.operator" class="select select-xs filter-operator" :aria-label="t('filterOperator')">
        <option v-for="[operator, label] in availableOperators" :key="operator" :value="operator">{{ t(label) }}</option>
      </select>
      <template v-if="filter.operator !== 'isNull' && filter.operator !== 'notNull'">
        <input v-model="filter.value" class="input input-xs filter-value" :aria-label="t('filterValue')" :placeholder="t(filter.operator === 'in' || filter.operator === 'notIn' ? 'filterValues' : 'filterValue')" />
        <input v-if="filter.operator === 'between' || filter.operator === 'notBetween'" v-model="filter.second" class="input input-xs filter-value" :aria-label="t('filterSecondValue')" :placeholder="t('filterSecondValue')" />
      </template>
      <button type="button" class="icon-button" :title="t('removeFilter')" :aria-label="t('removeFilter')" @click="remove(index)"><X :size="14" /></button>
    </div>
    <div class="filter-actions">
      <button v-if="fields.length" type="button" class="btn btn-xs connect-button" @click="filters.push({ id: Math.max(0, ...filters.map((filter) => filter.id)) + 1, column: fields[0].name, enabled: true, operator: 'eq', value: '', second: '' })"><Plus :size="13" /> {{ t('addFilter') }}</button>
    </div>
  </form>
</template>
