import { expect, test } from './fixtures.mjs'

test('switches workspaces and ignores a late schema response from the previous profile', async ({ page }) => {
  await page.addInitScript(() => {
    const profile = { host: '127.0.0.1', port: 3306, user: 'fixture', tls: false, environment: 'local' }
    const profiles = [
      { ...profile, id: 'alpha', name: 'Atelier Alpha', database: 'alpha' },
      { ...profile, id: 'beta', name: 'Atelier Beta', database: 'beta' },
    ]
    localStorage.setItem('tablebee.profiles', JSON.stringify(profiles))
    window.calls = []
    let active
    let delayAlpha = true
    const catalog = (schema) => ({
      schemas: [active, active + '_archive'],
      objects: [{ schema, name: schema + '_table', kind: 'BASE TABLE' }],
      routines: [],
      limited: false,
    })
    window.__TAURI_INTERNALS__ = { invoke: async (method, payload) => {
      window.calls.push({ method, payload: JSON.parse(JSON.stringify(payload ?? {})) })
      if (method === 'activate_profile') {
        const index = profiles.findIndex(({ id }) => id === payload.profileId)
        active = profiles[index].database
        return { ...profiles[index], version: '8.0.46', sessionId: index + 10 }
      }
      if (method === 'activate_database') return null
      if (method === 'list_objects') {
        const result = catalog(payload.schema)
        if (payload.schema === 'alpha' && delayAlpha) {
          delayAlpha = false
          return new Promise((resolve) => { window.finishAlpha = () => resolve(result) })
        }
        return result
      }
      throw new Error(`Unexpected mocked command ${method}`)
    }}
  })
  await page.goto('/')
  const rail = page.getByRole('navigation', { name: 'Panneaux' })
  const sidebar = page.locator('.connection-sidebar')
  await sidebar.getByRole('button', { name: /^Atelier Alpha/ }).click()
  await page.waitForFunction(() => typeof window.finishAlpha === 'function')
  await page.getByRole('button', { name: 'Nouvelle requête' }).click()
  await page.locator('.ace_text-input').focus()
  await page.keyboard.insertText('SELECT 141421 AS repere_alpha')

  await rail.getByRole('button', { name: 'Connexions', exact: true }).click()
  await sidebar.getByRole('button', { name: /^Atelier Beta/ }).click()
  await expect(page.getByRole('button', { name: 'beta_table', exact: true })).toBeVisible()
  await page.evaluate(() => window.finishAlpha())
  await expect(page.getByRole('button', { name: 'beta_table', exact: true })).toBeVisible()
  await expect(page.getByRole('tab', { name: 'Requête 2', exact: true })).toHaveCount(0)
  await rail.getByRole('button', { name: 'Bases de données', exact: true }).click()
  await page.getByRole('button', { name: 'beta_archive', exact: true }).click()
  await expect(page.getByRole('button', { name: 'beta_archive_table', exact: true })).toBeVisible()

  await rail.getByRole('button', { name: 'Connexions', exact: true }).click()
  await sidebar.getByRole('button', { name: /^Atelier Alpha/ }).click()
  await expect(page.getByRole('button', { name: 'alpha_table', exact: true })).toBeVisible()
  await expect(page.getByRole('tab', { name: 'Requête 2', exact: true })).toHaveAttribute('aria-selected', 'true')
  await expect(page.locator('.ace_line').getByText(/141421/)).toBeVisible()

  await rail.getByRole('button', { name: 'Connexions', exact: true }).click()
  await sidebar.getByRole('button', { name: /^Atelier Beta/ }).click()
  await expect(page.getByRole('button', { name: 'beta_archive_table', exact: true })).toBeVisible()
  const switches = await page.evaluate(() => window.calls.filter(({ method }) => method === 'activate_database'))
  expect(switches).toHaveLength(2)
  expect(switches[1].payload).toMatchObject({ sessionId: 11, schema: 'beta_archive' })
})
