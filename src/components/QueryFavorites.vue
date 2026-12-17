<script setup lang="ts">
import { computed, ref, shallowRef } from 'vue'
import { BookmarkPlus, FileCode2, Trash2 } from '@lucide/vue'
import { newProfileId } from '../profiles'
import { t } from '../i18n'
interface Favorite { id: string; profile: string; name: string; sql: string }
const props = defineProps<{ profile: string; sql?: string }>()
const emit = defineEmits<{ open: [sql: string, name: string] }>()
const key = 'tablebee.favorites'
function restore(): Favorite[] {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(key) ?? '[]')
    if (Array.isArray(saved)) return saved.filter((entry) => entry && ['id', 'profile', 'name', 'sql'].every((name) => typeof entry[name] === 'string'))
  } catch { /* Storage is optional. */ }
  return []
}
const favorites = shallowRef(restore())
const known = computed(() => favorites.value.filter((favorite) => favorite.profile === props.profile))
const dialog = ref<HTMLDialogElement>()
const name = ref('')
function open() {
  name.value = known.value.find((favorite) => favorite.sql === props.sql)?.name ?? ''
  dialog.value?.showModal()
}
function store(next: Favorite[]) {
  favorites.value = next
  try { localStorage.setItem(key, JSON.stringify(next)) } catch { /* Storage is optional. */ }
}
function save() {
  const title = name.value.trim()
  const sql = props.sql?.trim()
  if (!title || !sql) return
  const previous = known.value.find((favorite) => favorite.name === title)
  store([...favorites.value.filter((favorite) => favorite.id !== previous?.id), { id: previous?.id ?? newProfileId(), profile: props.profile, name: title, sql }])
  name.value = ''
}
function openFavorite(favorite: Favorite) {
  dialog.value?.close()
  emit('open', favorite.sql, favorite.name)
}
defineExpose({ open })
</script>
<template>
  <dialog ref="dialog" class="modal" aria-labelledby="favorites-title">
    <article class="modal-box connection-box review-box">
      <h2 id="favorites-title">{{ t('favorites') }}</h2>
      <p v-if="!known.length" class="sidebar-note">{{ t('favoriteEmpty') }}</p>
      <ul v-else class="favorite-list">
        <li v-for="favorite in known" :key="favorite.id" class="profile-item">
          <button class="object-button" :title="t('favoriteOpen')" @click="openFavorite(favorite)"><FileCode2 :size="14" /><span>{{ favorite.name }}</span></button>
          <button class="icon-button" :title="t('favoriteDelete')" :aria-label="`${t('favoriteDelete')} · ${favorite.name}`" @click="store(favorites.filter((item) => item.id !== favorite.id))"><Trash2 :size="14" /></button>
        </li>
      </ul>
      <form v-if="sql?.trim()" class="favorite-save" @submit.prevent="save">
        <label class="field"><span>{{ t('favoriteTitle') }}</span><input v-model="name" class="input" type="text" maxlength="80" required /></label>
        <button type="submit" class="btn btn-sm btn-primary" :disabled="!name.trim()"><BookmarkPlus :size="14" /> {{ t('favoriteSave') }}</button>
      </form>
      <div class="dialog-actions"><button class="btn btn-sm btn-ghost" @click="dialog?.close()">{{ t('close') }}</button></div>
    </article>
  </dialog>
</template>
