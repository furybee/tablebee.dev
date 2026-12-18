import { expect, test } from './fixtures.mjs'

test('applies MCP workspace events only to the active MySQL session', async ({ page }) => {
  await page.addInitScript(() => {
    let next = 0
    const callbacks = new Map()
    const listeners = new Map()
    window.fixtureSchemas = ['fixture', 'archive']
    window.isTauri = true
    window.emitMcpEvent = (name, payload) => callbacks.get(listeners.get(name))?.({ event: name, id: 1, payload })
    window.listeningFor = (name) => listeners.has(name)
    window.__TAURI_INTERNALS__ = {
      transformCallback(callback) {
        callbacks.set(++next, callback)
        return next
      },
      unregisterCallback(id) { callbacks.delete(id) },
      async invoke(method, payload) {
        switch (method) {
          case 'plugin:event|listen': listeners.set(payload.event, payload.handler); return 1
          case 'plugin:app|version': return '0.1.1'
          case 'plugin:updater|check': return null
          case 'list_objects': return { schemas: window.fixtureSchemas, objects: [], routines: [], limited: false }
          default: throw new Error(`Unexpected mocked command ${method}`)
        }
      },
    }
  })
  await page.goto('/')
  await page.waitForFunction(() => window.listeningFor('tablebee:mcp-connection'))
  await page.evaluate(() => window.emitMcpEvent('tablebee:mcp-connection', {
    type: 'connected', profileId: 'mcp-fixture',
    info: {
      sessionId: 7, name: 'Atelier MCP', host: '127.0.0.1', port: 3306, user: 'fixture',
      database: 'fixture', version: '8.0.46', environment: 'local', tls: false,
    },
  }))
  const connection = page.locator('.connection-indicator')
  await expect(connection).toContainText('Atelier MCP')
  await page.evaluate(() => {
    window.emitMcpEvent('tablebee:mcp-connection', { type: 'database', sessionId: 99, schema: 'introuvable' })
    window.emitMcpEvent('tablebee:mcp-connection', { type: 'database', sessionId: 7, schema: 'archive' })
    window.emitMcpEvent('tablebee:mcp-query', { sessionId: 7, id: 42, running: true })
    window.emitMcpEvent('tablebee:mcp-query', { sessionId: 99, id: 42, running: false })
    window.emitMcpEvent('tablebee:mcp-journal', { sessionId: 99, source: 'sqlQuery', statements: [{ sql: 'SELECT 99', elapsedMs: 1 }] })
    window.emitMcpEvent('tablebee:mcp-journal', { sessionId: 7, source: 'sqlQuery', statements: [{ sql: 'SELECT 7', elapsedMs: 5 }] })
  })
  await expect(connection).toContainText('archive')
  const disconnect = page.locator('.app-bar').getByRole('button', { name: 'Déconnecter' })
  await expect(disconnect).toBeDisabled()
  await page.evaluate(() => window.emitMcpEvent('tablebee:mcp-query', { sessionId: 7, id: 42, running: false }))
  await expect(disconnect).toBeEnabled()
  await page.getByRole('button', { name: 'Bases de données', exact: true }).click()
  await expect(page.getByRole('button', { name: 'archive', exact: true })).toBeVisible()
  await page.evaluate(() => {
    window.fixtureSchemas = [...window.fixtureSchemas, 'facturation']
    window.emitMcpEvent('tablebee:mcp-connection', { type: 'catalog', sessionId: 99 })
  })
  await expect(page.getByRole('button', { name: 'facturation', exact: true })).toHaveCount(0)
  await page.evaluate(() => window.emitMcpEvent('tablebee:mcp-connection', { type: 'catalog', sessionId: 7 }))
  await expect(page.getByRole('button', { name: 'facturation', exact: true })).toBeVisible()
  await expect(connection).toContainText('archive')
  await page.locator('.right-rail').getByRole('button', { name: 'Journal SQL' }).click()
  const journal = page.locator('.journal-panel')
  await expect(journal.locator('.journal-entry')).toHaveCount(1)
  await expect(journal).toContainText('SELECT 7')
  await expect(journal.getByRole('button', { name: 'Nouvelle requête' })).toHaveCount(0)
  await page.evaluate(() => window.emitMcpEvent('tablebee:mcp-connection', { type: 'disconnected' }))
  await expect(disconnect).toHaveCount(0)
  await expect(journal.locator('.journal-entry')).toHaveCount(0)
})
