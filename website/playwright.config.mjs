import { defineConfig } from '@playwright/test'

const port = 4174
const url = `http://127.0.0.1:${port}`

export default defineConfig({
  testDir: './tests',
  forbidOnly: Boolean(process.env.CI),
  workers: 2,
  use: { baseURL: url, trace: 'retain-on-failure' },
  webServer: {
    command: `node ../node_modules/vite/bin/vite.js preview --host 127.0.0.1 --port ${port} --strictPort`,
    url,
  },
})
