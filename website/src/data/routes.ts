import { guideRoutes, guidesPath } from './guides';
import { downloadPath, languages, pathFor } from './site';

export const indexablePaths = [
  ...languages.flatMap(lang => [pathFor(lang), guidesPath(lang), downloadPath(lang)]),
  ...guideRoutes,
];
