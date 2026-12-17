<script setup lang="ts">
import { computed, ref } from 'vue'
import { Copy, X } from '@lucide/vue'
import { t, translatedIssue } from '../i18n'
export interface Detail { title: string; value: string | null; clipped?: boolean; load?: () => Promise<{ value: string | null; clipped: boolean }> }
const emit = defineEmits<{ close: [] }>()
const detail = ref<Detail>()
const busy = ref(false)
const error = ref<unknown>()
let version = 0
const pretty = computed(() => {
  const value = detail.value?.value
  if (value === null || value === undefined || detail.value?.clipped || value.length > 512 * 1024 || !/^\s*[\[{]/.test(value)) return value
  try { return JSON.stringify(JSON.parse(value), null, 2) } catch { return value }
})
function close() { ++version; detail.value = undefined; emit('close') }
async function open(next: Detail) {
  const id = ++version
  busy.value = !!next.load
  error.value = undefined
  detail.value = next
  if (next.load) {
    try {
      const loaded = await next.load()
      if (id === version) detail.value = { ...next, ...loaded }
    } catch (problem) {
      if (id === version) error.value = problem
    } finally {
      if (id === version) busy.value = false
    }
  }
}
function copy() {
  void navigator.clipboard?.writeText(detail.value?.value ?? 'NULL').catch(() => undefined)
}
defineExpose({ open, close })
</script>

<template>
  <aside v-if="detail" class="cell-inspector" :aria-label="t('showCell')">
    <div class="section-bar"><h2>{{ detail.title }}</h2><slot />
      <div class="toolbar-group">
        <button class="icon-button" :title="t('copyCell')" :aria-label="t('copyCell')" :disabled="busy" @click="copy"><Copy :size="14" /></button>
        <button class="icon-button" :title="t('close')" :aria-label="t('close')" @click="close"><X :size="15" /></button>
      </div>
    </div>
    <p v-if="busy" class="sidebar-note" role="status">{{ t('reading') }}</p>
    <p v-if="error" class="sidebar-note error-text" role="alert">{{ translatedIssue(error) }}</p>
    <p v-if="detail.clipped" class="table-hint">{{ t('cellPreview') }}</p>
    <pre v-if="!busy" class="cell-inspector-value">{{ pretty ?? 'NULL' }}</pre>
  </aside>
</template>
