import { ref, shallowRef } from 'vue'
import { api, type ConnectionInfo, type ExportSource, type ExportStatus } from './api'

export function useCsvExport(connection: () => ConnectionInfo | undefined, busy: () => boolean, onError: (problem: unknown) => void) {
  const exporting = ref(false)
  const exportStatus = shallowRef<ExportStatus>()

  async function startCsv(source: ExportSource) {
    const target = connection()
    if (!target || busy()) return
    exporting.value = true
    exportStatus.value = undefined
    try {
      const job = await api.exportCsv(target.sessionId, source)
      if (!job) return
      exportStatus.value = job
      while (exportStatus.value?.state === 'running') {
        await new Promise<void>((complete) => window.setTimeout(complete, 200))
        const status = await api.exportStatus()
        if (status?.id !== job.id) break
        exportStatus.value = status
      }
    } catch (problem) {
      onError(problem)
    } finally {
      exporting.value = false
    }
  }

  async function cancel() {
    const job = exportStatus.value
    if (job?.state !== 'running') return
    try {
      await api.cancelExport(job.id)
    } catch (problem) {
      onError(problem)
    }
  }

  return { exporting, exportStatus, startCsv, cancel }
}
