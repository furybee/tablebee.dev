import assert from 'node:assert/strict'
import { test } from './fixtures.mjs'

test('MySQL account reviews, privileges and redacted SQL journal', async ({ page }) => {
  await page.addInitScript(() => {
    const options = { locked: false, resources: { queries: 0, updates: 0, connections: 0, simultaneous: 0 } }
    const records = new Map([
      ['analyste', { account: { user: 'analyste', host: '127.0.0.1' }, detail: { options, global: [], schemas: { atelier_data: ['SELECT'] }, patterns: [] } }],
      ['ops', { account: { user: 'ops', host: 'localhost' }, detail: { options, global: ['SHOW DATABASES'], schemas: {}, patterns: [] } }],
    ])
    const rights = [
      { name: 'SELECT', group: 'data', schema: true }, { name: 'INSERT', group: 'data', schema: true },
      { name: 'DELETE', group: 'data', schema: true }, { name: 'INDEX', group: 'structure', schema: true },
      { name: 'CREATE VIEW', group: 'routines', schema: true }, { name: 'EXECUTE', group: 'routines', schema: true },
      { name: 'SHOW DATABASES', group: 'server', schema: false },
      { name: 'CREATE USER', group: 'server', schema: false }, { name: 'GRANT OPTION', group: 'delegation', schema: true },
    ]
    window.calls = []
    window.__TAURI_INTERNALS__ = { invoke: async (cmd, payload) => {
      switch (cmd) {
        case 'connect': return { ...payload.input, version: '8.0.46', sessionId: 7 }
        case 'list_objects': return { schemas: ['atelier_data'], objects: [], routines: [], limited: false }
        case 'list_accounts': return { accounts: [...records.values()].map(({ account }) => account).filter(({ user, host }) => (user + '@' + host).includes(payload.search)), hasNext: false, privileges: rights, issue: null }
        case 'account_schemas': return { names: ['atelier_data', 'inventaire'], limited: false }
        case 'account_detail': return structuredClone(records.get(payload.account.user).detail)
        case 'edit_account': {
          payload = JSON.parse(JSON.stringify(payload))

          if (payload.sessionId !== 7) throw new Error('Wrong session')
          const { edit } = payload
          window.calls.push(JSON.parse(JSON.stringify(payload)))
          const state = structuredClone(records.get(edit.original?.user)?.detail ?? { options, schemas: {}, global: [], patterns: [] })
          if (edit.action === 'delete') {
            records.delete(edit.account.user)
            return { account: null, completed: 1, failure: null, journal: [{ sql: "DROP USER '" + edit.account.user + "'@'" + edit.account.host + "'", elapsedMs: 1, state: 'complete' }] }
          }
          if (edit.original) records.delete(edit.original.user)
          state.options = edit.options
          for (const grant of edit.grants) {
            if (grant.schema === null) state.global = grant.after
            else state.schemas[grant.schema] = grant.after
          }
          records.set(edit.account.user, { account: edit.account, detail: state })
          const identity = "'" + edit.account.user + "'@'" + edit.account.host + "'"
          const journal = []
          if (!edit.original) journal.push({ sql: "CREATE USER " + identity + " IDENTIFIED BY '[REDACTED]'", elapsedMs: 3, state: 'complete' })
          for (const grant of edit.grants) {
            const scope = grant.schema ?? '*'
            for (const privilege of grant.before.filter((right) => !grant.after.includes(right))) {
              journal.push({ sql: "REVOKE " + privilege + " ON " + scope + ".* FROM " + identity, elapsedMs: 2, state: 'complete' })
            }
            for (const privilege of grant.after.filter((right) => !grant.before.includes(right))) {
              journal.push({ sql: "GRANT " + privilege + " ON " + scope + ".* TO " + identity, elapsedMs: 2, state: 'complete' })
            }
          }
          return { account: edit.account, completed: journal.length, failure: null, journal }
        }
        default: throw new Error('Unexpected mocked command ' + cmd)
      }
    }}
  })
  await page.goto('/')
  const settings = () => page.getByRole('button', { name: 'Réglages', exact: true })
  await settings().click()
  await page.getByRole('button', { name: 'Utilisateurs', exact: true }).click()
  await page.getByText('Connectez-vous à un serveur pour gérer ses comptes.').waitFor()
  await page.locator('.connection-sidebar').getByRole('button', { name: 'Nouvelle connexion' }).click()
  await page.getByRole('textbox', { name: 'Nom de la connexion' }).fill('Atelier fictif')
  await page.getByRole('button', { name: 'Se connecter', exact: true }).click()
  await page.locator('.connection-dialog').waitFor({ state: 'hidden' })
  await settings().click()
  const manager = page.locator('.account-manager')
  const editor = page.locator('.account-editor')
  const directory = page.locator('.account-directory')
  await directory.getByRole('button', { name: /analyste/ }).waitFor()
  await directory.getByRole('searchbox').fill('ops')
  await directory.getByRole('button', { name: /analyste/ }).waitFor({ state: 'detached' })
  await directory.getByRole('button', { name: /ops/ }).waitFor()
  await directory.getByRole('searchbox').clear()
  await directory.getByRole('button', { name: /analyste/ }).click()
  await editor.getByRole('button', { name: 'Droits par base' }).click()
  await editor.getByRole('combobox', { name: 'Nom de la base' }).selectOption('atelier_data')
  assert.ok(await editor.getByRole('checkbox', { name: 'SELECT', exact: true }).isChecked())
  await editor.getByRole('checkbox', { name: 'SELECT', exact: true }).uncheck()
  await editor.getByRole('checkbox', { name: 'INSERT', exact: true }).check()
  await directory.getByRole('button', { name: /ops/ }).click()
  const review = manager.getByRole('dialog')
  await review.getByRole('button', { name: 'Revenir à l’édition' }).click()
  assert.ok(await editor.getByRole('checkbox', { name: 'INSERT', exact: true }).isChecked())
  await editor.getByRole('button', { name: 'Vérifier les changements' }).click()
  await review.getByText('atelier_data', { exact: true }).waitFor()
  await review.getByText('Accorder INSERT').waitFor()
  await review.getByText('Retirer SELECT').waitFor()
  await review.getByRole('button', { name: 'Appliquer', exact: true }).click()
  await manager.getByText('Compte mis à jour.').waitFor()
  const first = await page.evaluate(() => window.calls[0].edit)
  assert.deepEqual(first.grants, [{ schema: 'atelier_data', before: ['SELECT'], after: ['INSERT'] }])

  await manager.getByRole('button', { name: 'Nouvel utilisateur' }).click()
  await editor.getByRole('textbox', { name: 'Utilisateur', exact: true }).fill('a'.repeat(33))
  await editor.getByRole('button', { name: 'Vérifier les changements' }).click()
  await editor.getByRole('alert').waitFor()
  assert.equal(await page.evaluate(() => window.calls.length), 1)
  await editor.getByRole('textbox', { name: 'Utilisateur', exact: true }).fill('service_demo')
  await editor.getByRole('textbox', { name: /^Hôte autorisé/ }).fill('127.0.0.1')
  const password = 'Exemple-local-sensible-2026!'
  await editor.locator('input[type=password]').fill(password)
  await editor.getByRole('button', { name: 'Droits globaux' }).click()
  await editor.getByRole('checkbox', { name: 'SHOW DATABASES', exact: true }).check()
  await editor.getByRole('button', { name: 'Limites', exact: true }).click()
  await editor.getByRole('spinbutton', { name: 'Requêtes par heure' }).fill('50')
  await editor.getByRole('button', { name: 'Vérifier les changements' }).click()
  await review.getByText('service_demo@127.0.0.1', { exact: true }).waitFor()
  await review.getByText('Modifier les limites').waitFor()
  assert.ok(!(await review.innerText()).includes(password))
  assert.ok(!(await page.evaluate(() => JSON.stringify(localStorage))).includes(password))
  await review.getByRole('button', { name: 'Appliquer', exact: true }).click()
  await directory.getByRole('button', { name: /service_demo/ }).waitFor()
  const created = await page.evaluate(() => window.calls[1].edit)
  assert.equal(created.password, password)
  assert.equal(created.options.resources.queries, 50)
  assert.deepEqual(created.grants[0].after, ['SHOW DATABASES'])
  await page.locator('.right-rail').getByRole('button', { name: 'Journal SQL' }).click()
  const journal = page.locator('.journal-panel')
  await journal.waitFor({ state: 'visible' })
  const lines = journal.locator('.journal-entry')
  const log = await lines.allTextContents()
  assert.equal(log.length, 4)
  assert.ok(log[0].includes('REVOKE SELECT ON atelier_data.*'))
  assert.ok(log[1].includes('GRANT INSERT ON atelier_data.*'))
  assert.ok(log[2].includes("CREATE USER 'service_demo'@'127.0.0.1' IDENTIFIED BY '[REDACTED]'"))
  assert.ok(log[3].includes('GRANT SHOW DATABASES ON *.*'))
  assert.ok(log.every((line) => line.includes('Gestion des comptes') && !line.includes(password)))
  assert.equal(await lines.getByRole('button', { name: 'Nouvelle requête' }).count(), 0)
  await page.locator('.right-rail').getByRole('button', { name: 'Journal SQL' }).click()
  await journal.waitFor({ state: 'hidden' })
  await editor.getByRole('button', { name: 'Supprimer le compte' }).click()
  await review.getByRole('button', { name: 'Confirmer la suppression' }).click()
  await manager.getByText('Compte supprimé.').waitFor()
  await directory.getByRole('button', { name: /service_demo/ }).waitFor({ state: 'detached' })
  await page.locator('.right-rail').getByRole('button', { name: 'Journal SQL' }).click()
  await journal.getByText('DROP USER', { exact: false }).waitFor()
})
