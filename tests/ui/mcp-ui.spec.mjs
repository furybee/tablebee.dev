import assert from 'node:assert/strict'
import { expect, test } from './fixtures.mjs'

test('Index reviews and MCP setup instructions', async ({ page }) => {
  await page.addInitScript(() => {
    const table = { schema: 'atelier', name: 'produits', kind: 'BASE TABLE', engine: 'InnoDB', collation: 'utf8mb4_0900_ai_ci' }
    const columns = [{ name: 'id', kind: 'BIGINT' }, { name: 'nom', kind: 'VARCHAR' }]
    let indexes = []
    let mcp = null
    const rows = [['1', 'Bureau'], ['2', 'Lampe']]
    window.__TAURI_INTERNALS__ = { invoke: async (cmd, payload) => {
      switch (cmd) {
        case 'connect': return { ...payload.input, database: 'atelier', version: '8.0.46', sessionId: 1 }
        case 'list_objects': return { schemas: ['atelier'], objects: [table], routines: [], limited: false }
        case 'table_structure': return {
          fields: columns.map((col, i) => ({ ...col, dataType: i ? 'varchar' : 'bigint', nullable: false, defaultValue: null, extra: '', collation: null, charset: null, comment: '', ordinal: i + 1, primary: i === 0, generated: false })),
          indexes: [{ name: 'PRIMARY', column: 'id', sequence: 1, unique: true, kind: 'BTREE', direction: 'A', prefix: null }, ...indexes],
          ddl: 'CREATE TABLE produits (id BIGINT PRIMARY KEY, nom VARCHAR(100));',
          engine: table.engine, kind: table.kind, collation: table.collation, estimated: 2, writable: true,
        }
        case 'table_page': return {
          columns, rows, keys: [[{ type: 'signed', value: '1' }], [{ type: 'signed', value: '2' }]],
          editable: [[false, true], [false, true]], rowOffset: 0, hasNext: false, clipped: false,
          sql: 'SELECT id, nom FROM atelier.produits', elapsedMs: 1,
        }
        case 'prepare_index': {
          const edit = payload.edit
          const sql = edit.action === 'create' ? 'CREATE INDEX ' + edit.name + ' ON produits (' + edit.parts[0].column + ')' : edit.action === 'rename' ? 'ALTER TABLE produits RENAME INDEX ' + edit.name + ' TO ' + edit.target : 'DROP INDEX ' + edit.name + ' ON produits'
          return { sql, fingerprint: 'fixture' }
        }
        case 'apply_index': {
          if (window.rejectIndex) return { sql: payload.reviewed.sql, elapsedMs: 2, issue: { code: 'indexChanged' } }
          const edit = payload.edit
          if (edit.action === 'create') indexes = edit.parts.map((part, sequence) => ({ name: edit.name, column: part.column, sequence: sequence + 1, unique: false, kind: 'BTREE', direction: part.direction === 'desc' ? 'D' : 'A', prefix: part.prefix }))
          if (edit.action === 'rename') indexes = indexes.map((index) => ({ ...index, name: edit.target }))
          if (edit.action === 'drop') indexes = []
          return { sql: payload.reviewed.sql, elapsedMs: 2, issue: null }
        }
        case 'mcp_profiles': return { profiles: [{ id: 'codex', name: 'Codex', connections: [] }] }
        case 'mcp_profile_token':
          if (payload.id !== 'codex') throw new Error('Wrong MCP profile')
          return 'token-test-only'
        case 'mcp_status': return mcp
        case 'mcp_start': return mcp = { port: payload.port, url: 'http://127.0.0.1:' + payload.port + '/mcp' }
        case 'mcp_stop': mcp = null; return null
        case 'start_query': return 2
        case 'query_status': return { id: 2, revision: 1, state: 'complete', elapsedMs: 3, sets: [{ columns, rowCount: 2, affectedRows: null, clipped: false }], message: null, warning: null, sessionReset: false }
        case 'read_page': return new TextEncoder().encode(JSON.stringify(rows)).buffer
        default: throw new Error('Unexpected mocked command ' + cmd)
      }
    }}
  })
  await page.context().grantPermissions(['clipboard-read', 'clipboard-write'])
  await page.goto('/')
  await page.locator('.connection-sidebar').getByRole('button', { name: 'Nouvelle connexion' }).click()
  await page.getByRole('textbox', { name: 'Nom de la connexion' }).fill('Atelier fictif')
  await page.getByRole('button', { name: 'Se connecter', exact: true }).click()
  await page.getByRole('button', { name: 'produits', exact: true }).click()
  const table = page.locator('.table-browser')
  await table.getByRole('button', { name: 'Structure', exact: true }).click()
  await table.getByRole('button', { name: 'Index', exact: true }).click()
  await table.getByRole('button', { name: 'Nouvel index', exact: true }).click()
  const dialog = page.getByRole('dialog')
  await dialog.getByRole('textbox', { name: 'Nom de l’index' }).fill('idx_nom')
  await dialog.getByRole('combobox', { name: 'Colonne 1' }).selectOption('nom')
  await dialog.getByRole('spinbutton', { name: 'Préfixe' }).fill('10')
  await dialog.getByRole('combobox', { name: 'Ordre' }).selectOption('desc')
  await dialog.getByRole('button', { name: 'Vérifier le SQL' }).click()
  await dialog.getByText('CREATE INDEX idx_nom', { exact: false }).waitFor()
  await page.evaluate(() => { window.rejectIndex = true })
  await dialog.getByRole('button', { name: 'Appliquer', exact: true }).click()
  await expect(dialog.getByRole('alert')).toBeVisible()
  await expect(dialog.getByText('CREATE INDEX idx_nom', { exact: false })).toBeVisible()
  await expect(table.getByRole('row').filter({ hasText: 'idx_nom' })).toHaveCount(0)
  await page.evaluate(() => { window.rejectIndex = false })
  await dialog.getByRole('button', { name: 'Appliquer', exact: true }).click()
  await table.getByRole('row').filter({ hasText: 'idx_nom' }).waitFor()
  await table.getByRole('button', { name: /Renommer l’index · idx_nom/ }).click()
  await dialog.getByRole('textbox', { name: 'Nouveau nom' }).fill('idx_renamed')
  await dialog.getByRole('button', { name: 'Vérifier le SQL' }).click()
  await dialog.getByRole('button', { name: 'Appliquer', exact: true }).click()
  await table.getByRole('button', { name: /Supprimer l’index · idx_renamed/ }).click()
  await dialog.getByRole('button', { name: 'Appliquer', exact: true }).click()
  await table.getByRole('row').filter({ hasText: 'idx_renamed' }).waitFor({ state: 'detached' })
  const log = page.locator('.right-rail').getByRole('button', { name: 'Journal SQL' })
  await log.click()
  assert.equal(await page.locator('.journal-entry').filter({ hasText: 'Modification de structure' }).count(), 4)
  await log.click()

  await page.getByRole('button', { name: 'Réglages', exact: true }).click()
  await page.getByRole('button', { name: 'MCP', exact: true }).click()
  const mcp = page.locator('.mcp-settings')
  await mcp.getByRole('spinbutton', { name: 'Port' }).fill('7519')
  await mcp.getByRole('button', { name: 'Démarrer', exact: true }).click()
  await mcp.getByText('http://127.0.0.1:7519/mcp').waitFor()
  assert.ok(await mcp.getByRole('spinbutton', { name: 'Port' }).isDisabled())
  await mcp.getByRole('button', { name: 'Copier la configuration du profil' }).click()
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toContain('Bearer token-test-only')
  const copied = await page.evaluate(() => navigator.clipboard.readText())
  assert.ok(copied.includes('http://127.0.0.1:7519/mcp') && copied.includes('Bearer token-test-only'))
  assert.ok(copied.includes('[mcp_servers.tablebee_codex]') && copied.includes('claude mcp add-json'))
  assert.ok(copied.includes('Utilise list_profiles puis activate_profile pour ouvrir une des connexions autorisées.'))
  await mcp.getByRole('button', { name: 'Arrêter', exact: true }).click()
  await mcp.getByRole('button', { name: 'Démarrer', exact: true }).waitFor()
  assert.equal(await mcp.getByRole('spinbutton', { name: 'Port' }).inputValue(), '7519')
})
