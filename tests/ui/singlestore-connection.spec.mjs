import { expect, test } from './fixtures.mjs'

test('tests and reopens a SingleStore profile with its TLS certificate', async ({ page }) => {
  await page.addInitScript(() => {
    window.connectionRequests = []
    window.__TAURI_INTERNALS__ = { invoke: async (command, payload) => {
      switch (command) {
        case 'pick_tls_ca': return '/certificates/singlestore_bundle.pem'
        case 'test_connection':
          window.connectionRequests.push(payload.input)
          return '9.1.1'
        case 'connect': {
          window.connectionRequests.push(payload.input)
          const { password, ...info } = payload.input
          return { ...info, version: '9.1.1', sessionId: 7 }
        }
        case 'list_objects': return { schemas: ['reporting'], objects: [], routines: [], limited: false }
        case 'activate_profile': return null
        default: throw new Error(`Unexpected mocked command ${command}`)
      }
    } }
  })

  await page.goto('/')
  const sidebar = page.locator('.connection-sidebar')
  await sidebar.getByRole('button', { name: 'Nouvelle connexion', exact: true }).click()
  const dialog = page.locator('.connection-dialog')
  const engine = dialog.getByRole('combobox', { name: 'Moteur' })
  await expect(engine).toHaveValue('mysql')
  await engine.selectOption('singlestore')
  await expect(dialog.getByRole('heading', { name: 'Connexion SingleStore' })).toBeVisible()
  await dialog.getByRole('textbox', { name: 'Nom de la connexion' }).fill('Entrepôt')
  await dialog.getByRole('textbox', { name: 'Hôte' }).fill('cluster.example.test')
  await dialog.getByRole('textbox', { name: 'Base par défaut' }).fill('reporting')
  await dialog.getByRole('button', { name: 'Parcourir', exact: true }).click()
  const certificate = dialog.getByRole('textbox', { name: /Certificat CA/ })
  await expect(certificate).toHaveValue('/certificates/singlestore_bundle.pem')
  await dialog.getByRole('button', { name: 'Tester', exact: true }).click()
  await expect(dialog.getByRole('status')).toHaveText('Connexion réussie · SingleStore 9.1.1')
  await dialog.getByRole('button', { name: 'Se connecter', exact: true }).click()
  await expect(page.locator('.status-bar')).toContainText('SingleStore 9.1.1')
  const requests = await page.evaluate(() => window.connectionRequests)
  expect(requests).toHaveLength(2)
  for (const request of requests) {
    expect(request).toMatchObject({
      engine: 'singlestore', port: 3306, host: 'cluster.example.test',
      tls: true, tlsCa: '/certificates/singlestore_bundle.pem',
    })
  }

  await page.reload()
  await sidebar.getByRole('button', { name: /Entrepôt.*Local/ }).click()
  await expect(engine).toHaveValue('singlestore')
  await expect(certificate).toHaveValue('/certificates/singlestore_bundle.pem')
})
