import assert from 'node:assert/strict'
import { test } from './fixtures.mjs'

test('Connection groups, SQL tab placement and MCP layout', async ({ page }, { project }) => {
  await page.addInitScript(() => {
    if (!sessionStorage.getItem('tablebee-test-seeded')) {
      const base = { host: '127.0.0.1', port: 3306, user: 'fixture', database: 'atelier', tls: false, environment: 'local' }
      localStorage.setItem('tablebee.profiles', JSON.stringify([
        { ...base, id: 'api', name: 'API locale' }, { ...base, id: 'jobs', name: 'Traitements' },
      ]))
      sessionStorage.setItem('tablebee-test-seeded', '1')
    }
    window.calls = []
    let server = null
    window.__TAURI_INTERNALS__ = { invoke: async (cmd, payload) => {
      window.calls.push({ cmd, payload: JSON.parse(JSON.stringify(payload ?? {})) })
      switch (cmd) {
        case 'connect': return { ...payload.input, version: '8.0.46', sessionId: 7 }
        case 'list_objects': return { schemas: ['atelier'], objects: [], routines: [], limited: false }
        case 'mcp_profiles': return { profiles: [] }
        case 'mcp_status': return server
        case 'mcp_start': return server = { port: payload.port, url: 'http://127.0.0.1:' + payload.port + '/mcp' }
        case 'mcp_stop': server = null; return null
        default: throw new Error('Unexpected mocked command ' + cmd)
      }
    }}
  })
  await page.goto('/')
  const sidebar = page.locator('.connection-sidebar')
  const bar = page.locator('.tabs-bar')
  const addQuery = page.getByRole('button', { name: 'Nouvelle requête', exact: true })
  const groupDialog = page.locator('dialog').filter({ has: page.getByRole('textbox', { name: 'Nom du groupe' }) })
  assert.equal(await page.locator('.app-bar').getByRole('button', { name: 'Nouvelle connexion' }).count(), 0)
  assert.equal(await page.locator('.app-bar').getByRole('button', { name: 'Nouvelle requête' }).count(), 0)
  assert.equal(await sidebar.getByRole('button', { name: 'Nouvelle connexion', exact: true }).count(), 1)
  await sidebar.getByRole('button', { name: /API locale.*Local/ }).waitFor()
  const assertPinned = async () => {
    const strip = await bar.boundingBox()
    const button = await addQuery.boundingBox()
    assert.ok(Math.abs(strip.x + strip.width - button.x - button.width - 7) < 1)
    assert.ok(button.y >= strip.y && button.y + button.height <= strip.y + strip.height)
  }
  await assertPinned()
  for (let i = 0; i < 10; i++) await addQuery.click()
  assert.equal(await bar.getByRole('tab').count(), 11)
  assert.ok(await bar.locator('.tabs-scroll').evaluate((element) => element.scrollWidth > element.clientWidth))
  await assertPinned()

  await sidebar.getByRole('button', { name: 'Nouveau groupe' }).click()
  await groupDialog.getByRole('textbox').fill('Backends')
  await groupDialog.getByRole('button', { name: 'Enregistrer' }).click()
  let namedGroup = sidebar.getByRole('region', { name: 'Backends' })
  await namedGroup.getByText('Aucune connexion dans ce groupe.').waitFor()
  if (project.use.viewport.width === 760) {
    await sidebar.getByRole('button', { name: 'Actions pour API locale' }).click()
    await page.getByRole('dialog', { name: 'Actions pour API locale' }).getByRole('button', { name: 'Déplacer la connexion' }).click()
  } else {
    await sidebar.getByRole('button', { name: 'Déplacer API locale' }).click()
  }
  const move = page.getByRole('dialog', { name: 'Déplacer API locale' })
  const dropdown = move.getByRole('combobox', { name: 'Groupe' })
  await dropdown.selectOption({ label: 'Backends' })
  assert.equal(await dropdown.evaluate((el) => getComputedStyle(el).paddingInlineEnd), '32px')
  assert.match(await dropdown.evaluate((el) => getComputedStyle(el).backgroundPosition), /(?:21px|17px)/)
  await move.getByRole('button', { name: 'Déplacer', exact: true }).click()
  await namedGroup.getByRole('button', { name: /API locale.*Local/ }).waitFor()
  assert.equal(await page.evaluate(() => window.calls.length), 0)

  await namedGroup.getByRole('button', { name: 'Backends', exact: true }).click()
  await namedGroup.getByRole('button', { name: /API locale.*Local/ }).waitFor({ state: 'hidden' })
  const search = sidebar.getByRole('searchbox')
  await search.fill('Backends')
  await namedGroup.getByRole('button', { name: /API locale.*Local/ }).waitFor()
  assert.equal(await sidebar.getByRole('button', { name: /Traitements.*Local/ }).count(), 0)
  await search.clear()
  await page.reload()
  namedGroup = sidebar.getByRole('region', { name: 'Backends' })
  await namedGroup.getByRole('button', { name: 'Backends', exact: true }).click()
  await namedGroup.getByRole('button', { name: /API locale.*Local/ }).waitFor()
  await namedGroup.getByRole('button', { name: 'Gérer le groupe Backends' }).click()
  await groupDialog.getByRole('textbox').fill('Services')
  await groupDialog.getByRole('button', { name: 'Enregistrer' }).click()
  namedGroup = sidebar.getByRole('region', { name: 'Services' })
  await namedGroup.getByRole('button', { name: 'Gérer le groupe Services' }).click()
  await groupDialog.getByRole('button', { name: 'Nouvelle connexion' }).click()
  const conn = page.locator('.connection-dialog')
  await conn.getByRole('textbox', { name: 'Nom de la connexion' }).fill('Service fictif')
  await conn.getByRole('textbox', { name: 'Base par défaut' }).fill('atelier')
  await conn.getByRole('button', { name: 'Se connecter' }).click()
  await conn.waitFor({ state: 'hidden' })
  await page.locator('.tool-rail').first().getByRole('button', { name: 'Connexions' }).click()
  await namedGroup.getByRole('button', { name: /Service fictif.*Local/ }).waitFor()
  const calls = await page.evaluate(() => window.calls)
  const request = calls.find(({ cmd }) => cmd === 'connect')
  assert.ok(request && !Object.hasOwn(request.payload.input, 'groupId'))
  await namedGroup.getByRole('button', { name: 'Gérer le groupe Services' }).click()
  await groupDialog.getByRole('button', { name: 'Supprimer le groupe' }).click()
  await page.getByRole('dialog', { name: 'Supprimer le groupe' }).getByRole('button', { name: 'Supprimer le groupe' }).click()
  await namedGroup.waitFor({ state: 'detached' })
  await sidebar.getByRole('button', { name: /API locale.*Local/ }).waitFor()
  const library = await page.evaluate(() => JSON.parse(localStorage.getItem('tablebee.profiles')))
  assert.equal(library.groups.length, 0)
  assert.equal(library.profiles.length, 3)
  assert.ok(library.profiles.every((profile) => !profile.groupId && !Object.hasOwn(profile, 'password')))

  await page.getByRole('button', { name: 'Réglages', exact: true }).click()
  await page.getByRole('button', { name: 'MCP', exact: true }).click()
  const mcp = page.locator('.mcp-settings')
  const port = mcp.getByRole('spinbutton', { name: 'Port' })
  const start = mcp.getByRole('button', { name: 'Démarrer', exact: true })
  await port.fill('7519')
  const portBox = await port.boundingBox()
  const startBox = await start.boundingBox()
  assert.equal(portBox.y, startBox.y)
  assert.equal(portBox.height, startBox.height)
  assert.ok(startBox.height >= 36 && startBox.x >= portBox.x + portBox.width + 10)
  assert.equal(await port.evaluate((el) => getComputedStyle(el).appearance), 'textfield')
  await start.click()
  await mcp.getByText('http://127.0.0.1:7519/mcp', { exact: true }).waitFor()
  await mcp.getByRole('button', { name: 'Arrêter', exact: true }).click()
  await start.waitFor()
  await page.evaluate(() => localStorage.removeItem('tablebee.profiles'))
  await page.reload()
  await sidebar.getByRole('button', { name: 'Nouvelle connexion', exact: true }).click()
  await page.locator('.connection-dialog').waitFor({ state: 'visible' })
})
