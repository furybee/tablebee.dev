import { expect, test } from './fixtures.mjs'

for (const engine of ['postgres', 'singlestore']) {
  test(`reviews users, roles and native memberships on ${engine}`, async ({ page }) => {
    await page.addInitScript(() => {
      const levels = { role: [], group: [] }
      const users = []
      const members = new Map()
      window.accessEdits = []
      window.__TAURI_INTERNALS__ = { invoke: async (command, payload) => {
        switch (command) {
          case 'connect': {
            const { password, ...info } = payload.input
            return { ...info, schema: info.engine === 'postgres' ? 'public' : 'test', version: '1.0', sessionId: 7 }
          }
          case 'list_objects':
            return { schemas: ['public'], objects: [], routines: [], limited: false }
          case 'list_accounts':
            return { accounts: users, privileges: [], hasNext: false, issue: null }
          case 'account_schemas':
            return { names: ['public'], limited: false }
          case 'account_detail':
            return { plugin: 'NATIVE', options: { locked: false, resources: { queries: 0, updates: 0, connections: 0, simultaneous: 0 } }, global: [], schemas: {}, patterns: [] }
          case 'list_access':
            return { entries: levels[payload.kind], hasNext: false }
          case 'access_detail': {
            const key = payload.kind + payload.principal.user
            return { members: members.get(key) ?? [], roles: [], permissions: null, privileges: [] }
          }
          case 'edit_account': {
            users.push(payload.edit.account)
            window.accessEdits.push({ command, account: payload.edit.account })
            return { account: payload.edit.account, completed: 1, failure: null, journal: [{ sql: 'CREATE ROLE fixture', elapsedMs: 1, state: 'complete' }] }
          }
          case 'edit_access': {
            const { kind, edit } = payload
            window.accessEdits.push({ kind, edit })
            if (edit.action === 'create') levels[kind].push(edit.principal)
            if (edit.action === 'membership') members.set(kind + edit.principal.user, edit.enabled ? [edit.member] : [])
            return { account: edit.principal, completed: 1, failure: null, journal: [{ sql: 'GRANT fixture', elapsedMs: 1, state: 'complete' }] }
          }
          default: throw new Error(`Unexpected mocked command ${command}`)
        }
      } }
    })

    await page.goto('/')
    await page.locator('.connection-sidebar').getByRole('button', { name: 'Nouvelle connexion', exact: true }).click()
    const connection = page.locator('.connection-dialog')
    await connection.getByRole('combobox', { name: 'Moteur' }).selectOption(engine)
    await connection.locator('input[name=name]').fill('Fixture')
    await connection.locator('input[name=host]').fill('127.0.0.1')
    await connection.getByRole('button', { name: 'Se connecter', exact: true }).click()
    await page.getByRole('button', { name: 'Réglages', exact: true }).click()
    await page.getByRole('button', { name: 'Utilisateurs', exact: true }).click()

    const manager = page.locator('.account-manager')
    await manager.getByRole('button', { name: 'Nouvel utilisateur' }).click()
    await manager.getByRole('textbox', { name: 'Utilisateur', exact: true }).fill('analyst')
    const accountHost = manager.getByRole('textbox', { name: /^Hôte autorisé/ })
    if (engine === 'postgres') await expect(accountHost).toBeHidden()
    else await expect(accountHost).toHaveValue('%')
    await manager.locator('input[type=password]').fill('Synthetic fixture only')
    await manager.getByRole('button', { name: 'Vérifier les changements' }).click()
    await expect(manager.getByRole('dialog')).not.toContainText('Synthetic fixture only')
    await manager.getByRole('dialog').getByRole('button', { name: 'Appliquer', exact: true }).click()
    await expect(manager.getByRole('status')).toContainText('Compte mis à jour.')

    const create = async (label, button, field, name) => {
      await page.getByRole('button', { name: label, exact: true }).click()
      await manager.getByRole('button', { name: button, exact: true }).click()
      await manager.getByRole('textbox', { name: field }).fill(name)
      await manager.getByRole('button', { name: 'Vérifier le changement', exact: true }).click()
      await expect(manager.getByRole('dialog').getByText(name, { exact: false })).toBeVisible()
      await manager.getByRole('dialog').getByRole('button', { name: 'Appliquer', exact: true }).click()
      await expect(manager.getByRole('status')).toHaveText('Changement appliqué.')
    }

    if (engine === 'singlestore') {
      await create('Groupes', 'Nouveau groupe', 'Nom du groupe', 'analytics')
      await manager.getByRole('button', { name: 'Rechercher', exact: true }).click()
      await manager.getByRole('combobox', { name: 'Membre', exact: true }).selectOption({ label: 'analyst@%' })
      await manager.getByRole('button', { name: 'Ajouter le membre' }).click()
      await manager.getByRole('dialog').getByRole('button', { name: 'Appliquer', exact: true }).click()
      await expect(manager.getByRole('button', { name: 'Retirer analyst@%' })).toBeVisible()
    } else {
      await expect(page.getByRole('button', { name: 'Groupes', exact: true })).toBeHidden()
    }
    await create('Rôles', 'Nouveau rôle', 'Nom du rôle', 'reporting')
    await manager.getByRole('button', { name: 'Rechercher', exact: true }).click()
    const member = engine === 'postgres' ? 'analyst' : 'analytics'
    await manager.getByRole('combobox', { name: 'Membre', exact: true }).selectOption({ label: member })
    await manager.getByRole('button', { name: engine === 'postgres' ? 'Ajouter le membre' : 'Attribuer au groupe' }).click()
    await manager.getByRole('dialog').getByRole('button', { name: 'Appliquer', exact: true }).click()
    await expect(manager.getByRole('button', { name: `Retirer ${member}` })).toBeVisible()
  })
}
