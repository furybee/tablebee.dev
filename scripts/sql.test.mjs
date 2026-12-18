import assert from 'node:assert/strict'
import test from 'node:test'
import { namedParameters, quoteIdentifier, reviewSql, statementAt } from '../src/sql.ts'
import { parseTsv, toTsv } from '../src/grid-transfer.ts'

test('picks the statement under the cursor across quoted semicolons and comments', () => {
  const sql = "SELECT ';'; /* ignored ; */ SELECT `a;b` FROM t; SELECT 3;"
  const range = statementAt(sql, sql.indexOf('FROM'))
  assert.equal(sql.slice(range.start, range.end), '/* ignored ; */ SELECT `a;b` FROM t;')
})

test('reviews writes even when a nested query contains WHERE', () => {
  assert.deepEqual(reviewSql('UPDATE t SET n = (SELECT n FROM u WHERE id = 1)'), {
    problem: undefined, confirmation: true, wideWrite: true,
  })
  assert.equal(reviewSql('DELETE FROM t WHERE id = 1').wideWrite, false)
  assert.equal(reviewSql('SELECT 1; DELETE FROM t').confirmation, true)
  assert.equal(reviewSql('/*!50000 DELETE FROM t */').confirmation, true)
  assert.equal(reviewSql("SELECT 'DROP TABLE t; UPDATE t'").confirmation, false)
  assert.equal(reviewSql('WITH t AS (SELECT 1) SELECT COUNT(*) FROM t').confirmation, false)
  assert.equal(reviewSql('WITH t AS (SELECT 1) UPDATE a SET n = 0').wideWrite, true)
  assert.equal(reviewSql('SELECT db.function_that_changes_data()').confirmation, true)
  assert.equal(reviewSql('SELECT @variable := 1').confirmation, true)
})

test('stops comments-only SQL, incomplete quotes, and MySQL client directives before sending', () => {
  assert.equal(reviewSql('/* comment */; -- comment').problem, 'noStatement')
  assert.equal(reviewSql("SELECT 'broken").problem, 'unclosedSql')
  assert.equal(reviewSql('DELIMITER $$\nSELECT 1$$').problem, 'delimiterSql')
  assert.equal(quoteIdentifier('a`b'), '`a``b`')
})

test('only prompts for distinct named SQL parameters outside comments and quoted values', () => {
  const sql = "SELECT :region, ':literal', `:column`, :region, :start_date /* :comment */ -- :line\n"
  assert.deepEqual(namedParameters(sql), ['region', 'start_date'])
})

test('finds PostgreSQL statement boundaries around dollar quotes and nested comments', () => {
  const sql = 'DO $code$ BEGIN PERFORM 1; END $code$; /* outer /* nested ; */ comment */ SELECT "a;b"::text;'
  const range = statementAt(sql, sql.indexOf('PERFORM'), 'postgres')
  assert.equal(sql.slice(range.start, range.end), 'DO $code$ BEGIN PERFORM 1; END $code$;')
  assert.equal(reviewSql(sql, 'postgres').problem, undefined)
  assert.deepEqual(namedParameters('SELECT $$:hidden$$, :visible::text', 'postgres'), ['visible'])
  assert.equal(quoteIdentifier('a"b', 'postgres'), '"a""b"')
})

test('reviews PostgreSQL writes inside CTEs and execution plans', () => {
  assert.equal(reviewSql('WITH updated AS (UPDATE t SET v = 1 RETURNING *) SELECT * FROM updated', 'postgres').confirmation, true)
  assert.equal(reviewSql('EXPLAIN (ANALYZE, FORMAT JSON) DELETE FROM t', 'postgres').confirmation, true)
  assert.equal(reviewSql('EXPLAIN (FORMAT JSON) SELECT * FROM t', 'postgres').confirmation, false)
})

test('round-trips spreadsheet selections with NULL and multiline cell values', () => {
  const selection = [[null, '\\N', ''], ['a\tb', 'a\r\nb', '"c"']]
  assert.deepEqual(parseTsv(toTsv(selection)), selection)
})

test('recognizes SQLite trigger bodies, bracket identifiers and named bindings', () => {
  const trigger = 'CREATE TEMP TRIGGER log AFTER UPDATE ON [odd;:table] BEGIN\n'
    + 'INSERT INTO audit VALUES (CASE WHEN NEW.n > 0 THEN NEW.n ELSE 0 END);\n'
    + 'UPDATE report SET n = NEW.n;\nEND;'
  const sql = trigger + "\n--comment\nSELECT :a, @b, $c, 'a\\';"
  const range = statementAt(sql, sql.indexOf('UPDATE report'), 'sqlite')
  assert.equal(sql.slice(range.start, range.end), trigger)
  assert.deepEqual(namedParameters(sql, 'sqlite'), ['a', 'b', 'c'])
  assert.deepEqual(reviewSql(sql, 'sqlite'), { problem: undefined, confirmation: true, wideWrite: false })
  assert.equal(reviewSql("SELECT 'a\\';", 'sqlite').problem, undefined)
})
