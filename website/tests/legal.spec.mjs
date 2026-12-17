import { expect, test } from '@playwright/test'

for (const { en, fr, english, french, section } of [
  {
    en: '/legal-notice/',
    fr: '/fr/mentions-legales/',
    english: 'Legal notice',
    french: 'Mentions légales',
    section: 'Hébergement et diffusion',
  },
  {
    en: '/privacy/',
    fr: '/fr/confidentialite/',
    english: 'Privacy policy',
    french: 'Politique de confidentialité',
    section: 'Application et connexions aux bases',
  },
]) {
  test(`opens ${english} from the footer and switches to the equivalent French page`, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 800 })
    await page.goto('/download/')
    const footer = page.getByRole('contentinfo')
    await footer.getByRole('link', { name: english, exact: true }).click()
    await expect(page).toHaveURL(new RegExp(`${en}$`))
    await expect(page.getByRole('heading', { name: english, level: 1 })).toBeVisible()

    await page.getByRole('link', { name: 'Lire en français' }).click()
    await expect(page).toHaveURL(new RegExp(`${fr}$`))
    await expect(page.getByRole('heading', { name: french, level: 1 })).toBeVisible()
    await expect(page.getByRole('heading', { name: section })).toBeVisible()
    await expect(footer.getByRole('link', { name: french, exact: true })).toHaveAttribute('aria-current', 'page')
    await expect(page.getByRole('main').getByRole('link', { name: 'hello@sebastienfontaine.me' }).first()).toBeVisible()
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390)
  })
}
