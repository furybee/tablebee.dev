import type { Row } from './api'

export interface CellPosition { row: number; column: number }

export function toTsv(rows: Row[]): string {
  return rows.map((row) => row.map((value) => {
    if (value === null) return '\\N'
    return value === '\\N' || /[\t\r\n"]/.test(value) ? `"${value.replaceAll('"', '""')}"` : value
  }).join('\t')).join('\n')
}

export function parseTsv(text: string): Row[] | undefined {
  if (text.length > 1024 * 1024) return
  const rows: Row[] = []
  let row: Row = []
  let field = ''
  let quoted = false
  let startedQuoted = false
  let afterQuote = false
  let count = 0
  for (let index = 0; index <= text.length; index += 1) {
    const char = text[index]
    if (quoted) {
      if (char === undefined) return
      if (char === '"') {
        if (text[index + 1] === '"') {
          field += '"'
          index += 1
        } else {
          quoted = false
          afterQuote = true
        }
      } else field += char
      continue
    }
    if (char === '"' && !field && !startedQuoted) {
      quoted = true
      startedQuoted = true
      continue
    }
    if (char === '\t' || char === '\n' || char === '\r' || char === undefined) {
      if (char === undefined && index > 0 && !row.length && !field && !startedQuoted && /[\r\n]/.test(text[index - 1])) break
      if (++count > 500) return
      row.push(!startedQuoted && field === '\\N' ? null : field)
      field = ''
      startedQuoted = false
      afterQuote = false
      if (char !== '\t') {
        rows.push(row)
        row = []
        if (char === '\r' && text[index + 1] === '\n') index += 1
      }
    } else {
      if (afterQuote) return
      field += char
    }
  }
  return rows
}
