import type { Column, Row, RowFormat } from './api'

export function clipboardRows(columns: Column[], rows: Row[], format: Exclude<RowFormat, 'insert'>) {
  const taken = new Set<string>()
  const names = columns.map(({ name }) => {
    let result = name
    for (let suffix = 2; taken.has(result); suffix++) result = `${name} (${suffix})`
    taken.add(result)
    return result
  })
  if (format === 'json') return JSON.stringify(rows.map((row) => Object.fromEntries(names.map((name, index) => [name, row[index] ?? null]))), null, 2)
  return [names, ...rows].map((row) => row.map((value) => value === null ? '\\N' : `"${value.replaceAll('"', '""')}"`).join(',')).join('\r\n') + '\r\n'
}
