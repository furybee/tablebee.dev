import assert from 'node:assert/strict'
import { expect, test } from './fixtures.mjs'

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    const col = [{ name: 'id', kind: 'LONG' }, { name: 'nom', kind: 'VARCHAR' }, { name: 'note', kind: 'TEXT' }]
    const table = { schema: 'atelier', name: 'produits', kind: 'BASE TABLE', engine: 'InnoDB', collation: null }
    const objects = [table, { ...table, name: 'familles' }]
    const schemas = ['atelier']
    const standard = { sessionId: 7, name: 'Atelier fictif', host: '127.0.0.1', port: 3306, user: 'root', tls: false, environment: 'local', database: 'atelier', version: '8.0.46' }
    let plan = 0
    let extra
    let relation
    let exportState
    let views = []
    window.calls = []
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: {
      writeText: async (text) => { window.copiedRows = text },
    } })
    let rows = [['1', 'Bureau', '{ "stock": 2 }'], ['2', 'Lampe', 'ancienne']]
    window.__TAURI_INTERNALS__ = { invoke: async (cmd, input) => {
      const payload = JSON.parse(JSON.stringify(input ?? {}))
      window.calls.push({ cmd, payload })
      switch (cmd) {
        case 'connect': return { ...standard, ...payload.input, database: 'atelier' }
        case 'activate_profile': return standard
        case 'activate_database': return null
        case 'list_objects': return { schemas, objects, routines: [{ schema: 'atelier', name: 'actualiser', kind: 'PROCEDURE' }], limited: false }
        case 'database_options': return {
          encodings: ['latin1', 'utf8mb4'],
          collations: [{ name: 'latin1_bin', encoding: 'latin1' }, { name: 'utf8mb4_bin', encoding: 'utf8mb4' }],
        }
        case 'create_database': {
          const { name, encoding, collation } = payload.database
          const sql = ['CREATE DATABASE ' + name, encoding && 'CHARACTER SET ' + encoding, collation && 'COLLATE ' + collation].filter(Boolean).join(' ')
          if (schemas.includes(name)) return { sql, elapsedMs: 1, issue: { code: 'mysqlError', detail: 'Database already exists' } }
          schemas.push(name)
          return { sql, elapsedMs: 1, issue: null }
        }
        case 'browser_columns': return col
        case 'table_structure': return {
          fields: [...col, ...(extra ? [extra] : [])].map((c, i) => ({ ...c, dataType: i === 0 ? 'int' : 'varchar', nullable: i > 0, defaultValue: null, extra: '', collation: null, charset: null, comment: '', ordinal: i + 1, primary: i === 0, generated: false })),
          foreignKeys: relation ? [relation] : [], indexes: [], ddl: 'CREATE TABLE produits (id INT PRIMARY KEY)', engine: 'InnoDB', collation: null, kind: 'BASE TABLE', estimated: 2, writable: true,
        }
        case 'duplicate_row_values': return { nom: 'Bureau', note: '{ \"stock\": 2 }' }
        case 'copy_rows': return '[{"nom":"Bureau","note":"Valeur complète"}]'
        case 'pick_import_csv': return 'id,nom\n10,Avenue\n'.replaceAll('\\n', '\n')
        case 'preview_csv_import': return {
          headers: ['id', 'nom'], mapping: ['id', 'nom'], rowCount: 1, rejected: [],
          rows: [{ id: '10', nom: 'Avenue' }], sample: [{ id: '10', nom: 'Avenue' }],
        }
        case 'list_table_views': return views
        case 'save_table_view':
          views = [...views.filter((view) => view.name !== payload.saved.name), payload.saved]
          return null
        case 'delete_table_view':
          views = views.filter((view) => view.name !== payload.name)
          return null
        case 'table_page': {
          if (window.wideGrid) {
            const columns = Array.from({ length: 36 }, (_, index) => ({ name: `champ_${index + 1}`, kind: 'LONG' }))
            const rows = Array.from({ length: 100 }, (_, index) => columns.map((_, column) => `${index + 1}/${column + 1}`))
            return { columns, rows, keys: [], editable: [], rowOffset: 0, hasNext: false, clipped: false, elapsedMs: 1, sql: 'SELECT * FROM produits' }
          }
          const { columns, page, perPage, filters } = payload.request
          const visible = columns.length ? col.filter(({ name }) => columns.includes(name)) : col
          const matches = rows.filter((row) => filters.every((filter) => row[col.findIndex(({ name }) => name === filter.column)]?.includes(filter.value)))
          return {
            columns: visible,
            rows: matches.map((row) => visible.map((column) => row[col.indexOf(column)])),
            keys: matches.map(([value]) => [{ type: 'int', value }]),
            editable: matches.map(() => visible.map(({ name }) => name !== 'id')),
            rowOffset: page * perPage, hasNext: page === 0, clipped: false, elapsedMs: 1,
            sql: 'SELECT id, nom, note FROM produits',
          }
        }
        case 'apply_table_changes': {
          if (!window.acceptChanges) throw { code: 'changeConflict' }
          for (const { change } of payload.changes) {
            if (change.action === 'delete') rows = rows.filter(([id]) => id !== change.key[0].value)
            if (change.action === 'update') {
              const row = rows.find(([id]) => id === change.key[0].value)
              row[col.findIndex(({ name }) => name === change.column)] = change.value
            }
          }
          return { statements: ['UPDATE produits SET nom = ?'], elapsedMs: 1 }
        }
        case 'routine_definition': return { sql: 'CREATE PROCEDURE actualiser() SELECT 1' }
        case 'prepare_schema': {
          const edit = payload.edit
          const sql = edit.action === 'createTable' ? 'CREATE TABLE atelier.' + payload.table.name : 'ALTER TABLE atelier.produits ' + edit.action
          return { sql, fingerprint: 'fixture' }
        }
        case 'apply_schema': {
          const edit = payload.edit
          if (edit.action === 'createTable') objects.push({ ...table, name: payload.table.name })
          if (edit.action === 'addColumn') extra = { name: edit.column.name, kind: edit.column.dataType }
          if (edit.action === 'addForeignKey') relation = { name: edit.name, column: edit.columns[0], position: 1, referencedSchema: edit.referencedTable.schema, referencedTable: edit.referencedTable.name, referencedColumn: edit.referencedColumns[0], onDelete: 'RESTRICT', onUpdate: 'RESTRICT' }
          return { sql: payload.reviewed.sql, elapsedMs: 1, issue: null }
        }
        case 'prepare_table_action': {
          const qualified = '`' + payload.table.schema + '`.`' + payload.table.name + '`'
          const sql = payload.edit.action === 'drop' ? 'DROP TABLE ' + qualified
            : payload.edit.action === 'truncate' ? 'TRUNCATE TABLE ' + qualified
            : 'CREATE TABLE ' + payload.edit.name + ' AS SELECT * FROM ' + qualified
          return { sql, fingerprint: 'fixture' }
        }
        case 'apply_table_action': {
          if (payload.edit.action === 'drop') objects.splice(objects.findIndex(({ name }) => name === payload.table.name), 1)
          if (payload.edit.action === 'clone') objects.push({ ...table, name: payload.edit.name })
          return { sql: payload.reviewed.sql, elapsedMs: 1, issue: null }
        }
        case 'export_csv': return exportState = { id: 'fixture', state: 'running', rows: 0, containsPreviews: false, issue: null }
        case 'export_status': return { ...exportState, state: 'complete', rows: 2 }
        case 'explain_query': return { query_block: { table: { table_name: 'produits', key: plan++ ? 'idx_alt' : 'PRIMARY', access_type: 'ref', rows_examined_per_scan: 1 } } }
        case 'start_query': return 2
        case 'query_status': return { id: 2, revision: 1, state: 'complete', elapsedMs: 3, sets: [{ columns: col, rowCount: 2, affectedRows: null, clipped: false }], message: null, warning: null, sessionReset: false }
        case 'read_page': return new TextEncoder().encode(JSON.stringify(rows)).buffer
        default: throw new Error('Unexpected mocked command ' + cmd)
      }
    }}
  })
  await page.goto('/')
  await page.locator('.connection-sidebar').getByRole('button', { name: 'Nouvelle connexion' }).click()
  const connection = page.getByRole('dialog', { name: 'Connexion MySQL' })
  await connection.getByRole('textbox', { name: 'Nom de la connexion' }).fill('Atelier fictif')
  await connection.getByRole('checkbox', { name: 'Tunnel SSH' }).check()
  await connection.getByRole('textbox', { name: 'Hôte SSH' }).fill('bastion.test')
  await connection.getByRole('textbox', { name: 'Utilisateur SSH' }).fill('fixture')
  await connection.getByRole('checkbox', { name: 'Lecture seule' }).check()
  await connection.getByRole('checkbox', { name: 'Lecture seule' }).uncheck()
  await connection.getByRole('button', { name: 'Se connecter', exact: true }).click()
  await page.getByRole('button', { name: 'produits', exact: true }).click()
})

