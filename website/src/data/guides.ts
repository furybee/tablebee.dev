import { languages, pathFor, type Lang } from './site';

type GuidePage = {
  slug: string;
  title: string;
  heading: string;
  description: string;
  sections: { title: string; text: string; code?: string; reference?: { label: string; url: string } }[];
};

export const guides: { icon: string; en: GuidePage; fr: GuidePage }[] = [
  {
    icon: 'database',
    en: {
      slug: 'connect-singlestore-postgresql-sqlite',
      title: 'Connect SingleStore, PostgreSQL and SQLite | TableBee',
      heading: 'Connect to SingleStore, PostgreSQL and SQLite',
      description: 'Set up a SingleStore or PostgreSQL connection, or open a local SQLite database in TableBee.',
      sections: [
        {title: 'Connect to SingleStore', text: 'In Connections, select New connection and choose SingleStore as the engine. Enter the endpoint, user and database. The default port is 3306. For Helios, keep Use TLS enabled and select the CA certificate from your Cloud Portal.'},
        {title: 'Connect to PostgreSQL', text: 'Choose PostgreSQL and enter the host, user and database. The default port is 5432 and TLS is enabled by default. Select a CA certificate if your server uses a private CA. After connecting, pick a schema within the active database from the sidebar.'},
        {title: 'Open or create a SQLite database', text: 'Choose SQLite, then browse to an existing file or select New file to create a database. Choose Read only when you want to inspect an existing file. The explorer lists tables and views in the main schema.'},
        {title: 'Browse data and run queries', text: 'Browse and filter paginated tables, stream SQL results, and export tables or cached results to CSV. Use the SQL editor for row and schema changes on these three engines. The local MCP server can use the active connection.'},
      ],
    },
    fr: {
      slug: 'connexion-singlestore-postgresql-sqlite',
      title: 'Connexion SingleStore, PostgreSQL et SQLite | TableBee',
      heading: 'Se connecter à SingleStore, PostgreSQL et SQLite',
      description: 'Configurez une connexion SingleStore ou PostgreSQL, ou ouvrez un fichier SQLite dans TableBee.',
      sections: [
        {title: 'Se connecter à SingleStore', text: 'Dans Connexions, cliquez sur Nouvelle connexion et choisissez SingleStore. Saisissez l’adresse du serveur, l’utilisateur et la base. Le port par défaut est 3306. Avec Helios, gardez TLS activé et sélectionnez le certificat CA fourni dans le portail cloud.'},
        {title: 'Se connecter à PostgreSQL', text: 'Choisissez PostgreSQL, puis saisissez l’hôte, l’utilisateur et la base. Le port par défaut est 5432 et TLS est activé par défaut. Sélectionnez un certificat CA si votre serveur utilise une autorité privée. Une fois connecté, choisissez un schéma de la base active dans la barre latérale.'},
        {title: 'Ouvrir ou créer une base SQLite', text: 'Choisissez SQLite, puis ouvrez un fichier existant avec Parcourir ou créez une base avec Nouveau fichier. Activez Lecture seule pour consulter un fichier existant. L’explorateur affiche les tables et les vues du schéma main.'},
        {title: 'Explorer les données et exécuter des requêtes', text: 'Parcourez et filtrez les tables paginées, affichez les résultats SQL au fil de l’exécution et exportez les tables ou les résultats en cache en CSV. Pour modifier les données ou le schéma sur ces trois moteurs, utilisez l’éditeur SQL. Le serveur MCP local peut utiliser la connexion active.'},
      ],
    },
  },
  {
    icon: 'terminal',
    en: {
      slug: 'mysql-sql-editor',
      title: 'MySQL SQL Editor and EXPLAIN Plans | TableBee',
      heading: 'Write and inspect MySQL queries',
      description: 'Use the TableBee MySQL SQL editor to run selected statements, save named parameters and inspect index usage with EXPLAIN.',
      sections: [
        {title: 'Run one statement from the editor', text: 'Open a SQL tab and pick the active database. Press ⌘ Enter on macOS or Ctrl Enter on Windows and Linux to execute the selected SQL or the statement under the cursor. To run every statement in the editor, choose the full-script option next to Run. Autocomplete uses the tables and columns of the active schema.'},
        {title: 'Save a reusable query with named parameters', text: 'Save a query to the connection’s favorites and use a named parameter such as :start_date. TableBee asks for its value when you run the query and binds it through the MySQL driver. Reopening the connection restores the active database, SQL tabs and drafts.', code: 'SELECT id, total_cents, created_at\nFROM orders\nWHERE created_at >= :start_date\nORDER BY created_at DESC;'},
        {title: 'Check whether MySQL uses an index', text: 'Choose Execution plan from the editor menu for a SELECT. For each table, look at the access method, the index selected by MySQL and the estimated row count. The previous plan stays in the same tab for comparison after a query or index change. The row counts shown by EXPLAIN are estimates.', reference: { label: 'MySQL manual on EXPLAIN output', url: 'https://dev.mysql.com/doc/refman/8.4/en/explain-output.html' }},
      ],
    },
    fr: {
      slug: 'editeur-sql-mysql',
      title: 'Éditeur SQL MySQL et plans EXPLAIN | TableBee',
      heading: 'Écrire et analyser des requêtes MySQL',
      description: 'Exécutez une sélection SQL, réutilisez des requêtes paramétrées et analysez les index MySQL avec les plans EXPLAIN de TableBee.',
      sections: [
        {title: 'Exécuter une instruction depuis l’éditeur', text: 'Ouvrez un onglet SQL, puis choisissez la base active. Utilisez ⌘ Entrée sur macOS ou Ctrl Entrée sur Windows et Linux pour exécuter la sélection ou l’instruction sous le curseur. Le menu à côté d’Exécuter lance le script entier. L’autocomplétion utilise les tables et les colonnes du schéma actif.'},
        {title: 'Enregistrer une requête paramétrée', text: 'Placez la requête dans les favoris de la connexion et utilisez un paramètre nommé comme :date_debut. TableBee demande sa valeur à l’exécution et la transmet via le pilote MySQL. La réouverture d’une connexion restaure sa base active, ses onglets SQL et ses brouillons.', code: 'SELECT id, total_cents, created_at\nFROM orders\nWHERE created_at >= :date_debut\nORDER BY created_at DESC;'},
        {title: 'Vérifier quel index MySQL utilise', text: 'Pour un SELECT, choisissez Plan d’exécution dans le menu de l’éditeur. Pour chaque table, examinez le type d’accès, l’index retenu et le nombre estimé de lignes. Le plan précédent reste dans l’onglet pour comparer les effets d’une modification de requête ou d’index. Les nombres de lignes affichés par EXPLAIN sont des estimations.', reference: { label: 'Manuel MySQL sur les résultats d’EXPLAIN', url: 'https://dev.mysql.com/doc/refman/8.4/en/explain-output.html' }},
      ],
    },
  },
  {
    icon: 'grid',
    en: {
      slug: 'mysql-table-editor',
      title: 'MySQL Table Editor and CSV Export | TableBee',
      heading: 'Browse and edit MySQL tables',
      description: 'Filter MySQL tables, follow foreign keys, review edits to InnoDB rows and export all filtered rows to CSV with TableBee.',
      sections: [
        {title: 'Find the rows you need', text: 'Open a table from the connection explorer. Filters, sorting and pagination are handled by MySQL. Choose the visible columns to focus on the fields you need. The cell inspector formats JSON and can open a filtered view of a referenced table when a foreign key value is available.'},
        {title: 'Review edits before applying them', text: 'On an editable InnoDB table, double-click a cell or press Enter to edit it. Select a range to paste TSV, or duplicate the selected row to prepare an insert. Open the changes panel to inspect pending edits, insertions and deletions before applying them in a transaction. A read-only profile disables structured writes.'},
        {title: 'Export the filtered table to CSV', text: 'A table CSV export follows the filters, sort order and visible columns across all pages. For a SQL query, choose Run and export to stream the result on a dedicated connection, or export the result already received from the cache.'},
      ],
    },
    fr: {
      slug: 'editeur-table-mysql',
      title: 'Édition de tables MySQL et export CSV | TableBee',
      heading: 'Explorer et modifier des tables MySQL',
      description: 'Filtrez vos tables MySQL, suivez les clés étrangères, relisez vos modifications InnoDB et exportez les lignes filtrées en CSV.',
      sections: [
        {title: 'Retrouver les lignes utiles', text: 'Ouvrez une table depuis l’explorateur de la connexion. MySQL applique les filtres, le tri et la pagination. Choisissez les colonnes à afficher pour ne garder que les champs utiles. L’inspecteur met en forme le JSON et peut ouvrir la table référencée dans un onglet filtré si la valeur de clé étrangère est disponible.'},
        {title: 'Relire les modifications avant application', text: 'Dans une table InnoDB modifiable, double-cliquez sur une cellule ou pressez Entrée pour l’éditer. Sélectionnez une plage pour coller du TSV ou dupliquez une ligne pour préparer une insertion. Le panneau des changements permet de relire les éditions, insertions et suppressions avant leur application dans une transaction. Le profil en lecture seule désactive les écritures structurées.'},
        {title: 'Exporter la table filtrée en CSV', text: 'L’export de table reprend les colonnes affichées, les filtres et le tri de toutes les pages. Pour une requête SQL, Exécuter et exporter lit le résultat via une connexion dédiée. Exporter le résultat reçu reprend les lignes déjà dans le cache.'},
      ],
    },
  },
  {
    icon: 'link',
    en: {
      slug: 'mysql-mcp-server',
      title: 'Local MySQL MCP Server for AI Assistants | TableBee',
      heading: 'Connect an AI assistant to MySQL with MCP',
      description: 'Connect Codex, Claude Code or another MCP client to the local TableBee server and inspect MySQL using the active desktop connection.',
      sections: [
        {title: 'Start the local MCP server', text: 'In TableBee, open Settings → MCP, choose a port and select Start. The default Streamable HTTP endpoint is shown below. The server listens on the loopback interface and starts on demand.', code: 'http://127.0.0.1:7410/mcp', reference: { label: 'Streamable HTTP', url: 'https://modelcontextprotocol.io/specification/2025-11-25/basic/transports#streamable-http' }},
        {title: 'Use the connection instructions for your assistant', text: 'Select Copy instructions for your AI. TableBee prepares configuration for Codex and Claude Code, plus the endpoint and authorization header for compatible MCP clients. With a MySQL connection active, the assistant can inspect tables and routines, read rows, run queries and view execution plans.'},
        {title: 'Control changes through the connection profile', text: 'Use a read-only profile to restrict the session to reads, including MCP calls. For supported writes, the assistant prepares an operation, then applies it through a separate review step. The SQL journal records MCP operations alongside actions taken in the desktop app. MySQL still enforces the privileges of the account used to connect.'},
      ],
    },
    fr: {
      slug: 'serveur-mcp-mysql',
      title: 'Serveur MCP MySQL local pour assistants IA | TableBee',
      heading: 'Connecter un assistant IA à MySQL via MCP',
      description: 'Reliez Codex, Claude Code ou un autre client MCP à TableBee pour explorer MySQL via la connexion active de l’application.',
      sections: [
        {title: 'Démarrer le serveur MCP local', text: 'Dans TableBee, ouvrez Réglages → MCP, choisissez un port puis cliquez sur Démarrer. Voici l’adresse Streamable HTTP par défaut. Le serveur écoute sur l’interface de bouclage et démarre à la demande.', code: 'http://127.0.0.1:7410/mcp', reference: { label: 'Streamable HTTP', url: 'https://modelcontextprotocol.io/specification/2025-11-25/basic/transports#streamable-http' }},
        {title: 'Configurer votre assistant de code', text: 'Sélectionnez Copier les instructions pour votre IA. TableBee prépare la configuration pour Codex et Claude Code, ainsi que l’adresse et l’en-tête d’autorisation pour les clients compatibles. Lorsqu’une connexion MySQL est active, l’assistant peut examiner les tables et les routines, lire les lignes, exécuter des requêtes et consulter leurs plans.'},
        {title: 'Encadrer les changements avec le profil de connexion', text: 'Un profil en lecture seule limite aussi les appels MCP à la lecture. Pour les écritures prises en charge, l’assistant prépare l’opération puis passe par une étape distincte de validation et d’application. Le journal SQL enregistre les opérations MCP avec celles de l’application. MySQL continue d’appliquer les privilèges du compte connecté.'},
      ],
    },
  },
  {
    icon: 'database',
    en: {
      slug: 'mysql-connection-profiles',
      title: 'MySQL Connection Profiles and SSH | TableBee',
      heading: 'Set up MySQL connection profiles',
      description: 'Organize MySQL connections by environment, configure an SSH tunnel on macOS or Linux, and restrict a TableBee profile to read-only access.',
      sections: [
        {title: 'Keep an independent workspace for each environment', text: 'Add a profile in the Connections sidebar and give it a name that identifies the environment. The profile remembers the selected database, SQL tabs, drafts and journal. Group profiles to keep local, staging and production connections easy to distinguish. On macOS, you can choose to store a profile’s password in Keychain.'},
        {title: 'Connect through an SSH host on macOS or Linux', text: 'Enable SSH Tunnel on the profile. Enter the SSH host and user separately from the MySQL host and user. TableBee uses OpenSSH with a key file or your SSH agent. The SSH host must already be approved in known_hosts. When MySQL TLS is enabled, TableBee continues verifying the database server name.', reference: { label: 'OpenSSH manual', url: 'https://man.openbsd.org/ssh' }},
        {title: 'Create a profile for read-only inspection', text: 'Turn on Read-only for a profile used to inspect data. TableBee allows one read statement at a time in a read-only transaction and disables structured writes. The same restriction applies to MCP access through that profile. MySQL enforces the privileges granted to the database account.', reference: { label: 'MySQL transaction access modes', url: 'https://dev.mysql.com/doc/refman/8.4/en/set-transaction.html' }},
      ],
    },
    fr: {
      slug: 'connexion-mysql-ssh',
      title: 'Connexion MySQL avec tunnel SSH | TableBee',
      heading: 'Configurer vos connexions MySQL',
      description: 'Organisez vos connexions MySQL, configurez un tunnel SSH sur macOS ou Linux et créez des profils en lecture seule avec TableBee.',
      sections: [
        {title: 'Garder un espace de travail par environnement', text: 'Ajoutez un profil depuis la barre latérale Connexions et donnez-lui un nom qui identifie son environnement. Le profil mémorise la base active, les onglets SQL, les brouillons et le journal. Regroupez vos profils pour retrouver facilement les connexions locales, de recette et de production. Sur macOS, le trousseau peut enregistrer le mot de passe du profil.'},
        {title: 'Passer par un serveur SSH sur macOS ou Linux', text: 'Activez Tunnel SSH dans le profil. Saisissez l’hôte et l’utilisateur SSH séparément de l’hôte et de l’utilisateur MySQL. TableBee s’appuie sur OpenSSH avec une clé ou l’agent SSH. L’hôte SSH doit déjà figurer parmi les hôtes approuvés dans known_hosts. Si TLS est activé pour MySQL, TableBee continue de vérifier le nom du serveur de base de données.', reference: { label: 'Manuel OpenSSH', url: 'https://man.openbsd.org/ssh' }},
        {title: 'Créer un profil de consultation en lecture seule', text: 'Activez Lecture seule sur le profil de consultation. TableBee autorise une instruction de lecture à la fois dans une transaction en lecture seule et désactive les écritures structurées. La même restriction s’applique aux appels MCP de ce profil. MySQL contrôle les privilèges du compte utilisé pour la connexion.', reference: { label: 'Modes d’accès des transactions MySQL', url: 'https://dev.mysql.com/doc/refman/8.4/en/set-transaction.html' }},
      ],
    },
  },
];

export const guidesPath = (lang: Lang) => pathFor(lang, 'guides');
export const guidePath = (lang: Lang, slug: string) => pathFor(lang, 'guides/' + slug);
export const guideRoutes = languages.flatMap(lang => guides.map(guide => guidePath(lang, guide[lang].slug)));
