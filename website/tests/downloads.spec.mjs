import { expect, test } from '@playwright/test'

const base = '/releases/0.1.1-deadbee'
const commit = '0123456789abcdef0123456789abcdef01234567'

async function simulateDesktop(page, { platform, architecture, userAgent, maxTouchPoints = 0 }) {
  await page.addInitScript(({ platform, architecture, userAgent, maxTouchPoints }) => {
    Object.defineProperties(navigator, {
      platform: { value: platform },
      userAgent: { value: userAgent ?? '' },
      userAgentData: {
        value: architecture ? {
          platform,
          getHighEntropyValues: async () => ({ architecture, bitness: '64' }),
        } : undefined,
      },
      maxTouchPoints: { value: maxTouchPoints },
      clipboard: { value: { writeText: async text => { window.copiedDownloadCommand = text } } },
    })
  }, { platform, architecture, userAgent, maxTouchPoints })
}

const serveBuilds = (page, builds) => page.route('/releases/latest.json', route =>
  route.fulfill({ json: { version: '0.1.1', commit, builds } }))

test('recommends Apple Silicon and displays the macOS notice without expanding it', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 800 })
  await simulateDesktop(page, { platform: 'macOS', architecture: 'arm' })
  await serveBuilds(page, {
    'macos-arm64': { url: `${base}/arm.dmg` },
    'linux-deb': { url: 'https://fixture.invalid/tablebee.deb' },
    'windows-x64': { url: `${base}/wrong.dmg` },
    'linux-appimage': { url: `${base}/tablebee.AppImage` },
  })
  await page.goto('/fr/telechargement/')
  await expect(page.getByRole('link', { name: 'Télécharger pour macOS (Apple Silicon)' })).toHaveAttribute('href', `${base}/arm.dmg`)
  await expect(page.locator('[data-release-version]')).toBeVisible()
  await expect(page.getByText('Les installateurs de préversion')).toHaveCount(0)
  await expect(page.getByRole('link', { name: 'Code source', exact: true })).toHaveAttribute('href', `https://github.com/furybee/tablebee.dev/tree/${commit}`)
  await expect(page.locator('[data-build]:visible a[download]')).toHaveCount(2)
  const notice = page.locator('[data-macos-install]')
  await expect(notice).toContainText('App non notariée par Apple.')
  await expect(notice.getByRole('heading')).toHaveCount(0)
  await expect(notice.locator('code')).toBeVisible()
  await page.getByRole('button', { name: 'Copier' }).click()
  await expect(page.getByText('Commande copiée.')).toBeVisible()
  expect(await page.evaluate(() => window.copiedDownloadCommand)).toBe('xattr -cr /Applications/TableBee.app')
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390)
})

test('recommends Intel and hides the macOS notice for notarized downloads', async ({ page }) => {
  await simulateDesktop(page, { platform: 'macOS', architecture: 'x86' })
  await serveBuilds(page, {
    'macos-arm64': { url: `${base}/arm.dmg`, notarized: true },
    'macos-x64': { url: `${base}/intel.dmg`, notarized: true },
  })
  await page.goto('/download/')
  await expect(page.getByRole('link', { name: 'Download for macOS (Intel)' })).toHaveAttribute('href', `${base}/intel.dmg`)
  await expect(page.locator('[data-macos-install]')).toBeHidden()
})

test('lets Safari users choose when the Mac processor is unknown', async ({ page }) => {
  await simulateDesktop(page, { platform: 'MacIntel', userAgent: 'Macintosh; Intel Mac OS X' })
  await serveBuilds(page, {
    'macos-arm64': { url: `${base}/arm.dmg` },
    'macos-x64': { url: `${base}/intel.dmg` },
  })
  await page.goto('/download/')
  await expect(page.getByRole('link', { name: 'Choose an installer' })).toHaveAttribute('href', '#installers')
  await expect(page.locator('[data-build]:visible')).toHaveCount(2)
  await expect(page.locator('[data-macos-install] code')).toBeVisible()
})

for (const [platform, expected, label] of [
  ['Windows', 'tablebee.exe', 'Download for Windows (x64)'],
  ['Linux', 'tablebee.AppImage', 'Download for Linux (x64)'],
]) {
  test(`recommends the default ${platform} installer`, async ({ page }) => {
    await simulateDesktop(page, { platform, architecture: 'x86' })
    await serveBuilds(page, {
      'windows-x64': { url: `${base}/tablebee.exe` },
      'linux-appimage': { url: `${base}/tablebee.AppImage` },
      'linux-deb': { url: `${base}/tablebee.deb` },
    })
    await page.goto('/download/')
    await expect(page.getByRole('link', { name: label })).toHaveAttribute('href', `${base}/${expected}`)
    await expect(page.locator('[data-build]:visible')).toHaveCount(3)
  })
}

test('shows a loading error if the manifest is unavailable', async ({ page }) => {
  await page.route('/releases/latest.json', route => route.fulfill({ status: 503 }))
  await page.goto('/download/')
  await expect(page.locator('[data-download-error]')).toBeVisible()
  await expect(page.locator('[data-build]:visible')).toHaveCount(0)
})

test('places the homepage demo next to the download and above the other formats', async ({ page }) => {
  await simulateDesktop(page, { platform: 'macOS', architecture: 'arm' })
  await serveBuilds(page, {
    'macos-arm64': { url: `${base}/arm.dmg` },
    'macos-x64': { url: `${base}/intel.dmg` },
    'windows-x64': { url: `${base}/tablebee.exe` },
  })
  await page.goto('/fr/')
  const hero = page.locator('.hero')
  await expect(hero.getByRole('link', { name: 'Télécharger pour macOS (Apple Silicon)' })).toHaveAttribute('href', `${base}/arm.dmg`)
  await expect(hero.locator('[data-macos-install] code')).toBeVisible()
  await expect(hero.locator('[data-build]:visible')).toHaveCount(2)
  await expect(hero.locator('[data-build="macos-arm64"]')).toBeHidden()
  await expect(hero.getByRole('link', { name: 'Explorer l’interface' })).toHaveAttribute('href', '#workspace')
  const cta = await hero.locator('[data-recommended]').boundingBox()
  const demo = await hero.locator('#workspace').boundingBox()
  const instructions = await hero.locator('[data-macos-install]').boundingBox()
  const installers = await hero.locator('#installers').boundingBox()
  expect(demo.x).toBeGreaterThan(cta.x + cta.width)
  expect(instructions.y).toBeGreaterThanOrEqual(demo.y + demo.height)
  expect(installers.y).toBeGreaterThanOrEqual(instructions.y + instructions.height)
})

test('keeps the homepage downloads link when the manifest offers no installers', async ({ page }) => {
  await serveBuilds(page, {})
  await page.goto('/')
  const hero = page.locator('.hero')
  await expect(hero.getByRole('link', { name: 'Downloads' })).toHaveAttribute('href', '/download/')
  await expect(hero.locator('#installers')).toBeHidden()
})