test('creates a database with compatible defaults and records the statement', async ({ page }) => {
  const create = page.getByRole('button', { name: 'Nouvelle base de données', exact: true })
  await create.click()
  const modal = page.getByRole('dialog', { name: 'Nouvelle base de données' })
  const name = modal.getByRole('textbox', { name: 'Nom de la base' })
  const submit = modal.getByRole('button', { name: 'Créer la base' })
  await expect(name).toBeFocused()
  await expect(submit).toBeDisabled()
  const encoding = modal.getByRole('combobox', { name: 'Encodage' })
  const collation = modal.getByRole('combobox', { name: 'Collation' })
  await encoding.selectOption('latin1')
  await collation.selectOption('latin1_bin')
  await encoding.selectOption('utf8mb4')
  await expect(collation).toHaveValue('')
  await expect(collation.locator('option')).toHaveText(['Défaut', 'utf8mb4_bin'])
  await collation.selectOption('utf8mb4_bin')

  await name.fill('atelier')
  await submit.click()
  await expect(modal.getByRole('alert')).toContainText('Database already exists')
  await name.fill('facturation')
  await submit.click()
  await expect(modal).toBeHidden()
  await expect(page.getByRole('button', { name: 'facturation', exact: true })).toBeVisible()
  await expect(page.getByRole('status').filter({ hasText: 'Base « facturation » créée.' })).toBeVisible()
  await page.getByRole('button', { name: 'Journal SQL', exact: true }).click()
  await expect(page.getByText('CREATE DATABASE facturation CHARACTER SET utf8mb4 COLLATE utf8mb4_bin', { exact: true })).toBeVisible()
})

