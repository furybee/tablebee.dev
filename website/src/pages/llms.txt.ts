import type { APIRoute } from 'astro';
import { guides, guidePath, guidesPath } from '../data/guides';
import { copy, downloadPath, languages, pathFor } from '../data/site';

export const GET: APIRoute = ({ site }) => {
  const url = (path: string) => new URL(path, site).href;
  const sections = languages.map(lang => [
    lang === 'en' ? '## English' : '## Français',
    '',
    `- [TableBee](${url(pathFor(lang))}): ${copy[lang].description}`,
    `- [${copy[lang].guideTitle}](${url(guidesPath(lang))}): ${copy[lang].guideIntro}`,
    ...guides.map(guide => {
      const page = guide[lang];
      return `- [${page.heading}](${url(guidePath(lang, page.slug))}): ${page.description}`;
    }),
    `- [${copy[lang].downloadTitle}](${url(downloadPath(lang))}): ${copy[lang].downloadDescription}`,
  ].join('\n'));
  return new Response(`# TableBee\n\n> ${copy.en.description}\n\n${sections.join('\n\n')}\n`, {
    headers: { 'Content-Type': 'text/plain; charset=utf-8' },
  });
};
