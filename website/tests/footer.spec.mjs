import { expect, test } from '@playwright/test'

for (const { path, language, source, headline } of [
  { path: '/', language: 'en', source: 'Source code on GitHub', headline: 'TableBee is going open source' },
  { path: '/fr/', language: 'fr', source: 'Code source sur GitHub', headline: 'TableBee passe en open source' },
]) {
  test(`shows the project, FuryBee and the three donation options in ${language}`, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 800 })
    await page.goto(path)
    const footer = page.getByRole('contentinfo')
    await expect(footer.getByRole('heading', { name: headline })).toBeVisible()
    await expect(footer.getByRole('link', { name: source })).toHaveAttribute('href', 'https://github.com/furybee/tablebee.dev')
    await expect(footer.getByRole('link', { name: /GPLv3/ })).toHaveAttribute('href', 'https://spdx.org/licenses/GPL-3.0-only.html')
    const branding = footer.getByRole('link', { name: 'FuryBee' })
    await expect(branding).toHaveAttribute('href', 'https://furybee.org/')
    await expect.poll(() => branding.getByRole('img').evaluate((image) => image.naturalWidth)).toBeGreaterThan(0)
    await expect(footer.getByRole('link', { name: /Buy Me a Coffee/ })).toHaveAttribute('href', 'https://www.buymeacoffee.com/xyugxh7bk')
    await expect(footer.getByRole('link', { name: /Stripe/ })).toHaveAttribute('href', 'https://donate.stripe.com/fZeg1Sgml971dbieUU')
    await expect(footer.getByRole('link', { name: /PayPal/ })).toHaveAttribute('href', 'https://www.paypal.com/donate/?hosted_button_id=T7KZA4MLT5XTU')
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390)
  })
}