test('inspects rows in a searchable, resizable right pane', async ({ page }) => {
  const table = page.locator('.table-browser')
  const grid = table.getByRole('grid')

  const rail = page.locator('.right-rail')
  const toggleDetails = rail.getByRole('button', { name: 'Détails de la ligne' })
  const details = page.locator('#row-details-panel')
  await toggleDetails.click()
  await details.getByText('Sélectionnez une ligne dans la grille.').waitFor()
  await grid.getByRole('rowheader', { name: '1', exact: true }).click()
  await details.getByText('Ligne 1', { exact: true }).waitFor()
  await details.getByText('Bureau', { exact: true }).waitFor()
  const defaultBox = await details.boundingBox()
  assert.ok(defaultBox && defaultBox.width > 145)
  assert.ok(defaultBox.x > (await grid.boundingBox()).x)
  const splitter = page.locator('.main-split > .splitpanes__splitter').last()
  const handle = await splitter.boundingBox()
  await page.mouse.move(handle.x + handle.width / 2, handle.y + 130)
  await page.mouse.down()
  await page.mouse.move(handle.x - 26, handle.y + 130, { steps: 4 })
  await page.mouse.up()
  assert.ok((await details.boundingBox()).width > defaultBox.width + 10)
  await page.mouse.move(handle.x - 26, handle.y + 130)
  await page.mouse.down()
  await page.mouse.move(handle.x + handle.width / 2, handle.y + 130, { steps: 4 })
  await page.mouse.up()
  await details.getByRole('searchbox', { name: 'Filtrer les champs' }).fill('NOTE')
  assert.equal(await details.locator('dt').count(), 1)
  await details.getByRole('button', { name: 'Inspecter le champ note' }).click()
  await table.locator('.cell-inspector-value').getByText(/"stock": 2/).waitFor()
  await table.locator('.cell-inspector').getByRole('button', { name: 'Fermer' }).click()
  await details.getByRole('searchbox').clear()
  await grid.getByRole('rowheader', { name: '1', exact: true }).click()
  await page.keyboard.press('ArrowDown')
  await details.getByText('Ligne 2', { exact: true }).waitFor()
  await details.getByText('Lampe', { exact: true }).waitFor()
  await rail.getByRole('button', { name: 'Modifications', exact: true }).click()
  await page.locator('.changes-panel').waitFor()
  await details.waitFor({ state: 'detached' })
  await toggleDetails.click()
  await details.getByText('Lampe', { exact: true }).waitFor()
  await details.getByRole('button', { name: 'Fermer' }).click()
  assert.equal(await toggleDetails.getAttribute('aria-expanded'), 'false')
  await grid.getByRole('rowheader', { name: '1', exact: true }).click()
  await details.waitFor({ state: 'detached' })
  await toggleDetails.click()
  await details.getByText('Bureau', { exact: true }).waitFor()
  await toggleDetails.click()
})

