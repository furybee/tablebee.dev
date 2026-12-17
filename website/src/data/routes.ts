import { guideRoutes, guidesPath } from './guides';
import { legalPages, legalPath } from './legal';
import { downloadPath, languages, pathFor } from './site';

export const indexablePaths = [
  ...languages.flatMap(lang => [pathFor(lang), guidesPath(lang), downloadPath(lang)]),
  ...guideRoutes,
  ...languages.flatMap(lang => legalPages.map(page => legalPath(lang, page[lang].slug))),
];
