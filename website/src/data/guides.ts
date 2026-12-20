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
        {title: 'Browse data and run queries', text: 'Browse and filter paginated tables, stream SQL results, and export tables or cached results to CSV. Open the SQL editor to run scripts or modify the schema. The local MCP server can use the active connection.'},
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
        {title: 'Explorer les données et exécuter des requêtes', text: 'Parcourez et filtrez les tables paginées, affichez les résultats SQL au fil de l’exécution et exportez les tables ou les résultats en cache en CSV. Ouvrez l’éditeur SQL pour exécuter des scripts ou modifier le schéma. Le serveur MCP local peut utiliser la connexion active.'},
      ],
    },
  },
  {
    icon: 'terminal',
    en: {
      slug: 'sql-editor',
      title: 'SQL Editor and Execution Plans | TableBee',
      heading: 'Write and inspect SQL queries',
      description: 'Run SQL statements and scripts, save queries by connection and use execution plans to inspect how your database runs a query.',
      sections: [
        {title: 'Run a statement or script', text: 'Open a SQL tab for your active connection. Press ⌘ Enter on macOS or Ctrl Enter on Windows and Linux to run the selection or the statement under the cursor. Choose Run script to send the full editor contents. TableBee shows a review before sending statements that may change data or the session.'},
        {title: 'Save a query for later', text: 'Save a query to the connection’s favorites. TableBee restores SQL tabs and drafts when you reopen the connection. For MySQL, SingleStore and SQLite, the editor can prompt for a named value such as :start_date.', code: 'SELECT id, created_at\nFROM orders\nWHERE created_at >= :start_date\nORDER BY created_at DESC;'},
        {title: 'Inspect the execution plan', text: 'Choose Execution plan for a SELECT. Check the scans and indexes reported by your engine. Compare the current plan with the previous plan in the same tab after adjusting a query or index.'},
      ],
    },
    fr: {
      slug: 'editeur-sql',
      title: 'Éditeur SQL et plans d’exécution | TableBee',
      heading: 'Écrire et analyser des requêtes SQL',
      description: 'Exécutez des requêtes et des scripts SQL, enregistrez-les par connexion et analysez leur exécution avec les plans de votre moteur.',
      sections: [
        {title: 'Exécuter une instruction ou un script', text: 'Ouvrez un onglet SQL dans la connexion active. Utilisez ⌘ Entrée sur macOS ou Ctrl Entrée sur Windows et Linux pour exécuter la sélection ou l’instruction sous le curseur. Exécuter le script envoie tout le contenu. TableBee demande une validation avant d’envoyer une instruction qui peut modifier les données ou la session.'},
        {title: 'Enregistrer une requête pour plus tard', text: 'Ajoutez une requête aux favoris de la connexion. TableBee restaure ses onglets SQL et brouillons à la réouverture. Sur MySQL, SingleStore et SQLite, l’éditeur peut demander la valeur d’un paramètre nommé comme :date_debut.', code: 'SELECT id, created_at\nFROM orders\nWHERE created_at >= :date_debut\nORDER BY created_at DESC;'},
        {title: 'Consulter le plan d’exécution', text: 'Choisissez Plan d’exécution pour un SELECT. Examinez les parcours et les index indiqués par le moteur. Comparez le plan actuel au précédent dans le même onglet après un changement de requête ou d’index.'},
      ],
    },
  },
  {
    icon: 'grid',
    en: {
      slug: 'table-browser',
      title: 'Browse Tables and Export CSV or SQL | TableBee',
      heading: 'Browse, filter and export tables',
      description: 'Browse and filter tables, copy rows as JSON, CSV or INSERT, export CSV, JSON and SQL, and preview CSV imports.',
      sections: [
        {title: 'Find the rows and columns you need', text: 'Open a table from the connection explorer. Select the columns to display, add filters and choose a sort order. Pagination loads one page at a time.'},
        {title: 'Inspect rows and table structure', text: 'Select a row to read its fields in the side panel. Open Structure to inspect column definitions, indexes and foreign keys reported by the database.'},
        {title: 'Copy rows and save table views', text: 'Right-click a row or selection to copy it as JSON or CSV. For a table with a stable row key, you can also copy the full row as an INSERT statement. Save table views to reuse filters, sort order and visible columns.'},
        {title: 'Export tables and databases', text: 'Right-click a table in the explorer and choose Export table. Export a filtered selection or the entire table as CSV, JSON or SQL. In SQL, select structure, data and optional DROP IF EXISTS statements. Database dumps use mysqldump for MySQL and SingleStore, pg_dump for PostgreSQL, and a database snapshot for SQLite.'},
        {title: 'Preview a CSV import', text: 'Right-click the destination table and choose Import CSV. Choose a file, map its columns and check any rejected records. Stage the valid batch for review before writing it to the database.'},
      ],
    },
    fr: {
      slug: 'explorer-tables',
      title: 'Exploration des tables et export CSV ou SQL | TableBee',
      heading: 'Explorer, filtrer et exporter des tables',
      description: 'Explorez et filtrez vos tables, copiez des lignes en JSON, CSV ou INSERT, exportez en CSV, JSON ou SQL et prévisualisez les imports CSV.',
      sections: [
        {title: 'Retrouver les lignes et les colonnes utiles', text: 'Ouvrez une table depuis l’explorateur de la connexion. Choisissez les colonnes à afficher, ajoutez des filtres et choisissez un ordre de tri. La grille charge une page à la fois.'},
        {title: 'Inspecter une ligne et la structure de la table', text: 'Sélectionnez une ligne pour lire ses champs dans le panneau latéral. Ouvrez Structure pour consulter les définitions de colonnes, les index et les clés étrangères fournis par la base.'},
        {title: 'Copier des lignes et enregistrer des vues', text: 'Faites un clic droit sur une ligne ou une sélection pour la copier en JSON ou CSV. Si la table a une clé de ligne stable, vous pouvez copier la ligne complète en INSERT. Les vues enregistrées conservent les filtres, le tri et les colonnes visibles.'},
        {title: 'Exporter des tables et des bases', text: 'Faites un clic droit sur une table de l’explorateur pour l’exporter. Exportez les lignes filtrées ou la table entière en CSV, JSON ou SQL. En SQL, cochez la structure, les données ou l’ajout de DROP IF EXISTS. Les dumps utilisent mysqldump pour MySQL et SingleStore, pg_dump pour PostgreSQL et une copie de la base pour SQLite.'},
        {title: 'Prévisualiser un import CSV', text: 'Faites un clic droit sur la table de destination et choisissez Importer un CSV. Sélectionnez un fichier, faites correspondre les colonnes et vérifiez les lignes rejetées. Préparez le lot valide pour le relire avant son écriture en base.'},
      ],
    },
  },
  {
    icon: 'link',
    en: {
      slug: 'mcp-server',
      title: 'Local MCP Server for SQL Databases | TableBee',
      heading: 'Connect an AI assistant to your database with MCP',
      description: 'Connect Codex, Claude Code or another MCP client to the local TableBee server and use the database connection active in the desktop app.',
      sections: [
        {title: 'Start the local MCP server', text: 'In TableBee, open Settings → MCP, choose a port and select Start. The default Streamable HTTP endpoint is shown below. The server listens on the loopback interface and starts on demand.', code: 'http://127.0.0.1:7410/mcp', reference: { label: 'Streamable HTTP', url: 'https://modelcontextprotocol.io/specification/2025-11-25/basic/transports#streamable-http' }},
        {title: 'Configure your coding assistant', text: 'Select Copy instructions for your AI. TableBee prepares configuration for Codex and Claude Code, plus the endpoint and authorization header for compatible MCP clients. The assistant uses your active MySQL, SingleStore, PostgreSQL or SQLite connection to inspect tables, run queries and read results.'},
        {title: 'Review changes on the active connection', text: 'Check the destination and SQL before applying a change. The SQL journal records MCP operations alongside actions taken in the desktop app. The database enforces the privileges of the connection, and read-only profiles also apply to MCP calls.'},
      ],
    },
    fr: {
      slug: 'serveur-mcp',
      title: 'Serveur MCP local pour bases SQL | TableBee',
      heading: 'Connecter un assistant IA à votre base via MCP',
      description: 'Reliez Codex, Claude Code ou un autre client MCP à TableBee pour utiliser la connexion active de votre application de bureau.',
      sections: [
        {title: 'Démarrer le serveur MCP local', text: 'Dans TableBee, ouvrez Réglages → MCP, choisissez un port puis cliquez sur Démarrer. Voici l’adresse Streamable HTTP par défaut. Le serveur écoute sur l’interface de bouclage et démarre à la demande.', code: 'http://127.0.0.1:7410/mcp', reference: { label: 'Streamable HTTP', url: 'https://modelcontextprotocol.io/specification/2025-11-25/basic/transports#streamable-http' }},
        {title: 'Configurer votre assistant de code', text: 'Sélectionnez Copier les instructions pour votre IA. TableBee prépare la configuration pour Codex et Claude Code, ainsi que l’adresse et l’en-tête d’autorisation pour les clients compatibles. L’assistant utilise la connexion MySQL, SingleStore, PostgreSQL ou SQLite active pour examiner les tables et interroger la base.'},
        {title: 'Relire les changements sur la connexion active', text: 'Vérifiez la connexion cible et le SQL avant d’appliquer un changement. Le journal SQL enregistre les opérations MCP avec celles de l’application. La base applique les droits de la connexion et les profils en lecture seule s’appliquent aussi aux appels MCP.'},
      ],
    },
  },
  {
    icon: 'database',
    en: {
      slug: 'connection-profiles',
      title: 'Connection Profiles, TLS and SSH | TableBee',
      heading: 'Set up your connection profiles',
      description: 'Organize saved connections by environment, configure TLS or an SSH tunnel, and set up read-only access for database inspection.',
      sections: [
        {title: 'Save a workspace for each connection', text: 'Create a profile in the Connections sidebar and name it for the environment. Group profiles to keep local, staging and production connections easy to distinguish. On macOS, Keychain can store passwords for server connections.'},
        {title: 'Connect to a server through SSH', text: 'Enable the SSH tunnel on a server connection on macOS or Linux. Enter the SSH host and user separately from the database server. TableBee uses OpenSSH with a key file or your SSH agent. The SSH host must already be approved in known_hosts. TLS continues to verify the database hostname.', reference: { label: 'OpenSSH manual', url: 'https://man.openbsd.org/ssh' }},
        {title: 'Open data with read-only access', text: 'Use the read-only profile option on MySQL or SQLite. For SingleStore and PostgreSQL, sign in with a database account that has read privileges.'},
      ],
    },
    fr: {
      slug: 'profils-connexion',
      title: 'Profils de connexion, TLS et SSH | TableBee',
      heading: 'Configurer vos profils de connexion',
      description: 'Organisez les connexions par environnement, configurez TLS ou un tunnel SSH et préparez un accès en lecture seule pour consulter les données.',
      sections: [
        {title: 'Retrouver un espace de travail par connexion', text: 'Ajoutez un profil depuis Connexions, puis donnez-lui un nom qui indique son environnement. Regroupez les profils pour retrouver facilement les bases locales, de recette et de production. Sur macOS, le Trousseau peut enregistrer les mots de passe des connexions serveur.'},
        {title: 'Passer par un serveur SSH', text: 'Activez le tunnel SSH dans un profil serveur sur macOS ou Linux. Saisissez l’hôte et l’utilisateur SSH séparément de ceux de la base. TableBee s’appuie sur OpenSSH avec une clé ou l’agent SSH. L’hôte SSH doit déjà figurer parmi les hôtes approuvés dans known_hosts. TLS continue de vérifier le nom du serveur de base de données.', reference: { label: 'Manuel OpenSSH', url: 'https://man.openbsd.org/ssh' }},
        {title: 'Consulter les données en lecture seule', text: 'Activez Lecture seule dans un profil MySQL ou SQLite. Avec SingleStore ou PostgreSQL, connectez-vous avec un compte qui dispose des droits de lecture.'},
      ],
    },
  },
];

export const guidesPath = (lang: Lang) => pathFor(lang, 'guides');
export const guidePath = (lang: Lang, slug: string) => pathFor(lang, 'guides/' + slug);
export const guideRoutes = languages.flatMap(lang => guides.map(guide => guidePath(lang, guide[lang].slug)));