test('copies, pastes and undoes a range, duplicates a row and exports CSV', async ({ page }) => {
  const table = page.locator('.table-browser')
  const grid = table.getByRole('grid')
  await grid.getByText('Bureau', { exact: true }).click()
  await grid.getByText('ancienne', { exact: true }).click({ modifiers: ['Shift'] })
  assert.equal(await grid.locator('[aria-selected="true"]').count(), 4)
  const copied = await grid.evaluate((element) => {
    const clipboardData = new DataTransfer()
    element.dispatchEvent(new ClipboardEvent('copy', { bubbles: true, cancelable: true, clipboardData }))
    return clipboardData.getData('text/plain')
  })
  assert.equal(copied, 'Bureau\t"{ ""stock"": 2 }"\nLampe\tancienne')
  await grid.evaluate((element) => {
    const clipboardData = new DataTransfer()
    clipboardData.setData('text/plain', 'Chaise\tNeuf\nApplique\tOccasion')
    element.dispatchEvent(new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData }))
  })
  await grid.getByText('Chaise').waitFor()
  await page.locator('.changes-panel').getByText('Modifications (4)').waitFor()
  await page.locator('.changes-panel').getByRole('button', { name: 'Annuler la dernière modification' }).click()
  await grid.getByText('Bureau').waitFor()
  await page.locator('.changes-panel').getByRole('button', { name: 'Fermer' }).click()

  await grid.getByText('{ "stock": 2 }', { exact: true }).click()
  await table.getByRole('button', { name: 'Inspecter la cellule' }).click()
  await table.locator('.cell-inspector-value').getByText(/"stock": 2/).waitFor()
  await table.locator('.cell-inspector').getByRole('button', { name: 'Fermer' }).click()

  await grid.getByText('Bureau', { exact: true }).click()
  await table.getByRole('button', { name: 'Dupliquer la ligne' }).click()
  const duplicate = page.getByRole('dialog', { name: 'Dupliquer la ligne' })
  assert.equal(await duplicate.getByLabel(/^nom/).inputValue(), 'Bureau')
  assert.equal(await duplicate.getByLabel(/^id/).inputValue(), '')
  await duplicate.getByLabel(/^id/).fill('3')
  await duplicate.getByRole('button', { name: 'Préparer l’ajout' }).click()
  await page.locator('.changes-panel').getByText('Modifications (1)').waitFor()
  await page.locator('.changes-panel').getByRole('button', { name: 'Annuler la dernière modification' }).click()
  await page.locator('.changes-panel').getByRole('button', { name: 'Fermer' }).click()

  await expect(table.getByRole('button', { name: 'Exporter la table' })).toHaveCount(0)
  await page.getByRole('button', { name: 'produits', exact: true }).click({ button: 'right' })
  await page.getByRole('menuitem', { name: 'Exporter la table' }).click()
  await page.getByRole('dialog', { name: 'Exporter la table' }).getByRole('button', { name: 'Exporter', exact: true }).click()
  await page.getByText('Export terminé · 2 lignes').waitFor()
})

test('copies full row data, stages a CSV import, recalls a view and requests a dump', async ({ page }) => {
  const table = page.locator('.table-browser')
  await table.getByRole('gridcell', { name: 'Bureau' }).click({ button: 'right' })
  await page.getByRole('button', { name: 'Copier en JSON' }).click()
  await expect.poll(() => page.evaluate(() => window.copiedRows)).toContain('Valeur complète')
  const copy = await page.evaluate(() => window.calls.find(({ cmd }) => cmd === 'copy_rows'))
  expect(copy.payload.input.keys).toEqual([[{ type: 'int', value: '1' }]])

  await expect(table.getByRole('button', { name: 'Importer un CSV' })).toHaveCount(0)
  await page.getByRole('button', { name: 'produits', exact: true }).click({ button: 'right' })
  await page.getByRole('menuitem', { name: 'Importer un CSV' }).click()
  const importModal = page.getByRole('dialog', { name: 'Importer un CSV' })
  await importModal.getByRole('button', { name: 'Choisir un fichier CSV' }).click()
  await expect(importModal.getByText('Avenue', { exact: true })).toBeVisible()
  await importModal.getByRole('button', { name: 'Préparer les insertions' }).click()
  await expect(page.locator('.changes-panel')).toContainText('Modifications (1)')

  await table.getByRole('button', { name: 'Vues enregistrées' }).click()
  const saved = page.getByRole('dialog', { name: 'Vues enregistrées' })
  await saved.getByRole('textbox', { name: 'Nom de la vue' }).fill('Facturation')
  await saved.getByRole('button', { name: 'Enregistrer la vue' }).click()
  await saved.getByRole('button', { name: 'Facturation', exact: true }).click()
  await expect(saved).toBeHidden()

  await page.getByRole('button', { name: 'Bases de données', exact: true }).click()
  await page.getByRole('button', { name: 'Exporter la base', exact: true }).click()
  const dump = page.getByRole('dialog', { name: 'Exporter la base' })
  await dump.getByRole('button', { name: 'Exporter', exact: true }).click()
  await expect.poll(() => page.evaluate(() => window.calls.find(({ cmd }) => cmd === 'export_csv')?.payload.source))
    .toMatchObject({ kind: 'dump', database: 'atelier', tables: [], mode: 'both' })
})

