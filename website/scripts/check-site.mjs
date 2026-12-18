import assert from 'node:assert/strict';
import { readFile, readdir } from 'node:fs/promises';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { guideRedirects } from '../src/data/guide-redirects.mjs';

const dist = fileURLToPath(new URL('../dist/', import.meta.url));
const read = file => readFile(join(dist, file), 'utf8');
const xml = await read('sitemap.xml');
const routes = [...xml.matchAll(/<loc>(.*?)<\/loc>/g)].map(([, location]) => new URL(location));
assert.ok(routes.length > 0, 'Sitemap must list indexable pages');
const site = routes[0].origin;
const sitePaths = new Set(routes.map(route => route.pathname));
const files = await readdir(dist, { recursive: true });
const htmlPaths = files.filter(file => file.endsWith('index.html')).map(file => '/' + file.slice(0, -'index.html'.length));
assert.equal(routes.length, sitePaths.size, 'Sitemap must not repeat routes');
assert.deepEqual(sitePaths, new Set(htmlPaths.filter(path => !Object.hasOwn(guideRedirects, path))), 'Sitemap must cover all indexable HTML pages');
assert.match(await read('404.html'), /content="noindex, follow"/);
assert.ok((await read('robots.txt')).includes(`Sitemap: ${site}/sitemap.xml`));
const llms = await read('llms.txt');
const pages = new Map(await Promise.all(routes.map(async route => [
  route.pathname,
  await read(route.pathname.slice(1) + 'index.html'),
])));
const tags = (html, tag) => [...html.matchAll(new RegExp(`<${tag}\\b[^>]*>`, 'g'))].map(([value]) => value);
const attr = (tag, name) => tag?.match(new RegExp(`(?:^|\\s)${name}="([^"]*)"`))?.[1];
const describe = (condition, path) => `${path}: ${condition}`;
const meta = (html, key) => attr(tags(html, 'meta').find(tag => [attr(tag, 'name'), attr(tag, 'property')].includes(key)), 'content');
const link = (html, rel, lang) => attr(tags(html, 'link').find(tag => attr(tag, 'rel') === rel && (!lang || attr(tag, 'hreflang') === lang)), 'href');
const count = value => [...value.replace(/&(?:#\d+|[a-z]+);/gi, 'x')].length;
for (const [from, destination] of Object.entries(guideRedirects)) {
  const page = await read(from.slice(1) + 'index.html');
  assert.ok(sitePaths.has(destination), describe('redirect destination exists', from));
  assert.ok(!sitePaths.has(from), describe('redirect excluded from sitemap', from));
  const refresh = tags(page, 'meta').find(tag => attr(tag, 'http-equiv') === 'refresh');
  assert.equal(new URL(attr(refresh, 'content')?.split('url=')[1], site).pathname, destination, from);
}
const titles = new Set();
const descriptions = new Set();

for (const [path, html] of pages) {
  const language = path.startsWith('/fr/') ? 'fr' : 'en';
  const canonical = new URL(path, site).href;
  const title = html.match(/<title>(.*?)<\/title>/)?.[1];
  const description = meta(html, 'description');
  assert.equal(attr(tags(html, 'html')[0], 'lang'), language, path);
  assert.equal(tags(html, 'h1').length, 1, describe('exactly one H1', path));
  assert.ok(title && count(title) >= 30 && count(title) <= 60 && !titles.has(title), describe(`unique title of 30–60 characters (${title})`, path));
  assert.ok(description && count(description) >= 70 && count(description) <= 155 && !descriptions.has(description), describe(`unique description of 70–155 characters (${description})`, path));
  titles.add(title);
  descriptions.add(description);
  assert.equal(link(html, 'canonical'), canonical, path);
  assert.equal(link(html, 'alternate', language), canonical, path);
  assert.equal(link(html, 'alternate', 'x-default'), link(html, 'alternate', 'en'), path);
  for (const locale of ['en', 'fr']) {
    const alternate = new URL(link(html, 'alternate', locale));
    assert.equal(alternate.origin, site, path);
    assert.ok(pages.has(alternate.pathname), describe('alternate exists', path));
    assert.equal(link(pages.get(alternate.pathname), 'alternate', language), canonical, describe('reciprocal hreflang', path));
  }
  assert.equal(meta(html, 'og:title'), title, path);
  assert.equal(meta(html, 'og:description'), description, path);
  assert.equal(meta(html, 'og:url'), canonical, path);
  assert.equal(meta(html, 'twitter:card'), 'summary_large_image', path);
  assert.ok(!meta(html, 'robots')?.includes('noindex'), path);
  assert.ok(llms.includes(`(${canonical})`), describe('llms.txt includes page', path));
  const image = new URL(meta(html, 'og:image'));
  assert.equal(image.origin, site, path);
  const bytes = await readFile(join(dist, image.pathname.slice(1)));
  assert.equal(bytes.readUInt32BE(16), 1200, path);
  assert.equal(bytes.readUInt32BE(20), 630, path);
  for (const rel of ['icon', 'apple-touch-icon']) {
    const icon = new URL(link(html, rel), canonical);
    assert.ok(files.includes(icon.pathname.slice(1)), describe(`missing ${rel}`, path));
  }

  const graph = JSON.parse(html.match(/<script\b[^>]*type="application\/ld\+json"[^>]*>(.*?)<\/script>/s)?.[1]);
  assert.ok(graph['@graph'].some(item => item['@type'] === 'WebSite'), path);

  for (const tag of tags(html, 'a')) {
    const href = attr(tag, 'href');
    if (!href || (!href.startsWith('/') && !href.startsWith('#'))) continue;
    const target = new URL(href, canonical);
    const targetHtml = pages.get(target.pathname);
    assert.ok(targetHtml, describe(`broken internal link ${href}`, path));
    if (target.hash) assert.ok(targetHtml.includes(`id="${target.hash.slice(1)}"`), describe(`broken anchor ${href}`, path));
  }
  for (const imageTag of tags(html, 'img')) {
    assert.ok(/\salt="[^"]*"/.test(imageTag), describe('image alt attribute', path));
    const source = new URL(attr(imageTag, 'src'), canonical);
    if (source.origin === site) assert.ok(files.includes(source.pathname.slice(1)), describe(`missing image ${source.pathname}`, path));
  }
}
console.log(`Verified ${pages.size} localized pages, SEO metadata, social images, links and index files.`);
