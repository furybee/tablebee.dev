export const SITE = {
  name: 'TableBee',
  publisher: 'FuryBee',
  publisherUrl: 'https://furybee.org/',
  repository: 'https://github.com/furybee/tablebee.dev',
  licenseUrl: 'https://spdx.org/licenses/GPL-3.0-only.html',
};

export const donationLinks = [
  { label: 'Buy Me a Coffee', href: 'https://www.buymeacoffee.com/xyugxh7bk' },
  { label: 'Stripe', href: 'https://donate.stripe.com/fZeg1Sgml971dbieUU' },
  { label: 'PayPal', href: 'https://www.paypal.com/donate/?hosted_button_id=T7KZA4MLT5XTU' },
];

export type Lang = 'en' | 'fr';
export const languages: Lang[] = ['en', 'fr'];

export const databases = {
  supported: ['MySQL'],
  planned: ['SQLite', 'PostgreSQL', 'SingleStore'],
};

const databaseList = (lang: Lang, names: string[]) => new Intl.ListFormat(lang).format(names);

export const databaseSummary = (lang: Lang) => {
  const supported = databaseList(lang, databases.supported);
  const planned = databaseList(lang, databases.planned);
  return lang === 'fr'
    ? `${supported} est pris en charge aujourd’hui. ${planned} sont prévus prochainement.`
    : `${supported} is supported today. Support for ${planned} is planned.`;
};

export const copy = {
  en: {
    title: 'TableBee — Desktop SQL Client with Local MCP',
    description: 'Desktop SQL client with a SQL editor, data grid and local MCP. MySQL support today, with SQLite, PostgreSQL and SingleStore planned.',
    hero: ['Your databases.', 'One workbench.'],
    intro: 'Write SQL, edit data and inspect schemas in one desktop client. Connect your coding assistant through a local MCP server.',
    compatibility: 'Database support', supported: 'Supported today', planned: 'Coming next',
    product: 'Workspace', guides: 'Guides', download: 'Downloads', skip: 'Skip to content',
    demo: 'Explore the workspace', demoLabel: 'Interactive preview · sample data',
    label: 'DESKTOP SQL CLIENT', section: 'From the first query to the final change.',
    sectionIntro: 'Keep your SQL, tables and execution plans together, with a connection profile for each environment.',
    guideTitle: 'TableBee guides', guideIntro: 'Work through a MySQL task, from finding an index to connecting your coding assistant.',
    faq: 'Frequently asked questions',
    downloadTitle: 'Download TableBee',
    downloadDescription: 'Download the latest TableBee desktop installers for macOS, Windows and Linux.',
    statusHeading: 'Installers by platform',
    downloadIntro: 'Choose the installer for your operating system and processor.',
    unavailable: 'No public installer yet',
    next: 'Continue exploring', by: 'A desktop app by',
    openSource: 'TableBee is going open source',
    source: 'Source code on GitHub',
    license: 'GPLv3 license',
    support: 'Donations are appreciated and help support development.',
    donate: 'Donate with {provider}',
    landingCta: 'Desktop releases', landingCtaTitle: 'Bring TableBee to your desktop.',
    launchCopy: 'Check the installer status for your platform.',
  },
  fr: {
    title: 'TableBee — Client SQL de bureau avec MCP local',
    description: 'Client SQL de bureau avec éditeur, grille de données et MCP local. MySQL est pris en charge. SQLite, PostgreSQL et SingleStore sont prévus.',
    hero: ['Vos bases de données.', 'Un seul espace de travail.'],
    intro: 'Écrivez du SQL, modifiez vos données et inspectez vos schémas dans un seul client de bureau. Connectez votre assistant de code via le serveur MCP local.',
    compatibility: 'Bases de données compatibles', supported: 'Pris en charge', planned: 'À venir',
    product: 'Espace de travail', guides: 'Guides', download: 'Téléchargements', skip: 'Aller au contenu',
    demo: 'Explorer l’interface', demoLabel: 'Aperçu interactif · données fictives',
    label: 'CLIENT SQL DE BUREAU', section: 'De la première requête à la dernière modification.',
    sectionIntro: 'Retrouvez vos requêtes, vos tables et vos plans d’exécution au même endroit, avec un profil par environnement.',
    guideTitle: 'Les guides TableBee', guideIntro: 'Apprenez à lire un plan MySQL, à modifier une table ou à connecter votre assistant de code.',
    faq: 'Questions fréquentes',
    downloadTitle: 'Télécharger TableBee',
    downloadDescription: 'Téléchargez les derniers installateurs TableBee pour macOS, Windows et Linux.',
    statusHeading: 'Installateurs par plateforme',
    downloadIntro: 'Choisissez l’installateur pour votre système et votre processeur.',
    unavailable: 'Installateur public à venir',
    next: 'À lire aussi', by: 'Une application de bureau par',
    openSource: 'TableBee passe en open source',
    source: 'Code source sur GitHub',
    license: 'Licence GPLv3',
    support: 'Vos dons sont appréciés et soutiennent le développement.',
    donate: 'Faire un don via {provider}',
    landingCta: 'Versions de bureau', landingCtaTitle: 'TableBee sur votre bureau.',
    launchCopy: 'Consultez la disponibilité des installateurs pour votre système.',
  },
};

export const pathFor = (lang: Lang, slug = '') => '/' + (lang === 'fr' ? 'fr/' : '') + (slug ? slug + '/' : '');
export const downloadPath = (lang: Lang) => pathFor(lang, lang === 'fr' ? 'telechargement' : 'download');

export const faqs = {
  en: [
    ['What is TableBee?', 'TableBee is a desktop SQL client. It brings a SQL editor, a data grid, schema tools and a query journal into a single workspace.'],
    ['Which databases does TableBee support?', databaseSummary('en')],
    ['Can I edit MySQL rows from the grid?', 'Yes. TableBee can stage cell edits, TSV pastes, inserted rows and deletions. You review the pending changes before applying them. Supported writes to InnoDB tables are applied in a transaction.'],
    ['Can TableBee handle large query results?', 'TableBee streams rows to a temporary disk cache and loads result pages as they become available. Exporting a query directly to CSV uses a dedicated connection.'],
    ['How does the local MCP server work?', 'Enable it in Settings → MCP and copy the connection instructions. Compatible assistants can use the active MySQL session. Read-only profiles restrict MCP access as well, and supported writes go through the prepare and apply workflow.'],
  ],
  fr: [
    ['Qu’est-ce que TableBee ?', 'TableBee est un client SQL de bureau. Il réunit un éditeur SQL, une grille de données, des outils de gestion du schéma et un journal des requêtes.'],
    ['Quelles bases de données TableBee prend-il en charge ?', databaseSummary('fr')],
    ['Peut-on modifier des lignes MySQL dans la grille ?', 'Oui. TableBee prépare les modifications de cellules, les collages TSV, les insertions et les suppressions. Vous relisez les changements avant de les appliquer. Les écritures prises en charge sur des tables InnoDB passent par une transaction.'],
    ['Comment TableBee gère-t-il les gros résultats SQL ?', 'TableBee écrit les lignes dans un cache temporaire sur disque et charge les pages au fur et à mesure. L’export direct d’une requête en CSV utilise une connexion dédiée.'],
    ['Comment fonctionne le serveur MCP local ?', 'Activez-le dans Réglages → MCP, puis copiez les instructions de connexion. Les assistants compatibles utilisent la session MySQL active. La lecture seule s’applique aussi au MCP et les écritures prises en charge passent par une préparation et une validation.'],
  ],
};
