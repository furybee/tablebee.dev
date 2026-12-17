import assert from 'node:assert/strict'
import { test } from './fixtures.mjs'

for (const { locale, scenario } of [
  { locale: 'fr-FR', scenario: 'update' },
  { locale: 'en-US', scenario: 'current' },
]) {
  test.describe(scenario, () => {
    test.use({ locale })

    test('checks for updates and displays the result', async ({ page }) => {
      await page.addInitScript((scenario) => {
        let id = 0
        const callbacks = new Map()
        window.isTauri = true
        window.updaterCalls = []
        window.__TAURI_INTERNALS__ = {
          unregisterCallback: (id) => callbacks.delete(id),
          transformCallback: (cb) => { callbacks.set(++id, cb); return id; },
          invoke: async (method, options) => {
            window.updaterCalls.push(method)
            switch (method) {
              case 'plugin:event|listen': return 1
              case 'plugin:event|unlisten': return null
              case 'plugin:app|version': return '0.1.1'
              case 'plugin:updater|check':
                return scenario === 'update' ? { rid: 42, version: '0.1.2', currentVersion: '0.1.1', rawJson: {} } : null
              case 'plugin:updater|download_and_install': {
                if (options.rid !== 42) throw new Error('Wrong update resource')
                const callback = callbacks.get(options.onEvent.id)
                callback({ index: 0, message: { event: 'Started', data: { contentLength: 50 } } })
                callback({ index: 1, message: { event: 'Progress', data: { chunkLength: 20 } } })
                await new Promise(resolve => { window.completeUpdate = resolve; })
                callback({ index: 2, message: { event: 'Finished' } })
                return null
              }
              case 'plugin:resources|close': return null
              case 'plugin:process|restart': return null
              default: throw new Error(`Unexpected IPC ${method}`)
            }
          },
        }
      }, scenario)
      await page.goto('/')
      if (scenario === 'update') {
        await page.getByRole('button', { name: 'Version 0.1.2 disponible' }).click()
        await page.getByText('Version installée · 0.1.1').waitFor()
        assert.equal(await page.evaluate(() => window.updaterCalls.includes('plugin:updater|download_and_install')), false)
        await page.getByRole('button', { name: 'Installer et redémarrer' }).click()
        await page.getByText('Téléchargement · 40 %').waitFor()
        assert.equal(await page.getByRole('button', { name: 'Installer et redémarrer' }).isDisabled(), true)
        await page.evaluate(() => window.completeUpdate())
        await page.waitForFunction(() => window.updaterCalls.includes('plugin:process|restart'))
      } else {
        await page.getByRole('button', { name: 'Settings', exact: true }).click()
        await page.getByText('TableBee is up to date.').waitFor()
        await page.getByRole('button', { name: 'Check for updates' }).click()
        await page.waitForFunction(() => window.updaterCalls.filter(call => call === 'plugin:updater|check').length === 2)
        const checks = await page.evaluate(() => window.updaterCalls.filter(call => call === 'plugin:updater|check').length)
        assert.equal(checks, 2)
      }
    })
  })
}
