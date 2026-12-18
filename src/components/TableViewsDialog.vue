<script setup lang="ts">
import { ref, shallowRef } from 'vue'
import { Bookmark, Trash2 } from '@lucide/vue'
import { api, type PageInput, type SavedTableView } from '../api'
import { t, translatedIssue } from '../i18n'

const props = defineProps<{ sessionId: number; request: PageInput }>()
const emit = defineEmits<{ apply: [view: PageInput] }>()
const dialog = ref<HTMLDialogElement>()
const name = ref('')
const saving = ref(false)
const error = shallowRef<unknown>()
const views = shallowRef<SavedTableView[]>([])

async function load() {
  views.value = await api.listTableViews(props.sessionId, props.request.table)
}

async function work(task: () => Promise<void>) {
  if (saving.value) return
  saving.value = true
  error.value = undefined
  try { await task() }
  catch (problem) { error.value = problem }
  finally { saving.value = false }
}

function open() {
  name.value = ''
  views.value = []
  dialog.value?.showModal()
  void work(load)
}

async function save() {
  if (!name.value.trim()) return
  await work(async () => {
    await api.saveTableView(props.sessionId, { name: name.value.trim(), view: { ...props.request, page: 0 } })
    name.value = ''
    await load()
  })
}

function remove(view: SavedTableView) {
  void work(async () => {
    await api.deleteTableView(props.sessionId, props.request.table, view.name)
    await load()
  })
}

function apply(view: SavedTableView) {
  emit('apply', view.view)
  dialog.value?.close()
}

defineExpose({ open })
</script>

<template>
  <dialog ref="dialog" class="modal" aria-labelledby="table-views-title">
    <div class="modal-box connection-box database-box">
      <header class="dialog-heading">
        <div class="connection-symbol"><Bookmark :size="19" /></div>
        <h2 id="table-views-title">{{ t('savedViews') }}</h2>
      </header>
      <ul class="transfer-list">
        <li v-for="view in views" :key="view.name" class="profile-item">
          <button type="button" class="object-button" :disabled="saving" @click="apply(view)">{{ view.name }}</button>
          <button type="button" class="icon-button" :aria-label="t('deleteView', { name: view.name })" :disabled="saving" @click="remove(view)"><Trash2 :size="14" /></button>
        </li>
      </ul>
      <form class="database-form" @submit.prevent="save">
        <label class="field"><span>{{ t('viewName') }}</span><input v-model="name" class="input" type="text" maxlength="80" required /></label>
        <p v-if="error" class="dialog-error" role="alert">{{ translatedIssue(error) }}</p>
        <div class="dialog-actions">
          <button type="button" class="btn btn-ghost btn-sm" @click="dialog?.close()">{{ t('close') }}</button>
          <button type="submit" class="btn btn-primary btn-sm" :disabled="saving || !name.trim()">{{ t('saveView') }}</button>
        </div>
      </form>
    </div>
  </dialog>
</template>