test('opens table actions with the keyboard and keeps transfers on the clicked table', async ({ page }) => {
  const sidebar = page.locator('.sidebar')
  const other = sidebar.getByRole('button', { name: 'familles', exact: true })
  await other.focus()
  await page.keyboard.press('Shift+F10')
  const menu = page.getByRole('menu', { name: 'Actions pour familles' })
  await expect(menu.getByRole('menuitem', { name: 'Ouvrir dans un nouvel onglet' })).toBeFocused()
  await page.keyboard.press('ArrowDown')
  await expect(menu.getByRole('menuitem', { name: 'Ouvrir la structure' })).toBeFocused()
  await page.keyboard.press('Escape')
  await expect(other).toBeFocused()

  await other.click({ button: 'right' })
  await menu.getByRole('menuitem', { name: 'Copier le nom' }).click()
  await expect.poll(() => page.evaluate(() => window.copiedRows)).toBe('familles')
  await other.click({ button: 'right' })
  await menu.getByRole('menuitem', { name: 'Exporter la table' }).click()
  const exportDialog = page.getByRole('dialog', { name: 'Exporter la table' })
  await expect(exportDialog.getByText('familles', { exact: true })).toBeVisible()
  await exportDialog.getByText('SQL', { exact: true }).click()
  const drop = exportDialog.getByRole('checkbox', { name: 'Inclure DROP IF EXISTS' })
  const structure = exportDialog.getByRole('checkbox', { name: 'Structure', exact: true })
  const data = exportDialog.getByRole('checkbox', { name: 'Données', exact: true })
  const submit = exportDialog.getByRole('button', { name: 'Exporter', exact: true })
  await expect(drop).not.toBeChecked()
  await expect(structure).toBeChecked()
  await expect(data).toBeChecked()
  await drop.check()
  await structure.uncheck()
  await expect(submit).toBeDisabled()
  await data.uncheck()
  await submit.click()
  await expect.poll(() => page.evaluate(() => window.calls.find(({ cmd }) => cmd === 'export_csv')?.payload.source))
    .toMatchObject({ kind: 'sqlTable', request: { table: { schema: 'atelier', name: 'familles' } }, dropExisting: true, mode: null })
  await expect(page.getByRole('tab', { name: 'produits', exact: true })).toHaveAttribute('aria-selected', 'true')
  await expect(page.getByText('Export terminé · 2 lignes')).toBeVisible()

  await other.click({ button: 'right' })
  await menu.getByRole('menuitem', { name: 'Exporter la table' }).click()
  await exportDialog.getByText('JSON', { exact: true }).click()
  await submit.click()
  await expect.poll(() => page.evaluate(() => window.calls.filter(({ cmd }) => cmd === 'export_csv').at(-1)?.payload.source))
    .toMatchObject({ kind: 'jsonTable', request: { table: { schema: 'atelier', name: 'familles' } } })
})

test('opens a table structure, pins a table and reviews destructive actions', async ({ page }) => {
  const sidebar = page.locator('.sidebar')
  const row = sidebar.getByRole('button', { name: 'produits', exact: true })
  const select = async (label) => {
    await row.click({ button: 'right' })
    await page.getByRole('menuitem', { name: label, exact: true }).click()
  }
  await select('Ouvrir la structure')
  await expect(page.locator('.structure-view .metadata-table')).toBeVisible()
  await select('Afficher le diagramme')
  await expect(page.locator('.relation-source')).toContainText('atelier.produits')
  await select('Épingler en haut')
  await expect(sidebar.locator('.object-list .object-button').first()).toHaveText('produits')

  await select('Cloner la table…')
  const clone = page.getByRole('dialog', { name: 'Cloner la table…' })
  await clone.getByRole('textbox', { name: 'Nom du clone' }).fill('produits_copie')
  await clone.getByRole('button', { name: 'Vérifier avant l’envoi' }).click()
  await expect(clone.locator('.review-sql')).toContainText('CREATE TABLE produits_copie')
  await clone.getByRole('button', { name: 'Annuler' }).click()
  expect(await page.evaluate(() => window.calls.filter(({ cmd }) => cmd === 'apply_table_action'))).toHaveLength(0)

  await select('Supprimer…')
  const confirm = page.getByRole('dialog', { name: 'Supprimer…' })
  await expect(confirm.locator('.review-sql')).toContainText('DROP TABLE')
  await confirm.getByRole('button', { name: 'Confirmer l’exécution' }).click()
  await expect(row).toHaveCount(0)
  await expect(page.getByRole('tab', { name: 'produits', exact: true })).toHaveCount(0)
  await page.locator('.right-rail').getByRole('button', { name: 'Journal SQL' }).click()
  await expect(page.locator('.journal-entry').filter({ hasText: 'DROP TABLE' })).toBeVisible()
})

