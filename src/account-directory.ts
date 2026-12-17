import { onMounted, ref, shallowRef, watch } from 'vue'
import { accountsApi, type Account, type Privilege } from './accounts'

export function useAccountDirectory(sessionId: () => number) {
  const search = ref('')
  const page = ref(0)
  const list = shallowRef<Account[]>([])
  const rights = shallowRef<Privilege[]>([])
  const nextPage = ref(false)
  const listLoading = ref(false)
  const listError = shallowRef<unknown>()
  let listRequest = 0

  const availableSchemas = shallowRef<string[]>([])
  const schemasLoaded = ref(false)
  const schemasLoading = ref(false)
  const schemasLimited = ref(false)
  const schemaError = shallowRef<unknown>()

  async function loadList() {
    const request = ++listRequest
    listLoading.value = true
    listError.value = undefined
    try {
      const data = await accountsApi.list(sessionId(), search.value.trim(), page.value)
      if (request === listRequest) {
        list.value = data.accounts
        nextPage.value = data.hasNext
        rights.value = data.privileges
        listError.value = data.issue
      }
    } catch (problem) {
      if (request === listRequest) {
        list.value = []
        nextPage.value = false
        listError.value = problem
      }
    } finally {
      if (request === listRequest) listLoading.value = false
    }
  }

  function resetPage(value: string) {
    search.value = value
    page.value = 0
  }

  watch([search, page], (_, __, onCleanup) => {
    listRequest += 1
    listLoading.value = true
    const timer = window.setTimeout(loadList, 180)
    onCleanup(() => window.clearTimeout(timer))
  })
  onMounted(loadList)

  async function loadSchemas() {
    if (schemasLoaded.value || schemasLoading.value) return
    schemasLoading.value = true
    schemaError.value = undefined
    try {
      const result = await accountsApi.schemas(sessionId())
      availableSchemas.value = result.names
      schemasLimited.value = result.limited
      schemasLoaded.value = true
    } catch (problem) {
      schemaError.value = problem
    } finally {
      schemasLoading.value = false
    }
  }

  return {
    search, page, list, rights, nextPage, listLoading, listError,
    availableSchemas, schemasLoaded, schemasLoading, schemasLimited, schemaError, loadList, loadSchemas, resetPage,
  }
}

export type AccountDirectory = ReturnType<typeof useAccountDirectory>
