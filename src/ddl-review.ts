import { ref, shallowRef, type Ref } from 'vue'
import type { DdlOutcome, DdlPreview, TableRef } from './api'

type Prepare<Edit> = (sessionId: number, table: TableRef, edit: Edit) => Promise<DdlPreview>
type Apply<Edit> = (sessionId: number, table: TableRef, edit: Edit, preview: DdlPreview) => Promise<DdlOutcome>

interface Review<Edit> {
  table: TableRef
  sessionId: number
  edit: Edit
  preview: DdlPreview
}

export function useDdlReview<Edit>(
  context: () => { sessionId: number; busy: boolean },
  applying: Ref<boolean>,
  actions: { prepare: Prepare<Edit>; apply: Apply<Edit> },
  onOutcome: (outcome: DdlOutcome) => void,
  onApplied: (table: TableRef) => void,
) {
  const prepared = shallowRef<Review<Edit>>()
  const reviewing = ref(false)
  const error = shallowRef<unknown>()

  function reset() {
    prepared.value = undefined
    error.value = undefined
  }

  async function review(table: TableRef, edit: Edit) {
    const { sessionId, busy } = context()
    if (busy || reviewing.value) return
    reviewing.value = true
    error.value = undefined
    try {
      const preview = await actions.prepare(sessionId, table, edit)
      if (context().sessionId === sessionId) prepared.value = { table, sessionId, edit, preview }
    } catch (problem) {
      error.value = problem
    } finally {
      reviewing.value = false
    }
  }

  async function apply() {
    const pending = prepared.value
    const { busy, sessionId } = context()
    if (!pending || busy || applying.value) return
    if (pending.sessionId !== sessionId) {
      reset()
      return
    }
    applying.value = true
    error.value = undefined
    try {
      const outcome = await actions.apply(sessionId, pending.table, pending.edit, pending.preview)
      onOutcome(outcome)
      if (outcome.issue) error.value = outcome.issue
      else onApplied(pending.table)
    } catch (problem) {
      error.value = problem
    } finally {
      applying.value = false
    }
  }

  return { prepared, reviewing, error, reset, review, apply }
}