test('preserves drafts after a conflict and refreshes the grid after applying them', async ({ page }) => {
  const table = page.locator('.table-browser')
  const grid = table.getByRole('grid')
  const changes = page.getByRole('complementary', { name: 'Modifications', exact: true })
  const edit = async (before, after) => {
    await grid.getByText(before, { exact: true }).dblclick()
    const dialog = page.getByRole('dialog', { name: 'Modifier nom' })
    await dialog.getByRole('textbox').fill(after)
    await dialog.getByRole('button', { name: 'Préparer la modification' }).click()
  }
  await edit('Bureau', 'Table')
  await changes.getByRole('button', { name: 'Fermer' }).click()
  const tableTab = page.getByRole('tab', { name: 'produits Modifications', exact: true })
  await page.getByRole('button', { name: 'Fermer produits', exact: true }).click()
  await expect(tableTab).toHaveAttribute('aria-selected', 'true')
  await expect(changes.getByText('Modifications (1)')).toBeVisible()
  await edit('Table', 'Chaise')
  await expect(changes.getByText('Modifications (1)')).toBeVisible()
  await expect(changes.getByText('Bureau', { exact: true })).toBeVisible()
  await edit('Chaise', 'Bureau')
  await expect(changes.getByText('Modifications (0)')).toBeVisible()
  await edit('Bureau', 'Chaise')
  await grid.getByText('Lampe', { exact: true }).click()
  await table.getByRole('button', { name: 'Préparer la suppression' }).click()
  await expect(changes.getByText('Modifications (2)')).toBeVisible()
  const countWrites = () => page.evaluate(() => window.calls.filter(({ cmd }) => cmd === 'apply_table_changes').length)
  expect(await countWrites()).toBe(0)
  const apply = changes.getByRole('button', { name: 'Appliquer les modifications' })
  await apply.click()
  await expect(changes.getByRole('alert')).toContainText('Les modifications restent en attente.')
  await expect(changes.getByText('Modifications (2)')).toBeVisible()
  await page.evaluate(() => { window.acceptChanges = true })
  await apply.click()
  await expect(changes.getByText('Modifications appliquées.')).toBeVisible()
  await expect(grid.getByText('Chaise', { exact: true })).toBeVisible()
  await expect(grid.getByText('Lampe', { exact: true })).toHaveCount(0)
  expect(await countWrites()).toBe(2)
  await page.locator('.right-rail').getByRole('button', { name: 'Journal SQL' }).click()
  await expect(page.locator('.journal-entry').filter({ hasText: 'Écriture de table' })).toContainText('UPDATE produits SET nom = ?')
})

test('sends table filters, sort, visible columns and pagination to the backend', async ({ page }) => {
  const table = page.locator('.table-browser')
  const lastRequest = () => page.evaluate(() => window.calls.filter(({ cmd }) => cmd === 'table_page').at(-1)?.payload.request)
  await table.getByRole('button', { name: 'Filtres', exact: true }).click()
  const filters = table.getByRole('form', { name: 'Filtres' })
  await filters.getByRole('combobox', { name: 'Colonne', exact: true }).selectOption('nom')
  await filters.getByRole('combobox', { name: 'Opérateur du filtre' }).selectOption('contains')
  await filters.getByRole('textbox', { name: 'Valeur du filtre' }).fill('Lampe')
  await table.getByRole('button', { name: 'Appliquer les filtres' }).click()
  await expect(table.getByRole('grid').getByText('Bureau', { exact: true })).toHaveCount(0)
  await table.getByRole('button', { name: 'Trier par nom' }).click()
  await table.getByRole('combobox', { name: 'Lignes par page' }).selectOption('25')
  await table.locator('.columns-popover').locator('..').locator('summary').click()
  await table.getByRole('checkbox', { name: 'note', exact: true }).uncheck()
  await table.locator('.columns-popover').locator('..').locator('summary').click()
  await table.getByRole('button', { name: 'Page suivante' }).click()
  await expect.poll(lastRequest).toMatchObject({
    filters: [{ column: 'nom', operator: 'contains', value: 'Lampe', second: '' }],
    columns: ['id', 'nom'],
    sort: { column: 'nom', direction: 'asc' },
    perPage: 25,
    page: 1,
  })
})

