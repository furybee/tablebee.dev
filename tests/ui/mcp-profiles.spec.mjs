import { expect, test } from './fixtures.mjs'

test('configures MCP access per connection and manages the profile token', async ({ page }) => {
  await page.context().grantPermissions(['clipboard-read', 'clipboard-write'])
  await page.addInitScript(() => {
    const base = { host: '127.0.0.1', port: 3306, user: 'fixture', database: 'atelier', tls: false, engine: 'mysql' }
    localStorage.setItem('tablebee.profiles', JSON.stringify([
      { ...base, id: 'reporting', name: 'Reporting', environment: 'production', readOnly: true },
      { ...base, id: 'fixture', name: 'Bac à sable', environment: 'local' },
      { ...base, id: 'private', name: 'Administration', environment: 'production' },
    ]))
    let server = null
    let profiles = []
    let token = 'scoped-test-token'
    window.mcpProfileCalls = []
    window.__TAURI_INTERNALS__ = { invoke: async (cmd, input) => {
      const payload = JSON.parse(JSON.stringify(input ?? {}))
      window.mcpProfileCalls.push({ cmd, payload })
      switch (cmd) {
        case 'mcp_status': return server
        case 'mcp_start': return server = { port: payload.port, url: 'http://127.0.0.1:' + payload.port + '/mcp' }
        case 'mcp_stop': server = null; return null
        case 'mcp_profiles': return { profiles }
        case 'mcp_save_profile': {
          const info = payload.input
          profiles = [{
            id: 'abc123456789123456789abc', name: info.name,
            connections: info.connections.map(({ id, connection, readOnly }) => ({
              id, name: connection.name, environment: connection.environment, engine: connection.engine, readOnly,
            })),
          }]
          return { profiles }
        }
        case 'mcp_profile_token': {
          if (payload.id !== profiles[0]?.id) throw new Error('Wrong token scope')
          await new Promise((resolve) => setTimeout(resolve, 250))
          return token
        }
        case 'mcp_profile_action': {
          if (payload.action === 'rotate') token = 'rotated-test-token'
          else if (payload.action === 'delete') profiles = []
          return { profiles }
        }
        default: throw new Error('Unexpected mocked command ' + cmd)
      }
    }}
  })

  await page.goto('/')
  await page.getByRole('button', { name: 'Réglages', exact: true }).click()
  await page.getByRole('button', { name: 'MCP', exact: true }).click()
  const settings = page.locator('.mcp-settings')
  await settings.getByRole('spinbutton', { name: 'Port' }).fill('7541')
  await expect(settings.getByRole('button', { name: 'Démarrer', exact: true })).toBeVisible()
  await expect(settings.getByRole('region', { name: 'Profils MCP' })).toBeVisible()
  await expect(settings.getByRole('region', { name: 'Connexion partagée (compatibilité)' })).toHaveCount(0)
  await settings.getByRole('button', { name: 'Nouveau profil' }).click()
  const dialog = page.getByRole('dialog', { name: 'Nouveau profil' })
  const save = dialog.getByRole('button', { name: 'Enregistrer', exact: true })
  await expect(save).toBeDisabled()
  await dialog.getByRole('textbox', { name: 'Nom du profil' }).fill('Codex')
  await dialog.getByRole('checkbox', { name: /Reporting/ }).check()
  await dialog.getByRole('checkbox', { name: /Bac à sable/ }).check()
  await expect(dialog.getByRole('combobox', { name: 'Accès à Reporting' })).toBeDisabled()
  const development = dialog.getByRole('combobox', { name: 'Accès à Bac à sable' })
  await expect(development).toHaveValue('read')
  await development.selectOption('write')
  await save.click()
  await expect(dialog).toBeHidden()

  const saved = await page.evaluate(() => window.mcpProfileCalls.find(({ cmd }) => cmd === 'mcp_save_profile').payload.input)
  expect(saved.connections.map(({ id, readOnly }) => [id, readOnly])).toEqual([['reporting', true], ['fixture', false]])
  expect(saved.connections.every(({ connection }) => !Object.hasOwn(connection, 'password'))).toBe(true)
  const card = settings.locator('.mcp-profile-entry').filter({ hasText: 'Codex' })
  await expect(card).toContainText('Lecture seule')
  await expect(card).toContainText('Lecture et écriture')
  const copyButton = card.getByRole('button', { name: 'Copier la configuration du profil' })
  const startHint = 'Démarrez le serveur MCP pour copier la configuration.'
  await expect(copyButton).toBeDisabled()
  await expect(copyButton).toHaveAccessibleDescription(startHint)
  await expect(copyButton).toHaveCSS('background-color', 'rgba(0, 0, 0, 0)')
  await expect(settings.getByText(startHint, { exact: true })).toBeVisible()
  expect(await page.evaluate(() => window.mcpProfileCalls.some(({ cmd }) => cmd === 'mcp_profile_token'))).toBe(false)
  await settings.getByRole('button', { name: 'Démarrer', exact: true }).click()
  await expect(copyButton).toBeEnabled()
  await expect(copyButton).not.toHaveCSS('background-color', 'rgba(0, 0, 0, 0)')
  await expect(settings.getByText(startHint, { exact: true })).toBeHidden()

  const copy = () => copyButton.click()
  const clipboard = () => page.evaluate(() => navigator.clipboard.readText())
  await copy()
  await expect(card.getByRole('button', { name: 'Copie en cours…' })).toHaveAttribute('aria-busy', 'true')
  await expect(card.getByRole('button', { name: 'Configuration copiée' })).toBeVisible()
  await expect.poll(clipboard).toContain('http://127.0.0.1:7541/mcp')
  await expect.poll(clipboard).toContain('[mcp_servers.tablebee_abc123456789]')
  await expect.poll(clipboard).toContain('Bearer scoped-test-token')

  await card.getByRole('button', { name: 'Renouveler le jeton' }).click()
  const confirm = page.getByRole('dialog', { name: 'Renouveler le jeton' })
  await confirm.getByRole('button', { name: 'Renouveler le jeton' }).click()
  await expect(confirm).toBeHidden()
  await copy()
  await expect.poll(clipboard).toContain('Bearer rotated-test-token')

  await page.evaluate(() => {
    navigator.clipboard.write = async () => { throw new DOMException('Denied', 'NotAllowedError') }
    navigator.clipboard.writeText = async () => { throw new DOMException('Denied', 'NotAllowedError') }
  })
  await card.getByRole('button', { name: 'Configuration copiée' }).click()
  const manual = page.getByRole('dialog', { name: 'Copier la configuration du profil' })
  const instructions = manual.getByRole('textbox')
  await expect(instructions).toBeFocused()
  await expect(instructions).toHaveValue(/Bearer rotated-test-token/)
  await expect.poll(() => instructions.evaluate((input) => input.selectionEnd - input.selectionStart)).toBeGreaterThan(0)
  await manual.getByRole('button', { name: 'Fermer' }).click()
  await expect(manual).toBeHidden()

  await settings.getByRole('button', { name: 'Arrêter', exact: true }).click()
  await expect(copyButton).toBeDisabled()
  await expect(settings.getByText(startHint, { exact: true })).toBeVisible()

  await card.getByRole('button', { name: 'Supprimer le profil' }).click()
  const remove = page.getByRole('dialog', { name: 'Supprimer le profil' })
  await remove.getByRole('button', { name: 'Supprimer le profil' }).click()
  await expect(settings.getByText('Aucun profil MCP.')).toBeVisible()
})
