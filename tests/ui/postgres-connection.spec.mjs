import { expect, test } from './fixtures.mjs'

test('creates a PostgreSQL profile and browses a schema in the connected database', async ({ page }) => {
  await page.addInitScript(() => {
    window.postgresRequests = []
    window.__TAURI_INTERNALS__ = { invoke: async (command, payload) => {
      window.postgresRequests.push({ command, payload })
      switch (command) {
        case 'connect': {
          const { password, ...info } = payload.input
          return { ...info, schema: 'public', version: '18.3', sessionId: 7 }
        }
        case 'list_objects':
          return { schemas: ['public', 'reporting'], objects: [], routines: [], limited: false }
        case 'activate_database': return null
        default: throw new Error(`Unexpected mocked command ${command}`)
      }
    } }
  })

  await page.goto('/')
  await page.locator('.connection-sidebar').getByRole('button', { name: 'Nouvelle connexion', exact: true }).click()
  const dialog = page.locator('.connection-dialog')
  await dialog.getByRole('combobox', { name: 'Moteur' }).selectOption('postgres')
  await expect(dialog.getByRole('heading', { name: 'Connexion PostgreSQL' })).toBeVisible()
  await expect(dialog.getByRole('spinbutton', { name: 'Port' })).toHaveValue('5432')
  await expect(dialog.getByRole('textbox', { name: 'Utilisateur', exact: true })).toHaveValue('postgres')
  await dialog.getByRole('textbox', { name: 'Nom de la connexion' }).fill('Analytics')
  await dialog.getByRole('textbox', { name: 'Nom de la base' }).fill('warehouse')
  await dialog.getByRole('button', { name: 'Se connecter', exact: true }).click()
  await expect(page.locator('.status-bar')).toContainText('PostgreSQL 18.3')

  await page.getByRole('button', { name: 'Schémas', exact: true }).click()
  await page.getByRole('button', { name: 'reporting', exact: true }).click()
  const calls = await page.evaluate(() => window.postgresRequests)
  expect(calls.find(({ command }) => command === 'connect').payload.input).toMatchObject({
    engine: 'postgres', database: 'warehouse', port: 5432, tls: true,
  })
  expect(calls.find(({ command }) => command === 'activate_database').payload).toEqual({ sessionId: 7, schema: 'reporting' })
  expect(calls.filter(({ command }) => command === 'list_objects').map(({ payload }) => payload.schema)).toEqual(['public', 'reporting'])
})
