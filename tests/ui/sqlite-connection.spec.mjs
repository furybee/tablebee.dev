import { expect, test } from './fixtures.mjs'

test('opens a SQLite file in read-only mode and reconnects from its saved profile', async ({ page }) => {
  await page.addInitScript(() => {
    window.sqliteRequests = []
    window.__TAURI_INTERNALS__ = { invoke: async (command, payload) => {
      window.sqliteRequests.push({ command, payload })
      switch (command) {
        case 'pick_sqlite_file': return payload.create ? '/tmp/new.sqlite' : '/tmp/warehouse.sqlite'
        case 'test_connection': return '3.50.0'
        case 'connect': {
          const { password, createFile, ...info } = payload.input
          return { ...info, schema: 'main', version: '3.50.0', sessionId: 7 }
        }
        case 'activate_profile': return null
        case 'list_objects':
          return { schemas: ['main'], objects: [{ schema: 'main', name: 'orders', kind: 'BASE TABLE' }], routines: [], limited: false }
        default: throw new Error(`Unexpected mocked command ${command}`)
      }
    } }
  })

  await page.goto('/')
  const connections = page.locator('.connection-sidebar')
  const dialog = page.locator('.connection-dialog')
  await connections.getByRole('button', { name: 'Nouvelle connexion', exact: true }).click()
  await dialog.getByRole('combobox', { name: 'Moteur' }).selectOption('sqlite')
  await expect(dialog.getByRole('heading', { name: 'Connexion SQLite' })).toBeVisible()
  await expect(dialog.locator('input[name=host]')).toBeHidden()
  await expect(dialog.getByRole('textbox', { name: 'Utilisateur', exact: true })).toBeHidden()
  await dialog.getByRole('button', { name: 'Parcourir', exact: true }).click()
  await expect(dialog.getByRole('textbox', { name: 'Fichier de base de données' })).toHaveValue('/tmp/warehouse.sqlite')
  await dialog.getByRole('checkbox', { name: 'Lecture seule' }).check()
  await dialog.getByRole('button', { name: 'Tester', exact: true }).click()
  await expect(dialog.getByRole('status')).toContainText('SQLite 3.50.0')
  await dialog.getByRole('button', { name: 'Ouvrir', exact: true }).click()
  await expect(page.getByRole('button', { name: 'orders', exact: true })).toBeVisible()
  await expect(page.locator('.status-bar')).toContainText('/tmp/warehouse.sqlite')
  await expect(page.getByRole('button', { name: 'Routines', exact: true })).toBeHidden()

  await page.reload()
  await connections.getByRole('button', { name: 'warehouse.sqlite Local', exact: true }).click()
  await expect(page.locator('.status-bar')).toContainText('SQLite 3.50.0')
  const calls = await page.evaluate(() => window.sqliteRequests)
  expect(calls.find(({ command }) => command === 'connect').payload.input).toMatchObject({
    engine: 'sqlite', database: '/tmp/warehouse.sqlite', readOnly: true, tls: false,
  })

  await page.getByRole('button', { name: 'Connexions', exact: true }).click()
  await connections.getByRole('button', { name: 'Nouvelle connexion', exact: true }).click()
  await dialog.getByRole('combobox', { name: 'Moteur' }).selectOption('sqlite')
  await dialog.getByRole('button', { name: 'Nouveau fichier…' }).click()
  await expect(dialog.getByRole('button', { name: 'Tester', exact: true })).toBeHidden()
  await dialog.getByRole('button', { name: 'Créer et ouvrir', exact: true }).click()
  await expect(page.locator('.status-bar')).toContainText('/tmp/new.sqlite')
  const created = await page.evaluate(() => window.sqliteRequests.filter(({ command }) => command === 'connect').at(-1).payload.input)
  expect(created).toMatchObject({ database: '/tmp/new.sqlite', createFile: true, readOnly: false })
})
