import { defineConfig } from 'astro/config';

export default defineConfig({
  site: process.env.TABLEBEE_SITE_URL || 'https://tablebee.dev',
  output: 'static',
  trailingSlash: 'always',
  devToolbar: { enabled: false },
});
