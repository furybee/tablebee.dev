import { computed, watch } from 'vue'
import { accountEn, accountFr } from './account-messages'
import { schemaEn, schemaFr } from './schema-messages'
import { workbenchEn, workbenchFr } from './workbench-messages'
import { locale } from './settings'
import { workspaceEn, workspaceFr } from './workspace-messages'

const fr = {
  ...workspaceFr,
  ...accountFr,
  ...schemaFr,
  ...workbenchFr,
  offline: 'Hors connexion', disconnect: 'Déconnecter', newConnection: 'Nouvelle connexion',
  panels: 'Panneaux', explorer: 'Explorateur', history: 'Historique', refreshSchema: 'Actualiser le schéma',
  workspaceTabs: 'Onglets de travail', settings: 'Réglages', interfaceLanguage: 'Langue de l’interface',
  interfaceLanguageHelp: 'Les dates et les nombres suivent aussi cette langue.',
  updates: 'Mises à jour', updateVersion: 'Version installée · {version}', updateCheck: 'Rechercher une mise à jour',
  updateChecking: 'Recherche en cours…', updateCurrent: 'TableBee est à jour.', updateAvailable: 'Version {version} disponible',
  updateInstall: 'Installer et redémarrer', updateRestart: 'Redémarrer TableBee', updateInstalling: 'Installation en cours…',
  updateProgress: 'Téléchargement · {percent} %', updateBlocked: 'Terminez les opérations et traitez les modifications en attente avant de continuer.',
  updateCheckFailed: 'Impossible de vérifier les mises à jour.', updateInstallFailed: 'La mise à jour a échoué. Réessayez.',
  updateRestartFailed: 'La mise à jour est installée. Redémarrez TableBee pour l’appliquer.',
  noConnections: 'Aucune connexion', connectMysql: 'Connecter MySQL', browseDatabase: 'Base à parcourir',
  chooseDatabase: 'Choisir une base', filterTables: 'Filtrer les tables', loadingSchema: 'Chargement du schéma…',
  noMatches: 'Aucune correspondance', noTables: 'Aucune table', view: 'Vue',
  explorerLimit: 'Liste limitée à 2 000 objets et 500 bases.', clearHistory: 'Effacer l’historique',
  emptyHistory: 'Aucune requête exécutée.', historyTooLong: 'Requête trop longue pour être restaurée',
  sqlEditor: 'Éditeur SQL', queries: 'Requêtes', queryTab: 'Requête {number}', closeTab: 'Fermer {name}',
  newQuery: 'Nouvelle requête', cancelling: 'Annulation…', stop: 'Arrêter', execute: 'Exécuter',
  results: 'Résultats', sqlResults: 'Résultats SQL', resultSet: 'Jeu de résultats', resultNumber: 'Résultat {number}',
  reading: 'Lecture en cours', sessionReset: 'La session MySQL sera rouverte à la prochaine requête.',
  clipped: 'Certaines valeurs longues ou binaires sont affichées en aperçu.',
  executed: 'Instruction exécutée', affectedRows: '{count} lignes affectées', affectedRow: '{count} ligne affectée',
  waiting: 'En attente du serveur', waitingForRows: 'Les lignes s’afficheront dès leur réception.',
  noResults: 'Aucun résultat', runForResults: 'Exécutez une requête pour afficher ses résultats.',
  connectForResults: 'Connectez-vous à MySQL pour exécuter une requête.',
  rowsRange: '{first}–{last} sur {count} lignes', rowRange: '{first}–{last} sur {count} ligne',
  receivedRowsRange: '{first}–{last} sur {count} lignes reçues', receivedRowRange: '{first}–{last} sur {count} ligne reçue',
  noRows: 'Aucune ligne', loadingPage: 'Chargement de la page…', previousPage: 'Page précédente',
  nextPage: 'Page suivante', pageNumber: 'Numéro de page', connected: 'Connecté · MySQL {version}',
  disconnected: 'Déconnecté', queryRunning: 'Requête en cours',
  mysqlConnection: 'Connexion MySQL', close: 'Fermer', cancel: 'Annuler', connectionName: 'Nom de la connexion',
  host: 'Hôte', port: 'Port', username: 'Utilisateur', password: 'Mot de passe', defaultDatabase: 'Base par défaut',
  optional: 'facultatif', databaseName: 'Nom de la base', useTls: 'Utiliser TLS', connecting: 'Connexion…',
  signIn: 'Se connecter', localMysql: 'MySQL local',
  invalidConnection: 'Vérifiez le nom, l’hôte, le port et l’utilisateur.', connectionTimeout: 'Le serveur MySQL ne répond pas.',
  explorerTimeout: 'L’exploration du schéma a dépassé le délai d’attente.',
  cancellationTimeout: 'Le serveur n’a pas confirmé l’annulation.',
  busy: 'Une opération est déjà en cours.', disconnectBusy: 'Terminez la requête en cours avant de vous déconnecter.',
  notConnected: 'Connectez-vous à MySQL.', sqlEmpty: 'Saisissez une requête SQL.',
  sqlTooLong: 'Le texte SQL dépasse la limite de 1 Mio.', resultUnavailable: 'Ce résultat n’est plus disponible.',
  invalidPage: 'Page invalide.', pageUnavailable: 'Page indisponible.',
  temporaryStorage: 'Stockage temporaire · {detail}', mysqlError: 'MySQL · {detail}',
  appError: 'Erreur TableBee · {detail}', cancelled: 'Requête annulée.',
  cancelUnconfirmed: 'Arrêt côté serveur non confirmé · {detail}', columnLimit: 'Le résultat contient plus de 512 colonnes.',
  setLimit: 'La requête a produit plus de 32 jeux de résultats.',
  cacheLimit: 'Le cache a atteint 512 Mio. Les lignes reçues restent consultables.',
  connections: 'Connexions', filterConnections: 'Filtrer les connexions', activeConnection: 'Connexion active',
  newConnectionGroup: 'Nouveau groupe', editConnectionGroup: 'Gérer le groupe {name}',
  renameConnectionGroup: 'Renommer le groupe', deleteConnectionGroup: 'Supprimer le groupe',
  deleteConnectionGroupHelp: 'Les connexions seront déplacées dans « Sans groupe ».',
  connectionGroupName: 'Nom du groupe', connectionGroupExists: 'Un groupe porte déjà ce nom.',
  connectionGroupEmpty: 'Aucune connexion dans ce groupe.', ungroupedConnections: 'Sans groupe',
  moveConnection: 'Déplacer la connexion', moveConnectionNamed: 'Déplacer {name}', editConnectionNamed: 'Modifier {name}',
  connectionActions: 'Actions pour {name}',
  connectionGroup: 'Groupe', save: 'Enregistrer', move: 'Déplacer',
  environment: 'Environnement', local: 'Local', testing: 'Test', development: 'Développement', staging: 'Préproduction', production: 'Production',
  testConnection: 'Tester', testingConnection: 'Test en cours…', connectionPassed: 'Connexion réussie · MySQL {version}',
  requiredName: 'Indiquez un nom de connexion.', requiredHost: 'Indiquez un hôte sans espace ni protocole.',
  requiredPort: 'Indiquez un port entre 1 et 65 535.', requiredUser: 'Indiquez un utilisateur.',
  formatSql: 'Formater', formatFailed: 'Le SQL n’a pas pu être formaté · {detail}',
  executeScript: 'Exécuter le script', runCurrent: 'Exécuter la sélection ou l’instruction sous le curseur',
  reviewQuery: 'Vérifier avant l’envoi', reviewStatement: 'Cette requête peut modifier des données, le schéma ou la session.',
  wideWrite: 'Au moins un UPDATE ou DELETE ne contient aucun WHERE au niveau principal.',
  confirmSend: 'Confirmer l’exécution', noStatement: 'Placez le curseur dans une instruction ou sélectionnez du SQL.',
  editorColumn: 'Colonne', editorTable: 'Table', unclosedSql: 'Fermez la chaîne, l’identifiant ou le commentaire SQL.',
  delimiterSql: 'DELIMITER est une commande du client MySQL. Sélectionnez l’instruction SQL sans cette ligne.',
}

