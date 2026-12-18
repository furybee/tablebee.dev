import { computed, reactive, ref, shallowRef } from 'vue'
import { accountLabel, emptyOptions, sameAccount, type Account, type AccountDetail, type AccountEdit, type GrantEdit, type Resources } from './accounts'
import { t, type Message } from './i18n'
import type { DatabaseEngine } from './api'

export const resourceFields: [keyof Resources, Message][] = [
  ['queries', 'maxQueries'], ['updates', 'maxUpdates'], ['connections', 'maxConnections'], ['simultaneous', 'maxSimultaneous'],
]

export function useAccountDraft(engine: () => DatabaseEngine) {
  const selected = shallowRef<Account>()
  const baseline = shallowRef<AccountDetail>()
  const creating = ref(false)
  const form = reactive({ user: '', host: '', password: '', options: emptyOptions() })
  const grants = shallowRef(new Map<string | null, GrantEdit>())

  const account = computed<Account>(() => ({ user: form.user, host: form.host.trim() }))
  const exists = computed(() => creating.value || !!baseline.value)
  const originalOptions = computed(() => baseline.value?.options ?? emptyOptions())
  const resourceChanges = computed(() => resourceFields.some(([key]) => form.options.resources[key] !== originalOptions.value.resources[key]))
  const lockChanges = computed(() => form.options.locked !== originalOptions.value.locked)
  const rename = computed(() => !!selected.value && !sameAccount(account.value, selected.value))
  const dirty = computed(() => exists.value && (creating.value || rename.value || !!form.password || resourceChanges.value || lockChanges.value || grants.value.size > 0))
  const directSchemas = computed(() => new Map(Object.entries(baseline.value?.schemas ?? {})))

  const grantEdits = computed(() => [...grants.value.values()])
  const reviewItems = computed(() => {
    const items: string[] = []
    if (creating.value) items.push(t('accountCreated'))
    if (rename.value) items.push(t('accountRenamed', { name: accountLabel(account.value) }))
    if (!creating.value && form.password) items.push(t('accountPasswordChanged'))
    if (lockChanges.value) items.push(t(form.options.locked ? 'accountLockedChanged' : 'accountUnlocked'))
    if (resourceChanges.value) items.push(t('accountResourcesChanged'))
    return items
  })
  const grantSummary = computed(() => grantEdits.value.map((grant) => ({
    scope: grant.schema,
    added: grant.after.filter((right) => !grant.before.includes(right)),
    removed: grant.before.filter((right) => !grant.after.includes(right)),
  })))

  function clearDraft() {
    form.user = ''
    form.host = engine() === 'singlestore' ? '%' : ''
    form.password = ''
    form.options = emptyOptions()
    baseline.value = undefined
    selected.value = undefined
    creating.value = false
    grants.value = new Map()
  }

  function originalRights(scope: string | null) {
    return (scope === null ? baseline.value?.global : directSchemas.value.get(scope)) ?? []
  }

  function selectedRights(scope: string | null) {
    return grants.value.get(scope)?.after ?? originalRights(scope)
  }

  function toggleRight(scope: string | null, name: string, checked: boolean) {
    const before = originalRights(scope)
    const after = new Set(selectedRights(scope))
    if (checked) after.add(name)
    else after.delete(name)
    const next = new Map(grants.value)
    if (before.length === after.size && before.every((right) => after.has(right))) next.delete(scope)
    else next.set(scope, { schema: scope, before, after: [...after].sort() })
    grants.value = next
  }

  function validate() {
    const nameTooLong = engine() === 'postgres'
      ? new TextEncoder().encode(form.user).length > 63
      : Array.from(form.user).length > 32
    const invalidHost = engine() !== 'postgres' && (!account.value.host || Array.from(account.value.host).length > 255)
    if (
      ((creating.value || rename.value) && (!form.user.trim() || nameTooLong || invalidHost))
      || (creating.value && !form.password) || new TextEncoder().encode(form.password).length > 4096
      || /[\u0000-\u001F\u007F]/.test(form.user + form.host) || form.password.includes('\0')
    ) {
      return { section: 'accountGeneral', message: t('invalidAccount') } as const
    }
    if (resourceFields.some(([key]) => {
      const value = form.options.resources[key]
      return !Number.isInteger(value) || value < 0 || value > 4_294_967_295
    })) {
      return { section: 'accountResources', message: t('accountResourcesInvalid') } as const
    }
  }


  function setLoadedAccount(value: Account, detail: AccountDetail) {
    baseline.value = detail
    form.user = value.user
    form.host = value.host
    form.options = { locked: detail.options.locked, resources: { ...detail.options.resources } }
  }

  function reviewEdit(): AccountEdit {
    return {
      action: 'save', original: selected.value ?? null, account: account.value, password: form.password || null,
      before: originalOptions.value, options: form.options, grants: grantEdits.value,
    }
  }

  return {
    selected, baseline, creating, form, account, exists, dirty, directSchemas,
    reviewItems, grantSummary, clearDraft, setLoadedAccount, selectedRights, toggleRight, validate, reviewEdit,
  }
}
