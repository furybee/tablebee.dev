import { expect, test } from './fixtures.mjs'

test('persists language and appearance across reloads', async ({ page }) => {
  await page.goto('/')
  await page.getByRole('button', { name: 'Réglages', exact: true }).click()
  await page.getByRole('combobox', { name: 'Thème' }).selectOption('light')
  await page.getByText('English', { exact: true }).click()
  const settings = page.getByRole('button', { name: 'Settings', exact: true })
  await expect(settings).toBeVisible()
  await page.reload()
  await expect(page.locator('html')).toHaveAttribute('lang', 'en')
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light')
  await settings.click()
  await expect(page.getByRole('radio', { name: 'English' })).toBeChecked()
  await expect(page.getByRole('combobox', { name: 'Theme' })).toHaveValue('light')
})
