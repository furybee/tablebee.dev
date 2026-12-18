import { expect, test } from '@playwright/test'

for (const [legacy, canonical, heading] of [
  ['/guides/mysql-mcp-server/', '/guides/mcp-server/', 'Connect an AI assistant to your database with MCP'],
  ['/fr/guides/serveur-mcp-mysql/', '/fr/guides/serveur-mcp/', 'Connecter un assistant IA à votre base via MCP'],
]) {
  test(`redirects ${legacy} to the database-agnostic MCP guide`, async ({ page }) => {
    await page.goto(legacy)
    await expect(page).toHaveURL(new RegExp(canonical + '$'))
    await expect(page.getByRole('heading', { level: 1, name: heading })).toBeVisible()
    for (const engine of ['MySQL', 'SingleStore', 'PostgreSQL', 'SQLite']) {
      await expect(page.locator('.article-content')).toContainText(engine)
    }
  })
}
