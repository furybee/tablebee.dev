<script setup lang="ts">
import { computed } from 'vue'
import { type Group, type Privilege } from '../accounts'
import { t, type Message } from '../i18n'

const props = defineProps<{ privileges: Privilege[]; value: string[] }>()
const emit = defineEmits<{ change: [name: string, checked: boolean] }>()
const titles: Record<Group, Message> = {
  data: 'privilegeData', structure: 'privilegeStructure', routines: 'privilegeRoutines',
  server: 'privilegeServer', delegation: 'privilegeDelegation',
}
const groups = computed(() => Object.entries(titles)
  .map(([group, title]) => ({ title, rights: props.privileges.filter((right) => right.group === group) }))
  .filter(({ rights }) => rights.length))
</script>

<template>
  <div class="account-privileges">
    <fieldset v-for="{ title, rights } in groups" :key="title" class="privilege-group">
      <legend>{{ t(title) }}</legend>
      <label v-for="right in rights" :key="right.name" class="privilege-option">
        <input type="checkbox" class="checkbox checkbox-sm checkbox-primary" :checked="value.includes(right.name)"
          @change="emit('change', right.name, ($event.target as HTMLInputElement).checked)" />
        <code>{{ right.name }}</code>
      </label>
    </fieldset>
  </div>
</template>