test('virtualizes both axes of a wide result grid while keeping row and column coordinates', async ({ page }) => {
  const table = page.locator('.table-browser')
  const grid = table.getByRole('grid')
  await page.evaluate(() => { window.wideGrid = true })
  await table.locator('.table-read-actions .btn-primary').click()
  await expect(grid).toHaveAttribute('aria-rowcount', '101')
  await expect(grid).toHaveAttribute('aria-colcount', '37')
  await expect(grid.getByRole('gridcell', { name: '1/1', exact: true })).toBeVisible()
  expect(await grid.getByRole('gridcell').count()).toBeLessThan(400)
  await grid.evaluate((element) => { element.scrollTo(element.scrollWidth, element.scrollHeight) })
  const last = grid.getByRole('gridcell', { name: '100/36', exact: true })
  await expect(last).toBeVisible()
  await expect(last).toHaveAttribute('aria-colindex', '37')
  await expect(grid.getByRole('row').last()).toHaveAttribute('aria-rowindex', '101')
  await expect(grid.getByRole('gridcell', { name: '1/1', exact: true })).toHaveCount(0)
})

test('opens and formats the definition of a stored routine', async ({ page }) => {
  await page.getByRole('button', { name: 'Routines', exact: true }).click()
  await page.getByRole('searchbox').fill('actu')
  await page.getByRole('button', { name: /actualiser.*Procédure/ }).click()
  await expect(page.getByRole('tab', { name: 'actualiser' })).toHaveAttribute('aria-selected', 'true')
  const routine = page.locator('.routine-tab')
  await expect(routine.locator('.ace_line').first()).toContainText('CREATE PROCEDURE actualiser() SELECT 1')
  await routine.getByRole('button', { name: 'Formater', exact: true }).click()
  await expect(routine.locator('.ace_line').first()).toContainText('CREATE PROCEDURE')
  const request = await page.evaluate(() => window.calls.find(({ cmd }) => cmd === 'routine_definition').payload)
  expect(request).toMatchObject({ routine: { schema: 'atelier', name: 'actualiser', kind: 'PROCEDURE' } })
})

test('reviews and applies new columns, foreign keys and tables', async ({ page }) => {
  const table = page.locator('.table-browser')
  await table.getByRole('button', { name: 'Structure', exact: true }).click()
  await table.getByRole('button', { name: 'Ajouter une colonne' }).click()
  let form = page.getByRole('dialog', { name: 'Ajouter une colonne' })
  await form.getByRole('textbox', { name: 'Colonne', exact: true }).fill('extra')
  await form.getByRole('button', { name: 'Vérifier le SQL' }).click()
  await form.getByRole('button', { name: 'Appliquer', exact: true }).click()
  await table.getByRole('row').filter({ hasText: 'extra' }).waitFor()
  await table.getByRole('button', { name: 'Clés étrangères' }).click()
  await table.getByRole('button', { name: 'Ajouter une clé étrangère' }).click()
  form = page.getByRole('dialog', { name: 'Ajouter une clé étrangère' })
  await form.getByRole('textbox', { name: 'Nom', exact: true }).fill('fk_famille')
  await form.getByRole('textbox', { name: 'Table référencée' }).fill('familles')
  await form.getByLabel('Colonne référencée').fill('id')
  await form.getByRole('button', { name: 'Vérifier le SQL' }).click()
  await form.getByRole('button', { name: 'Appliquer', exact: true }).click()
  await table.getByText('fk_famille').waitFor()
  await page.getByRole('button', { name: 'Nouvelle table' }).click()
  form = page.getByRole('dialog', { name: 'Nouvelle table' })
  await form.getByRole('textbox', { name: 'Nom de la table' }).fill('nouvelle')
  await form.getByRole('button', { name: 'Vérifier le SQL' }).click()
  await form.getByRole('button', { name: 'Appliquer', exact: true }).click()
  await page.getByRole('tab', { name: 'nouvelle' }).waitFor()
})