const en: Record<keyof typeof fr, string> = {
  ...workspaceEn,
  ...accountEn,
  ...schemaEn,
  ...workbenchEn,
  offline: 'Offline', disconnect: 'Disconnect', newConnection: 'New connection',
  panels: 'Panels', explorer: 'Explorer', history: 'History', refreshSchema: 'Refresh schema',
  workspaceTabs: 'Workspace tabs', settings: 'Settings', interfaceLanguage: 'Interface language',
  interfaceLanguageHelp: 'This also changes how dates and numbers are formatted.',
  updates: 'Updates', updateVersion: 'Installed version · {version}', updateCheck: 'Check for updates',
  updateChecking: 'Checking…', updateCurrent: 'TableBee is up to date.', updateAvailable: 'Version {version} available',
  updateInstall: 'Install and restart', updateRestart: 'Restart TableBee', updateInstalling: 'Installing…',
  updateProgress: 'Downloading · {percent}%', updateBlocked: 'Finish running operations and resolve pending changes before continuing.',
  updateCheckFailed: 'Could not check for updates.', updateInstallFailed: 'The update failed. Try again.',
  updateRestartFailed: 'The update is installed. Restart TableBee to apply it.',
  noConnections: 'No connection', connectMysql: 'Connect to MySQL', browseDatabase: 'Browse database',
  chooseDatabase: 'Select a database', filterTables: 'Filter tables', loadingSchema: 'Loading schema…',
  noMatches: 'No matches', noTables: 'No tables', view: 'View',
  explorerLimit: 'List limited to 2,000 objects and 500 databases.', clearHistory: 'Clear history',
  emptyHistory: 'No queries executed.', historyTooLong: 'Query too long to restore',
  sqlEditor: 'SQL editor', queries: 'Queries', queryTab: 'Query {number}', closeTab: 'Close {name}',
  newQuery: 'New query', cancelling: 'Cancelling…', stop: 'Stop', execute: 'Run',
  results: 'Results', sqlResults: 'SQL results', resultSet: 'Result set', resultNumber: 'Result {number}',
  reading: 'Receiving rows', sessionReset: 'The MySQL session will reopen on the next query.',
  clipped: 'Long and binary values may be shown as previews.',
  executed: 'Statement executed', affectedRows: '{count} rows affected', affectedRow: '{count} row affected',
  waiting: 'Waiting for the server', waitingForRows: 'Rows will appear as they arrive.',
  noResults: 'No results', runForResults: 'Run a query to see its results.',
  connectForResults: 'Connect to MySQL to run a query.',
  rowsRange: '{first}–{last} of {count} rows', rowRange: '{first}–{last} of {count} row',
  receivedRowsRange: '{first}–{last} of {count} rows received', receivedRowRange: '{first}–{last} of {count} row received',
  noRows: 'No rows', loadingPage: 'Loading page…', previousPage: 'Previous page',
  nextPage: 'Next page', pageNumber: 'Page number', connected: 'Connected · MySQL {version}',
  disconnected: 'Disconnected', queryRunning: 'Query running',
  mysqlConnection: 'MySQL connection', close: 'Close', cancel: 'Cancel', connectionName: 'Connection name',
  host: 'Host', port: 'Port', username: 'Username', password: 'Password', defaultDatabase: 'Default database',
  optional: 'optional', databaseName: 'Database name', useTls: 'Use TLS', connecting: 'Connecting…',
  signIn: 'Connect', localMysql: 'Local MySQL',
  invalidConnection: 'Check the name, host, port and username.', connectionTimeout: 'The MySQL server did not respond.',
  explorerTimeout: 'Loading the schema timed out.',
  cancellationTimeout: 'The server did not confirm cancellation.',
  busy: 'Another operation is in progress.', disconnectBusy: 'Finish the running query before disconnecting.',
  notConnected: 'Connect to MySQL.', sqlEmpty: 'Enter a SQL query.',
  sqlTooLong: 'The SQL text exceeds the 1 MiB limit.', resultUnavailable: 'This result is no longer available.',
  invalidPage: 'Invalid page.', pageUnavailable: 'Page unavailable.',
  temporaryStorage: 'Temporary storage · {detail}', mysqlError: 'MySQL · {detail}',
  appError: 'TableBee error · {detail}', cancelled: 'Query cancelled.',
  cancelUnconfirmed: 'Server cancellation unconfirmed · {detail}', columnLimit: 'The result has more than 512 columns.',
  setLimit: 'The query produced more than 32 result sets.',
  cacheLimit: 'The cache reached 512 MiB. Received rows remain available.',
  connections: 'Connections', filterConnections: 'Filter connections', activeConnection: 'Active connection',
  newConnectionGroup: 'New group', editConnectionGroup: 'Manage group {name}',
  renameConnectionGroup: 'Rename group', deleteConnectionGroup: 'Delete group',
  deleteConnectionGroupHelp: 'Connections will move to Ungrouped.',
  connectionGroupName: 'Group name', connectionGroupExists: 'A group already has this name.',
  connectionGroupEmpty: 'This group has no connections.', ungroupedConnections: 'Ungrouped',
  moveConnection: 'Move connection', moveConnectionNamed: 'Move {name}', editConnectionNamed: 'Edit {name}',
  connectionActions: 'Actions for {name}',
  connectionGroup: 'Group', save: 'Save', move: 'Move',
  environment: 'Environment', local: 'Local', testing: 'Test', development: 'Development', staging: 'Staging', production: 'Production',
  testConnection: 'Test', testingConnection: 'Testing…', connectionPassed: 'Connection succeeded · MySQL {version}',
  requiredName: 'Enter a connection name.', requiredHost: 'Enter a host without spaces or a protocol.',
  requiredPort: 'Enter a port between 1 and 65,535.', requiredUser: 'Enter a username.',
  formatSql: 'Format', formatFailed: 'Could not format the SQL · {detail}',
  executeScript: 'Run script', runCurrent: 'Run the selection or the statement at the cursor',
  reviewQuery: 'Review before sending', reviewStatement: 'This query can change data, the schema, or the session.',
  wideWrite: 'At least one UPDATE or DELETE has no top-level WHERE.',
  confirmSend: 'Confirm execution', noStatement: 'Place the cursor in a statement or select SQL.',
  editorColumn: 'Column', editorTable: 'Table', unclosedSql: 'Close the SQL string, identifier, or comment.',
  delimiterSql: 'DELIMITER is a MySQL client command. Select the SQL statement without that line.',
}

const dictionaries = { fr, en } as const
export type Message = keyof typeof fr
type Variables = Record<string, string | number>

watch(locale, (language) => {
  document.documentElement.lang = language
}, { immediate: true })

export const number = computed(() => new Intl.NumberFormat(locale.value))
export const duration = computed(() => new Intl.NumberFormat(locale.value, { maximumFractionDigits: 2 }))
export const clock = computed(() => new Intl.DateTimeFormat(locale.value, { hour: '2-digit', minute: '2-digit', second: '2-digit' }))

export function t(key: Message, values: Variables = {}): string {
  return dictionaries[locale.value][key].replace(/\{(\w+)\}/g, (original, name: string) => (
    Object.hasOwn(values, name) ? String(values[name]) : original
  ))
}

export function translatedIssue(value: unknown): string {
  if (value && typeof value === 'object' && 'code' in value && typeof value.code === 'string'
    && Object.hasOwn(fr, value.code)) {
    const detail = 'detail' in value && typeof value.detail === 'string' ? value.detail : ''
    return t(value.code as Message, { detail })
  }
  return typeof value === 'string' ? value : value instanceof Error ? value.message : t('appError', { detail: String(value) })
}
