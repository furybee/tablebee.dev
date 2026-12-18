<script setup lang="ts">
import { nextTick, ref, watch } from 'vue'
import { Clock3, Terminal, Trash2, X } from '@lucide/vue'
import { clock, number, t } from '../i18n'
import type { JournalEntry } from '../journal'

const props = defineProps<{ entries: JournalEntry[] }>()
const emit = defineEmits<{ clear: []; close: []; restore: [sql: string] }>()
const list = ref<HTMLElement>()

function highlight(sql: string) {
  const keyword = /^(?:SELECT|FROM|WHERE|INSERT|INTO|VALUES|UPDATE|SET|DELETE|LIMIT|OFFSET|ORDER|BY|GROUP|HAVING|ASC|DESC|CREATE|TABLE|ALTER|DROP|JOIN|LEFT|RIGHT|ON|AND|OR|NOT|NULL|SHOW|WITH|USE|BEGIN|START|COMMIT|ROLLBACK|BETWEEN|LIKE|IN|AS|USER|IDENTIFIED|GRANT|REVOKE|RENAME|OPTION|ACCOUNT|LOCK|UNLOCK|TO)$/i
  const tokens: string[] = sql.slice(0, 2048).match(/'(?:''|\\.|[^'\\])*'|`(?:``|[^`])*`|\b[A-Za-z]+\b|\d+(?:\.\d+)?|[^A-Za-z0-9'`]+|[^]/g) ?? []
  if (sql.length > 2048) tokens.push('…')
  return tokens.map((text) => ({
    text, kind: keyword.test(text) ? 'sql-keyword' : /^\d/.test(text) ? 'sql-number' : text.startsWith("'") ? 'sql-string' : undefined,
  }))
}

watch(() => props.entries.at(-1), async () => {
  const wasAtEnd = !list.value || list.value.scrollHeight - list.value.scrollTop - list.value.clientHeight < 48
  await nextTick()
  if (wasAtEnd && list.value) list.value.scrollTop = list.value.scrollHeight
}, { immediate: true })
</script>

<template>
  <section class="journal-panel" :aria-label="t('journal')">
    <div class="section-bar">
      <h2><Clock3 :size="15" /> {{ t('journal') }}</h2>
      <div class="toolbar-group">
        <button class="icon-button" :title="t('clearJournal')" :aria-label="t('clearJournal')" :disabled="!entries.length" @click="emit('clear')"><Trash2 :size="15" /></button>
        <button class="icon-button" :title="t('close')" :aria-label="t('close')" @click="emit('close')"><X :size="15" /></button>
      </div>
    </div>
    <div ref="list" class="journal-scroll">
      <p v-if="!entries.length" class="sidebar-note">{{ t('noJournal') }}</p>
      <article v-for="entry in entries" :key="entry.key" class="journal-entry">
        <div class="journal-meta">
          <span>{{ clock.format(entry.at) }}</span>
          <span>{{ t(entry.source) }}</span>
          <span v-if="entry.elapsed !== null">{{ number.format(entry.elapsed) }} ms</span>
          <span v-if="entry.state === 'error'" class="error-text">{{ t('serverError') }}</span>
          <span v-else-if="entry.state === 'rolledBack'" class="journal-unconfirmed">{{ t('sqlRolledBack') }}</span>
          <span v-else-if="entry.state === 'unconfirmed'" class="journal-unconfirmed">{{ t('sqlUnconfirmed') }}</span>
          <button v-if="entry.restorable" class="icon-button" :title="t('newQuery')" :aria-label="t('newQuery')" @click="emit('restore', entry.sql)"><Terminal :size="14" /></button>
        </div>
        <pre><code><span v-for="(token, index) in highlight(entry.sql)" :key="index" :class="token.kind">{{ token.text }}</span></code></pre>
      </article>
    </div>
  </section>
</template>
