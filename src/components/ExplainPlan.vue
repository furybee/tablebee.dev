<script setup lang="ts">
import { computed, ref } from 'vue'
import { t } from '../i18n'
interface Lookup { table: string; access: string; key: string; rows: string }
const props = defineProps<{ current: unknown; previous?: unknown }>()
const dialog = ref<HTMLDialogElement>()
const jsonVisible = ref(false)

function lookups(node: unknown): Lookup[] {
  if (!node || typeof node !== 'object') return []
  if (Array.isArray(node)) return node.flatMap(lookups)
  const value = node as Record<string, unknown>
  const own = typeof value.table_name === 'string' ? [{
    table: value.table_name, access: String(value.access_type ?? '—'), key: String(value.key ?? '—'), rows: String(value.rows_examined_per_scan ?? '—'),
  }] : []
  return [...own, ...Object.values(value).flatMap(lookups)]
}
const views = computed(() => [
  ...(props.previous ? [{ name: 'explainPrevious' as const, rows: lookups(props.previous) }] : []),
  { name: 'explainCurrent' as const, rows: lookups(props.current) },
])
function open() { jsonVisible.value = false; dialog.value?.showModal() }
defineExpose({ open })
</script>
<template>
  <dialog ref="dialog" class="modal" aria-labelledby="plan-title">
    <article class="modal-box connection-box review-box explain-dialog">
      <h2 id="plan-title">{{ t(previous ? 'explainCompare' : 'explainPlan') }}</h2>
      <div class="plan-comparison">
        <section v-for="view in views" :key="view.name">
          <h3>{{ t(view.name) }}</h3>
          <table class="metadata-table"><thead><tr><th>{{ t('tableName') }}</th><th>{{ t('planAccess') }}</th><th>{{ t('planIndex') }}</th><th>{{ t('planRows') }}</th></tr></thead>
            <tbody><tr v-for="(row, index) in view.rows" :key="index"><th scope="row">{{ row.table }}</th><td>{{ row.access }}</td><td><code>{{ row.key }}</code></td><td>{{ row.rows }}</td></tr></tbody>
          </table>
        </section>
      </div>
      <pre v-if="jsonVisible || !views.at(-1)?.rows.length" class="review-sql">{{ JSON.stringify(current, null, 2) }}</pre>
      <div class="dialog-actions">
        <button type="button" class="btn btn-sm connect-button" :aria-pressed="jsonVisible" @click="jsonVisible = !jsonVisible">{{ t('planJson') }}</button>
        <button type="button" class="btn btn-sm btn-ghost" @click="dialog?.close()">{{ t('close') }}</button>
      </div>
    </article>
  </dialog>
</template>
