# TableBee website

The static Astro site introduces TableBee and its local MCP server in English and French. The interactive MySQL demo uses sample data. MySQL is supported today, with SQLite, PostgreSQL and SingleStore planned.

[Live site](https://tablebee.dev/) · [Downloads](https://tablebee.dev/download/) · [Desktop project](../README.md)

## Development

Use Node.js 24.22.1 or later with pnpm 12.29.0.

```sh
cd website
pnpm install --frozen-lockfile
pnpm run dev
pnpm run verify
```

The build writes to `website/dist/`. Verification checks internal links, sitemap coverage, canonical and reciprocal language links, metadata, structured data and social preview images.

Run the browser tests from the repository root. They use the compiled site and mock the release manifest when testing downloads.

```sh
npm ci
npx playwright install --only-shell chromium
npm run test:site
```

## Deployment

- Set `TABLEBEE_SITE_URL` at build time to use a domain other than `https://tablebee.dev`.
- Page and FAQ copy lives in [`src/data/site.ts`](src/data/site.ts), guides in [`src/data/guides.ts`](src/data/guides.ts), and legal copy in [`src/data/legal.ts`](src/data/legal.ts).
- The build generates `sitemap.xml`, `robots.txt` and `llms.txt`. Serve `dist/` at the site root with an index document for directory URLs and `404.html` as the error page.

The **TableBee builds** workflow uploads the tested site as the `tablebee-website` artifact. The [Nginx and Compose configuration](deploy/) serves the release selected by `releases/current` on the existing Traefik network. In the FuryBee deployment, the site is under `/data/projects/beebot/tablebee` on Forge.

## Publishing installers

From the repository root, run `node website/scripts/publish-downloads.mjs RUN_ID` with the ID of a successful **TableBee builds** workflow on `develop` or `main`. The publisher uses GitHub CLI and SSH to copy the installers and SHA-256 checksums into a versioned directory on Forge. It updates `/releases/latest.json` after verifying the files. Both download pages read this manifest when they load.

Use `--available` to publish the completed platforms of the same build when additional platforms are still running. A complete signed release also updates `/releases/updater.json`. It lists the macOS update archives, Windows NSIS installer and Linux packages with signatures bound to their version. Installed applications verify them against TableBee's bundled Tauri public key.

For a release distributed under GPLv3, provide the corresponding source alongside the download links. If the source is hosted on GitHub, link to the tag or exact commit used to build the binaries so recipients can retrieve the same source and build scripts.
