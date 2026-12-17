import type { Message } from './i18n'

interface Statement {
  start: number
  end: number
  topLevel: string[]
  executableComment: boolean
  effectfulExpression: boolean
}

const readExpressions = new Set([
  'SELECT', 'FROM', 'AS', 'IN', 'EXISTS', 'WHERE', 'ON', 'AND', 'OR', 'NOT', 'USING', 'OVER', 'BY', 'DISTINCT',
  'COUNT', 'SUM', 'AVG', 'MIN', 'MAX', 'ABS', 'ROUND', 'FLOOR', 'CEIL', 'COALESCE', 'IF', 'IFNULL', 'NULLIF',
  'CAST', 'CONVERT', 'CONCAT', 'LOWER', 'UPPER', 'LENGTH', 'CHAR_LENGTH', 'SUBSTRING', 'TRIM', 'REPLACE', 'NOW',
  'DATE', 'DATE_FORMAT', 'JSON_EXTRACT', 'JSON_ARRAY', 'JSON_OBJECT', 'ROW_NUMBER', 'RANK', 'LAG', 'LEAD',
])

export function quoteIdentifier(name: string): string {
  return '\u0060' + name.replaceAll('\u0060', '\u0060\u0060') + '\u0060'
}

// MySQL sends the user's SQL verbatim. This scan only finds statement boundaries
// and prepares the review dialog. MySQL itself validates the grammar.
function scan(sql: string) {
  const statements: Statement[] = []
  const parameters = new Set<string>()
  let start = 0
  let topLevel: string[] = []
  let hasCode = false
  let executableComment = false
  let effectfulExpression = false
  let last: { word: string; qualified: boolean } | undefined
  let afterDot = false
  let unclosed = false
  let depth = 0

  function finish(end: number) {
    if (hasCode) statements.push({ start, end, topLevel, executableComment, effectfulExpression })
    start = end
    topLevel = []
    executableComment = false
    effectfulExpression = false
    last = undefined
    afterDot = false
    hasCode = false
    depth = 0
  }

  let index = 0
  while (index < sql.length) {
    const char = sql[index]
    const next = sql[index + 1]
    if (char === '#' || (char === '-' && next === '-' && (!sql[index + 2] || /\s/.test(sql[index + 2])))) {
      const end = sql.indexOf('\n', index)
      index = end < 0 ? sql.length : end + 1
      continue
    }

    if (char === '/' && next === '*') {
      const sqlComment = sql.startsWith('/*!', index) || sql.startsWith('/*M!', index)
      executableComment ||= sqlComment
      hasCode ||= sqlComment
      const end = sql.indexOf('*/', index + 2)
      if (end < 0) {
        unclosed = true
        break
      }
      index = end + 2
      continue
    }

    if (char === "'" || char === '"' || char === '\u0060') {
      hasCode = true
      index += 1
      let closed = false
      while (index < sql.length) {
        if (char !== '\u0060' && sql[index] === '\\') {
          index += 2
        } else if (sql[index] === char) {
          index += 1
          if (sql[index] === char) index += 1
          else {
            closed = true
            break
          }
        } else index += 1
      }
      unclosed ||= !closed
      last = char === "'" ? undefined : { word: '', qualified: true }
      afterDot = false
      continue
    }

    if (char === ';' && depth === 0) {
      finish(index + 1)
      index += 1
      continue
    }

    if (char === '(') {
      depth += 1
      if (last && (last.qualified || !readExpressions.has(last.word))) effectfulExpression = true
    }
    else if (char === ')') depth = Math.max(0, depth - 1)
    if (char === ':' && next === '=') effectfulExpression = true
    if (char === ':' && /[A-Za-z_]/.test(next ?? '') && next !== undefined && sql[index - 1] !== ':') {
      const start = ++index
      while (index < sql.length && /[A-Za-z0-9_]/.test(sql[index])) index += 1
      parameters.add(sql.slice(start, index))
      hasCode = true
      last = undefined
      afterDot = false
      continue
    }
    if (!/\s/.test(char)) hasCode = true
    if (/[A-Za-z_$]/.test(char)) {
      const wordStart = index
      index += 1
      while (index < sql.length && /[A-Za-z0-9_$]/.test(sql[index])) index += 1
      const word = sql.slice(wordStart, index).toUpperCase()
      if (depth === 0) topLevel.push(word)
      last = { word, qualified: afterDot }
      afterDot = false
    } else {
      if (!/\s/.test(char)) {
        last = undefined
        afterDot = char === '.'
      }
      index += 1
    }
  }
  finish(sql.length)

  return { statements, unclosed, parameters: [...parameters] }
}

export function namedParameters(sql: string): string[] {
  return scan(sql).parameters
}

export function statementAt(sql: string, cursor: number): { start: number; end: number } | undefined {
  const { statements } = scan(sql)
  const range = statements.find((statement) => cursor < statement.end) ?? statements.at(-1)
  if (!range) return
  const raw = sql.slice(range.start, range.end)
  return { start: range.start + raw.length - raw.trimStart().length, end: range.end - raw.length + raw.trimEnd().length }
}

export function reviewSql(sql: string): { problem?: Message; confirmation: boolean; wideWrite: boolean } {
  const { statements, unclosed } = scan(sql)
  const problem = unclosed ? 'unclosedSql'
    : statements.length === 0 ? 'noStatement'
    : statements.some(({ topLevel }) => topLevel[0] === 'DELIMITER') ? 'delimiterSql' : undefined

  const command = (tokens: string[]) => tokens[0] === 'WITH'
    ? tokens.find((token, index) => index > 0 && ['SELECT', 'UPDATE', 'DELETE', 'INSERT', 'REPLACE'].includes(token))
    : tokens[0]
  const confirmation = statements.some(({ executableComment, effectfulExpression, topLevel }) => {
    if (executableComment) return true
    const verb = command(topLevel)
    if (verb === 'SELECT') return effectfulExpression || ['INTO', 'FOR', 'LOCK'].some((token) => topLevel.includes(token))
    if (verb === 'EXPLAIN') return topLevel.includes('ANALYZE')
    return !['SHOW', 'DESCRIBE', 'DESC'].includes(verb ?? '')
  })
  const wideWrite = statements.some(({ topLevel }) =>
    ['DELETE', 'UPDATE'].some((verb) => verb === command(topLevel)) && !topLevel.includes('WHERE'))
  return { problem, confirmation, wideWrite }
}
