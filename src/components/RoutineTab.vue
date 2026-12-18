<script setup lang="ts">
import { defineAsyncComponent, onUnmounted, ref, shallowRef, watch } from 'vue'
import { AlignLeft, CodeXml, RefreshCw } from '@lucide/vue'
import { api, type DatabaseEngine, type Routine } from '../api'
import { t, translatedIssue } from '../i18n'
import type { EditorSnapshot } from '../editor-state'

const AsyncEditor = defineAsyncComponent(() => import('./SqlEditor.vue'))
const props = defineProps<{ routine: Routine; sessionId: number; tabId: number; engine?: DatabaseEngine }>()
const cachedSql = defineModel<string>('sql', { required: true })
const cachedEditor = defineModel<EditorSnapshot | undefined>('editor')
const editor = ref<InstanceType<typeof AsyncEditor>>()
const loading = ref(false)
const error = shallowRef<unknown>()
let version = 0

async function load() {
  const request = ++version
  loading.value = true
  error.value = undefined
  try {
    const { sql } = await api.routine(props.sessionId, props.routine)
    if (request === version) {
      cachedEditor.value = undefined
      cachedSql.value = sql
    }
  } catch (problem) {
    if (request === version) error.value = problem
  } finally {
    if (request === version) loading.value = false
  }
}

watch(() => props.sessionId, () => { if (!cachedSql.value) void load() }, { immediate: true })
onUnmounted(() => { version += 1 })
</script>

<template>
  <section class="routine-tab">
    <header class="query-toolbar">
      <div class="table-heading"><CodeXml :size="16" /><span>{{ routine.schema }}</span><span class="path-separator">/</span><strong>{{ routine.name }}</strong><span class="object-type">{{ t(routine.kind === 'FUNCTION' ? 'function' : 'procedure') }}</span></div>
      <button class="icon-button" :title="t('refresh')" :aria-label="t('refresh')" :disabled="loading" @click="load"><RefreshCw :size="16" /></button>
    </header>
    <p v-if="error" class="result-notice error-text" role="alert">{{ translatedIssue(error) }}</p>
    <p v-if="loading && !cachedSql" class="table-placeholder" role="status">{{ t('loadingSchema') }}</p>
    <AsyncEditor v-else-if="cachedSql" :key="tabId" ref="editor" v-model="cachedSql" :editor-key="tabId" :state="cachedEditor" :engine="engine" read-only @snapshot="(_, snapshot) => cachedEditor = snapshot" @format-error="error = $event" />
    <footer class="query-toolbar editor-toolbar">
      <button class="btn btn-xs connect-button" :disabled="!cachedSql" @click="editor?.formatCurrent(true)"><AlignLeft :size="15" /> {{ t('formatSql') }}</button>
    </footer>
  </section>
</template>
