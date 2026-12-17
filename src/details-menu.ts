import { onMounted, onUnmounted, type Ref } from 'vue'

export function dismissDetails(...menus: Ref<HTMLDetailsElement | undefined>[]) {
  function outside(event: PointerEvent) {
    for (const menu of menus) {
      if (menu.value?.open && !menu.value.contains(event.target as Node)) menu.value.open = false
    }
  }

  function escape(event: KeyboardEvent) {
    if (event.key !== 'Escape') return
    for (const menu of menus) {
      if (!menu.value?.open) continue
      menu.value.open = false
      if (menu.value.contains(event.target as Node)) {
        menu.value.querySelector('summary')?.focus()
        event.preventDefault()
      }
    }
  }

  onMounted(() => {
    document.addEventListener('pointerdown', outside)
    document.addEventListener('keydown', escape)
  })
  onUnmounted(() => {
    document.removeEventListener('pointerdown', outside)
    document.removeEventListener('keydown', escape)
  })
}