test('restores a saved query and compares execution plans with named parameters', async ({ page }) => {
  const rail = page.locator('.right-rail')
  const toggleDetails = rail.getByRole('button', { name: 'Détails de la ligne' })
  const details = page.locator('#row-details-panel')
  await page.getByRole('button', { name: 'Nouvelle requête' }).click()
  const input = page.locator('.ace_text-input')
  await input.focus()
  await page.keyboard.insertText('SELECT :date_debut AS exemple')
  await page.getByRole('button', { name: 'Requêtes enregistrées' }).click()
  const favorites = page.getByRole('dialog', { name: 'Requêtes enregistrées' })
  await favorites.getByRole('textbox', { name: 'Nom de la requête' }).fill('Requête paramétrée')
  await favorites.getByRole('button', { name: 'Enregistrer la requête' }).click()
  await favorites.getByRole('button', { name: 'Requête paramétrée', exact: true }).click()
  await page.getByRole('tab', { name: 'Requête paramétrée' }).waitFor()
  const run = page.locator('.editor-toolbar').getByRole('button', { name: /^Exécuter/ })
  await run.click()
  let params = page.getByRole('dialog', { name: 'Paramètres de la requête' })
  await params.getByRole('textbox', { name: ':date_debut' }).fill('2026-01-01')
  await params.getByRole('button', { name: 'Confirmer l’exécution' }).click()
  await page.locator('.result-panel').getByText('Bureau').waitFor()
  const calls = await page.evaluate(() => window.calls)
  const runCall = calls.find(({ cmd }) => cmd === 'start_query')
  assert.deepEqual(runCall.payload.parameters, { date_debut: '2026-01-01' })
  await page.getByRole('button', { name: 'Exporter le résultat reçu' }).click()
  await expect(page.getByText('Export terminé · 2 lignes')).toBeVisible()
  const exportRequest = await page.evaluate(() => window.calls.find(({ cmd }) => cmd === 'export_csv').payload)
  expect(exportRequest.source).toEqual({ kind: 'cached', id: 2, set: 0 })

  await toggleDetails.click()
  const resultsGrid = page.locator('.result-panel').getByRole('grid')
  await resultsGrid.getByRole('rowheader', { name: '2', exact: true }).click()
  await details.getByText('Lampe', { exact: true }).waitFor()
  await page.getByRole('button', { name: 'Nouvelle requête' }).click()
  await details.getByText('Sélectionnez une ligne dans la grille.').waitFor()
  await page.getByRole('tab', { name: 'Requête paramétrée' }).click()
  await details.getByText('Sélectionnez une ligne dans la grille.').waitFor()
  await resultsGrid.getByRole('rowheader', { name: '1', exact: true }).click()
  await details.getByText('Bureau', { exact: true }).waitFor()
  await toggleDetails.click()
  await expect(details).toBeHidden()

  assert.ok(calls.find(({ cmd }) => cmd === 'connect').payload.input.ssh.host === 'bastion.test')
  for (let plan = 0; plan < 2; plan++) {
    await page.locator('.run-options').click()
    const planCommand = page.locator('.run-menu').getByRole('button', { name: 'Plan d’exécution' })
    await expect(planCommand).toBeVisible()
    await planCommand.click()
    params = page.getByRole('dialog', { name: 'Paramètres de la requête' })
    await params.getByRole('textbox', { name: ':date_debut' }).fill('2026-01-01')
    await params.getByRole('button', { name: 'Confirmer l’exécution' }).click()
    const explain = page.getByRole('dialog', { name: plan ? 'Comparaison des plans' : 'Plan d’exécution' })
    await explain.getByText(plan ? 'idx_alt' : 'PRIMARY').waitFor()
    if (plan) await explain.getByText('PRIMARY').waitFor()
    await explain.getByRole('button', { name: 'Fermer' }).click()
  }
  await page.waitForFunction(() => localStorage.getItem('tablebee.workspaces')?.includes('Requête paramétrée'))
  await page.reload()
  await page.locator('.connection-sidebar').getByRole('button', { name: /^Atelier fictif/ }).click()
  await page.getByRole('tab', { name: 'Requête paramétrée' }).waitFor()
  await page.getByRole('tab', { name: 'produits' }).waitFor()
})

test('restores the selected tab without persisting SQL that contains credentials', async ({ page }) => {
  const newQuery = page.getByRole('button', { name: 'Nouvelle requête' })
  const editor = page.locator('.ace_text-input')
  await newQuery.click()
  await editor.focus()
  await page.keyboard.insertText('SELECT 314159 AS repere')
  const savedQuery = page.getByRole('tab', { selected: true })
  const savedLabel = await savedQuery.innerText()

  await newQuery.click()
  await editor.focus()
  await page.keyboard.insertText("CREATE USER 'fixture'@'localhost' IDENTIFIED BY 'synthetic-password'")
  await expect(page.locator('.ace_line').getByText(/synthetic-password/)).toBeVisible()
  await page.getByRole('tab', { name: savedLabel, exact: true }).click()
  await expect.poll(() => page.evaluate(() => {
    const records = JSON.parse(localStorage.getItem('tablebee.workspaces') ?? '{}')
    return Object.values(records).find((workspace) => workspace.tabs[workspace.selected]?.sql?.includes('314159'))
  })).toMatchObject({
    selected: 2,
    schema: 'atelier',
    tabs: [
      { kind: 'sql' },
      { kind: 'table', table: { name: 'produits' } },
      { kind: 'sql', sql: 'SELECT 314159 AS repere' },
    ],
  })
  expect(await page.evaluate(() => localStorage.getItem('tablebee.workspaces'))).not.toContain('synthetic-password')
  await page.reload()
  await page.locator('.connection-sidebar').getByRole('button', { name: /^Atelier fictif/ }).click()
  await expect(page.locator('.ace_line').getByText(/314159/)).toBeVisible()
  await expect(page.getByRole('tab', { selected: true })).toHaveText(/Requête/)
})
