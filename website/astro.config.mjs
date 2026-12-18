import { defineConfig } from 'astro/config';
import { guideRedirects } from './src/data/guide-redirects.mjs';

export default defineConfig({
  site: process.env.TABLEBEE_SITE_URL || 'https://tablebee.dev',
  output: 'static',
  trailingSlash: 'always',
  redirects: Object.fromEntries(Object.entries(guideRedirects).map(([from, destination]) => [from, { destination, status: 301 }])),
  devToolbar: { enabled: false },
});
