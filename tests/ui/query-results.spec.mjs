import { expect, test } from './fixtures.mjs'

async function openEditor(page, sql) {
  await page.addInitScript(() => {
    const column = { name: 'valeur', kind: 'LONG' }
    let revision = 0
    let sort
    const query = window.queryFixture = { calls: [], streaming: true }
    window.__TAURI_INTERNALS__ = {
      invoke: async (command, payload) => {
        query.calls.push({ command, payload: JSON.parse(JSON.stringify(payload ?? {})) })
        switch (command) {
          case 'connect':
            return { ...payload.input, database: 'atelier', version: '8.0.46', sessionId: 7 }
          case 'list_objects':
            return { schemas: ['atelier'], objects: [], routines: [], limited: false }
          case 'start_query':
            return 42
          case 'query_status': {
            const state = query.cancelled ? 'cancelled' : query.streaming ? 'running' : 'complete'
            const sets = [{ columns: [column], rowCount: query.streaming ? 1 : 101, affectedRows: null }]
            if (!query.streaming) sets.push({ columns: [], rowCount: 0, affectedRows: '9007199254740993' })
            return {
              id: 42, state, revision: ++revision, sets, elapsedMs: 2,
              message: query.cancelled ? { code: 'cancelled' } : null,
            }
          }
          case 'read_page': {
            const rows = [[payload.page === 1 ? 'Dernière ligne' : sort?.descending ? 'Tri décroissant' : 'Première ligne']]
            return new TextEncoder().encode(JSON.stringify(rows)).buffer
          }
          case 'sort_query':
            sort = payload
            return null
          case 'cancel_query':
            query.cancelled = true
            return null
          case 'release_query':
            return null
          default:
            throw new Error(`Unexpected mocked command ${command}`)
        }
      },
    }
  })
  await page.goto('/')
  await page.locator('.connection-sidebar').getByRole('button', { name: 'Nouvelle connexion' }).click()
  await page.getByRole('textbox', { name: 'Nom de la connexion' }).fill('Atelier fictif')
  await page.getByRole('button', { name: 'Se connecter', exact: true }).click()
  await page.locator('.ace_text-input').focus()
  await page.keyboard.press('ControlOrMeta+a')
  await page.keyboard.insertText(sql)
}

test('streams a page, then browses and sorts the completed result sets', async ({ page }) => {
  await openEditor(page, 'SELECT 1; SELECT 2;')
  await page.locator('.run-options').click()
  await page.locator('.run-menu').getByRole('button', { name: 'Exécuter le script' }).click()
  const results = page.getByRole('region', { name: 'Résultats', exact: true })
  await expect(results.getByText('Première ligne')).toBeVisible()
  const sort = results.getByRole('button', { name: 'Trier par valeur' })
  await expect(sort).toBeDisabled()
  await page.evaluate(() => { window.queryFixture.streaming = false })
  const next = results.getByRole('button', { name: 'Page suivante' })
  await next.click()
  await expect(results.getByText('Dernière ligne')).toBeVisible()
  await expect(next).toBeDisabled()
  await sort.click()
  await expect(results.getByRole('spinbutton', { name: 'Numéro de page' })).toHaveValue('1')
  await sort.click()
  await expect(results.getByText('Tri décroissant')).toBeVisible()
  await sort.click()
  await expect(results.getByText('Première ligne')).toBeVisible()
  await results.getByRole('combobox', { name: 'Jeu de résultats' }).selectOption('1')
  await expect(results.getByText(/9.007.199.254.740.993 lignes affectées/)).toBeVisible()
  const calls = await page.evaluate(() => window.queryFixture.calls)
  expect(calls.find(({ command }) => command === 'start_query').payload.sql).toBe('SELECT 1; SELECT 2;')
  expect(calls.filter(({ command }) => command === 'sort_query').map(({ payload }) => payload)).toEqual([
    { id: 42, set: 0, column: 0, descending: false },
    { id: 42, set: 0, column: 0, descending: true },
    { id: 42, set: 0, column: null, descending: false },
  ])
})

test('cancels the active query and retains the rows already received', async ({ page }) => {
  await openEditor(page, 'SELECT 1')
  await page.locator('.editor-toolbar').getByRole('button', { name: /^Exécuter/ }).click()
  const results = page.getByRole('region', { name: 'Résultats', exact: true })
  await expect(results.getByText('Première ligne')).toBeVisible()
  await page.getByRole('button', { name: 'Arrêter', exact: true }).click()
  await expect(results.getByText('Requête annulée.')).toBeVisible()
  await expect(results.getByText('Première ligne')).toBeVisible()
  expect(await page.evaluate(() => window.queryFixture.calls.find(({ command }) => command === 'cancel_query').payload)).toEqual({ id: 42 })
})

test('protects the tab of a running query and releases its results on close', async ({ page }) => {
  await openEditor(page, 'SELECT 1')
  const tabs = page.getByRole('tablist', { name: 'Onglets de travail' })
  const runningTab = tabs.getByRole('tab', { selected: true })
  const label = await runningTab.innerText()
  const close = tabs.getByRole('button', { name: `Fermer ${label}`, exact: true })
  await page.locator('.editor-toolbar').getByRole('button', { name: /^Exécuter/ }).click()
  await expect(page.getByText('Première ligne')).toBeVisible()
  await expect(close).toBeDisabled()
  await page.getByRole('button', { name: 'Nouvelle requête' }).click()
  await tabs.getByRole('tab', { name: label, exact: true }).click({ button: 'middle' })
  await expect(tabs.getByRole('tab')).toHaveCount(2)
  await page.evaluate(() => { window.queryFixture.streaming = false })
  await expect(close).toBeEnabled()
  await close.click()
  await expect(tabs.getByRole('tab')).toHaveCount(1)
  expect(await page.evaluate(() => window.queryFixture.calls.find(({ command }) => command === 'release_query').payload)).toEqual({ id: 42 })
})

test('requires explicit confirmation before sending a write without WHERE', async ({ page }) => {
  await openEditor(page, 'UPDATE produits SET stock = 0')
  const run = page.locator('.editor-toolbar').getByRole('button', { name: /^Exécuter/ })
  await run.click()
  const review = page.getByRole('dialog', { name: 'Vérifier avant l’envoi' })
  await expect(review.getByText(/ne contient aucun WHERE/)).toBeVisible()
  await expect(review.getByText('UPDATE produits SET stock = 0')).toBeVisible()
  expect(await page.evaluate(() => window.queryFixture.calls.some(({ command }) => command === 'start_query'))).toBe(false)
  await review.getByRole('button', { name: 'Annuler', exact: true }).click()
  await expect(review).toBeHidden()
  expect(await page.evaluate(() => window.queryFixture.calls.some(({ command }) => command === 'start_query'))).toBe(false)
  await run.click()
  await review.getByRole('button', { name: 'Confirmer l’exécution' }).click()
  await expect(page.getByText('Première ligne', { exact: true })).toBeVisible()
  expect(await page.evaluate(() => window.queryFixture.calls.find(({ command }) => command === 'start_query').payload.sql)).toBe('UPDATE produits SET stock = 0')
})
