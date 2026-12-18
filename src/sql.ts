import type { DatabaseEngine } from './api'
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

export function quoteIdentifier(name: string, engine: DatabaseEngine = 'mysql'): string {
  const quote = engine === 'postgres' || engine === 'sqlite' ? '"' : '\u0060'
  return quote + name.replaceAll(quote, quote + quote) + quote
}

// The server validates SQL grammar. This scan finds boundaries and prepares the review dialog.
function scan(sql: string, engine: DatabaseEngine) {
  const postgres = engine === 'postgres'
  const sqlite = engine === 'sqlite'
  const mysql = !postgres && !sqlite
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
  let triggerBody = false
  let triggerStepStart = false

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
    triggerBody = false
    triggerStepStart = false
  }

  let index = 0
  while (index < sql.length) {
    const char = sql[index]
    const next = sql[index + 1]
    if ((mysql && char === '#') || (char === '-' && next === '-' && (!mysql || !sql[index + 2] || /\s/.test(sql[index + 2])))) {
      const end = sql.indexOf('\n', index)
      index = end < 0 ? sql.length : end + 1
      continue
    }

    if (char === '/' && next === '*') {
      const sqlComment = mysql && (sql.startsWith('/*!', index) || sql.startsWith('/*M!', index))
      executableComment ||= sqlComment
      hasCode ||= sqlComment
      let end = index + 2
      let nesting = 1
      while (end < sql.length && nesting > 0) {
        if (sql.startsWith('*/', end)) {
          nesting -= 1
          end += 2
        } else if (postgres && sql.startsWith('/*', end)) {
          nesting += 1
          end += 2
        } else end += 1
      }
      if (nesting) {
        unclosed = true
        break
      }
      index = end
      continue
    }

    if (postgres && char === '$') {
      const delimiter = /^\$(?:[\p{L}_][\p{L}\p{N}_]*)?\$/u.exec(sql.slice(index))?.[0]
      if (delimiter) {
        const end = sql.indexOf(delimiter, index + delimiter.length)
        if (end < 0) { unclosed = true; break }
        hasCode = true
        last = undefined
        afterDot = false
        index = end + delimiter.length
        continue
      }
    }

    if (char === "'" || char === '"' || (!postgres && char === '\u0060') || (sqlite && char === '[')) {
      hasCode = true
      const close = char === '[' ? ']' : char
      const escapes = postgres
        ? char === "'" && /^[eE]$/.test(sql[index - 1] ?? '') && !/[\w$]/.test(sql[index - 2] ?? '')
        : mysql && char !== '\u0060'
      index += 1
      let closed = false
      while (index < sql.length) {
        if (escapes && sql[index] === '\\') {
          index += 2
        } else if (sql[index] === close) {
          index += 1
          if (char !== '[' && sql[index] === close) index += 1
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
      if (triggerBody) triggerStepStart = true
      else finish(index + 1)
      index += 1
      continue
    }

    if (char === '(') {
      depth += 1
      if (last && (last.qualified || (!readExpressions.has(last.word) && !(postgres && last.word === 'EXPLAIN')))) effectfulExpression = true
    }
    else if (char === ')') depth = Math.max(0, depth - 1)
    if (char === ':' && next === '=') effectfulExpression = true
    const parameterStart = char === ':' || (sqlite && (char === '@' || char === '$'))
    if (parameterStart && /[A-Za-z_]/.test(next ?? '') && sql[index - 1] !== ':') {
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
      if (depth === 0) {
        if (triggerBody) {
          if (triggerStepStart && word === 'END') triggerBody = false
          triggerStepStart = false
        } else if (sqlite && word === 'BEGIN' && topLevel[0] === 'CREATE'
          && (topLevel[1] === 'TRIGGER' || (['TEMP', 'TEMPORARY'].includes(topLevel[1]) && topLevel[2] === 'TRIGGER'))) {
          triggerBody = true
        }
        topLevel.push(word)
      }
      if (postgres && depth > 0 && ['INSERT', 'UPDATE', 'DELETE', 'MERGE'].includes(word)) effectfulExpression = true
      if (postgres && topLevel[0] === 'EXPLAIN' && ['ANALYZE', 'ANALYSE'].includes(word)) effectfulExpression = true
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

export function namedParameters(sql: string, engine: DatabaseEngine = 'mysql'): string[] {
  return scan(sql, engine).parameters
}

export function statementAt(sql: string, cursor: number, engine: DatabaseEngine = 'mysql'): { start: number; end: number } | undefined {
  const { statements } = scan(sql, engine)
  const range = statements.find((statement) => cursor < statement.end) ?? statements.at(-1)
  if (!range) return
  const raw = sql.slice(range.start, range.end)
  return { start: range.start + raw.length - raw.trimStart().length, end: range.end - raw.length + raw.trimEnd().length }
}

export function reviewSql(sql: string, engine: DatabaseEngine = 'mysql'): { problem?: Message; confirmation: boolean; wideWrite: boolean } {
  const { statements, unclosed } = scan(sql, engine)
  const problem = unclosed ? 'unclosedSql'
    : statements.length === 0 ? 'noStatement'
    : statements.some(({ topLevel }) => topLevel[0] === 'DELIMITER') ? 'delimiterSql' : undefined

  const command = (tokens: string[]) => tokens[0] === 'WITH'
    ? tokens.find((token, index) => index > 0 && ['SELECT', 'UPDATE', 'DELETE', 'INSERT', 'REPLACE', 'MERGE'].includes(token))
    : tokens[0]
  const confirmation = statements.some(({ executableComment, effectfulExpression, topLevel }) => {
    if (executableComment) return true
    const verb = command(topLevel)
    if (verb === 'SELECT') return effectfulExpression || ['INTO', 'FOR', 'LOCK'].some((token) => topLevel.includes(token))
    if (verb === 'EXPLAIN') return topLevel.includes('ANALYZE') || (engine === 'postgres' && effectfulExpression)
    return !['SHOW', 'DESCRIBE', 'DESC'].includes(verb ?? '')
  })
  const wideWrite = statements.some(({ topLevel }) =>
    ['DELETE', 'UPDATE'].some((verb) => verb === command(topLevel)) && !topLevel.includes('WHERE'))
  return { problem, confirmation, wideWrite }
}
