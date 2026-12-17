<script setup lang="ts">
import { ChevronLeft, ChevronRight, RefreshCw, Search } from '@lucide/vue'
import type { AccountDirectory } from '../account-directory'
import { accountLabel, sameAccount, type Account } from '../accounts'
import { number, t, translatedIssue } from '../i18n'

const props = defineProps<{ directory: AccountDirectory; selected?: Account; applying: boolean }>()
const emit = defineEmits<{ choose: [account: Account]; reload: [] }>()
const { search, page, list, nextPage, listLoading, listError, resetPage } = props.directory
</script>

<template>
  <aside class="account-directory" :aria-label="t('accountList')">
    <div class="account-list-header">
      <label class="search-field"><Search :size="15" /><input :value="search" type="search" maxlength="255" :placeholder="t('accountSearchPlaceholder')" :aria-label="t('accountSearch')" @input="resetPage(($event.target as HTMLInputElement).value)" /></label>
      <button type="button" class="icon-button" :title="t('accountReload')" :aria-label="t('accountReload')" :disabled="applying || listLoading" @click="emit('reload')"><RefreshCw :size="15" /></button>
    </div>
    <div v-if="listError" class="account-list-note error-text" role="alert">{{ translatedIssue(listError) }}</div>
    <p v-else-if="listLoading" class="account-list-note" role="status">{{ t('accountLoading') }}</p>
    <p v-else-if="!list.length" class="account-list-note">{{ t('accountNoResults') }}</p>
    <ul v-else class="account-list">
      <li v-for="item in list" :key="JSON.stringify(item)">
        <button type="button" :aria-pressed="sameAccount(item, selected)" :disabled="applying" :title="accountLabel(item)" @click="emit('choose', item)">
          <strong>{{ item.user || '∅' }}</strong><code>{{ item.host }}</code>
        </button>
      </li>
    </ul>
    <div v-if="page || nextPage" class="account-list-pager">
      <button type="button" class="icon-button" :disabled="page === 0 || listLoading" :title="t('previousPage')" :aria-label="t('previousPage')" @click="page--"><ChevronLeft :size="16" /></button>
      <span>{{ number.format(page + 1) }}</span>
      <button type="button" class="icon-button" :disabled="!nextPage || listLoading" :title="t('nextPage')" :aria-label="t('nextPage')" @click="page++"><ChevronRight :size="16" /></button>
    </div>
  </aside>
</template>
