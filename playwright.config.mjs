import { defineConfig } from '@playwright/test'

const port = 4173
const url = `http://127.0.0.1:${port}`

export default defineConfig({
  testDir: './tests/ui',
  fullyParallel: true,
  forbidOnly: Boolean(process.env.CI),
  workers: 2,
  timeout: 45_000,
  use: {
    baseURL: url,
    locale: 'fr-FR',
    reducedMotion: 'reduce',
    trace: 'retain-on-failure',
  },
  projects: [
    { name: 'desktop', use: { viewport: { width: 1280, height: 820 } } },
    { name: 'compact', use: { viewport: { width: 760, height: 530 } } },
  ],
  webServer: {
    command: `npm run build && npm exec -- vite preview --host 127.0.0.1 --port ${port} --strictPort`,
    url,
    timeout: 90_000,
  },
})
