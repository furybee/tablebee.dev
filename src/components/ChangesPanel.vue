<script setup lang="ts">
import { Check, Undo2, X } from '@lucide/vue'
import type { TableRef } from '../api'
import { number, t, translatedIssue } from '../i18n'
import type { Draft } from '../table-state'

interface PendingDraft { table: TableRef; tabId: number; draft: Draft }
defineProps<{ drafts: PendingDraft[]; undoable: boolean; applying: boolean; disabled: boolean; error?: unknown; applied: boolean }>()
const emit = defineEmits<{ undo: []; clear: []; remove: [tab: number, id: number]; apply: []; close: [] }>()

function value(text: string | null): string {
  return text === null ? 'NULL' : text === '' ? t('emptyString') : text
}
</script>

<template>
  <aside class="changes-panel" :aria-label="t('staged')">
    <div class="section-bar">
      <h2>{{ t('stagedCount', { count: number.format(drafts.length) }) }}</h2>
      <button class="icon-button" :title="t('close')" :aria-label="t('close')" :disabled="applying" @click="emit('close')"><X :size="15" /></button>
    </div>
    <p v-if="applied" class="sidebar-note table-success" role="status">{{ t('changesApplied') }}</p>
    <p v-else-if="!drafts.length" class="sidebar-note">{{ t('noChanges') }}</p>
    <ol v-if="drafts.length" class="change-list">
      <li v-for="{ draft, tabId, table } in drafts" :key="draft.order" class="change-entry">
        <div class="change-entry-heading">
          <span class="change-tag" :data-action="draft.change.action">{{ t(draft.change.action) }}</span>
          <span v-if="draft.label !== undefined">{{ t('rowNumber', { number: number.format(draft.label) }) }}</span>
          <button class="icon-button" :aria-label="t('discardChange')" :title="t('discardChange')" :disabled="applying" @click="emit('remove', tabId, draft.id)"><X :size="13" /></button>
        </div>
        <div class="change-summary" :title="`${table.schema}.${table.name}`">{{ table.schema }}.{{ table.name }}</div>
        <template v-if="draft.change.action === 'update'">
          <strong>{{ draft.change.column }}</strong>
          <div class="diff-value old-value"><span>−</span><code>{{ value(draft.change.previous) }}</code></div>
          <div class="diff-value new-value"><span>+</span><code>{{ value(draft.change.value) }}</code></div>
        </template>
        <dl v-else-if="draft.change.action === 'insert'">
          <template v-for="(text, column) in draft.change.values" :key="column">
            <dt>{{ column }}</dt><dd><code>{{ value(text) }}</code></dd>
          </template>
        </dl>
      </li>
    </ol>
    <p v-if="error" class="result-notice error-text" role="alert">{{ translatedIssue(error) }}</p>
    <div class="changes-actions">
      <div class="change-secondary">
        <button class="icon-button" :title="t('undoChange')" :aria-label="t('undoChange')" :disabled="!undoable || applying" @click="emit('undo')"><Undo2 :size="16" /></button>
        <button class="btn btn-xs btn-ghost" :disabled="!drafts.length || applying" @click="emit('clear')">{{ t('discardChanges') }}</button>
      </div>
      <button class="btn btn-sm btn-primary" :disabled="!drafts.length || disabled || applying" @click="emit('apply')"><Check :size="15" /> {{ t(applying ? 'applyingChanges' : 'applyChanges') }}</button>
    </div>
  </aside>
</template>
