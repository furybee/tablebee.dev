import { expect, test } from '@playwright/test'

const base = '/releases/0.1.1-deadbee'

test('renders only compatible local builds and shows the macOS opening guide', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 800 })
  await page.route('/releases/latest.json', (route) => route.fulfill({ json: {
    version: '0.1.1',
    builds: {
      'macos-arm64': { url: `${base}/arm.dmg` },
      'linux-deb': { url: 'https://fixture.invalid/tablebee.deb' },
      'windows-x64': { url: `${base}/wrong.dmg` },
      'linux-appimage': { url: `${base}/tablebee.AppImage` },
    },
  }}))
  await page.goto('/fr/telechargement/')
  await expect(page.locator('[data-release-version]')).toBeVisible()
  await expect(page.locator('[data-build]:visible a[download]')).toHaveCount(2)
  await expect(page.locator('[data-build="macos-arm64"] a')).toHaveAttribute('href', `${base}/arm.dmg`)
  const notice = page.locator('[data-macos-install]')
  await expect(notice).toBeVisible()
  await notice.locator('summary').click()
  await expect(notice.locator('code')).toContainText('/Applications/TableBee.app')
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390)
})

test('keeps the macOS opening guide hidden for a notarized download', async ({ page }) => {
  await page.route('/releases/latest.json', (route) => route.fulfill({ json: {
    version: '0.1.1',
    builds: { 'macos-arm64': { url: `${base}/arm.dmg`, notarized: true } },
  }}))
  await page.goto('/download/')
  await expect(page.locator('[data-build="macos-arm64"]')).toBeVisible()
  await expect(page.locator('[data-macos-install]')).toBeHidden()
})

test('shows a loading error if the manifest is unavailable', async ({ page }) => {
  await page.route('/releases/latest.json', (route) => route.fulfill({ status: 503 }))
  await page.goto('/download/')
  await expect(page.locator('[data-download-error]')).toBeVisible()
  await expect(page.locator('[data-build]:visible')).toHaveCount(0)
})
