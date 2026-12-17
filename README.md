# TableBee

Client MySQL de bureau en Rust et Tauri 2. Le front Vue 3 reprend l’espace de travail de Pulsight avec des panneaux redimensionnables, des onglets SQL, Données / Structure et Routines, l’éditeur Ace et des grilles virtualisées. Les styles utilisent Tailwind CSS 4 et daisyUI 5.

## Lancer

Avec Node.js 22.12 ou plus récent, Rust stable et les [prérequis Tauri](https://v2.tauri.app/start/prerequisites/) de la plateforme.

```sh
npm ci
npm run tauri dev
```

Le script npm retrouve Cargo dans le dossier standard de rustup et dans `CARGO_HOME`. Pour utiliser `cargo` directement dans un terminal zsh où il manque au `PATH`, chargez l’environnement rustup avec `. "$HOME/.cargo/env"`.

## Site vitrine

Le [site TableBee](website/README.md) est une vitrine Astro bilingue. Les commandes de prévisualisation et la configuration de publication sont documentées dans `website/`.

Le workflow GitHub Actions **TableBee builds** génère les installateurs macOS (Intel et Apple Silicon), Windows x64 et Linux x64, ainsi que le site statique. Les builds de publication signent les mises à jour avec la clé Tauri de TableBee. La CI signe et vérifie les bundles macOS avec le certificat stable de TableBee. Ce certificat autosigné conserve l’identité de l’app entre versions. La publication Apple Developer ID et la notarisation sont indépendantes.

TableBee vérifie les mises à jour au démarrage et depuis **Réglages → Général**. L’installation se lance à la demande. Elle est indisponible pendant une opération ou tant qu’il reste des modifications de données en attente. Pour passer de la version 0.1.0 à la première version avec updater, remplacez l’application à l’aide du nouvel installateur.

## Espace de travail

- La roue dentée ouvre **Réglages** pour la langue et le thème. La barre latérale **Connexions** permet d’ajouter des profils et de les ranger dans des groupes locaux. Le passage entre profils restaure leur base, leurs onglets, leurs brouillons et leur journal.
- **+ SQL**, à droite de la barre des onglets, ouvre une nouvelle requête.
- **Requêtes enregistrées** conserve les favoris par connexion. Les paramètres nommés, par exemple `:date_debut`, sont saisis à l’exécution et envoyés à MySQL par le pilote. Réouvrir un profil restaure ses onglets, leur texte et la base active depuis le stockage local.
- Le menu de l’éditeur propose **Plan d’exécution** pour un `SELECT`. Il affiche l’accès, l’index choisi et l’estimation de lignes par table, avec le plan précédent dans le même onglet et la définition JSON. [MySQL EXPLAIN](https://dev.mysql.com/doc/refman/8.0/en/explain.html)
- **Réglages → Utilisateurs** administre les comptes MySQL de la connexion active. La liste recherche par utilisateur et par hôte. L’éditeur permet de créer, renommer, verrouiller ou supprimer un compte, de changer son mot de passe, de régler ses limites et de cocher ses privilèges directs classiques, globaux ou par base. La revue affiche le serveur cible et le détail des droits à accorder ou retirer.
- **⌘ Entrée** sur macOS ou **Ctrl Entrée** sur Windows et Linux exécute la sélection SQL ou l’instruction sous le curseur. Le menu à côté d’**Exécuter** lance le script entier. L’éditeur complète les tables et colonnes du schéma actif et propose le formatage de la sélection, de l’instruction ou de l’éditeur entier.
- Les onglets de table proposent une pagination, un tri et des filtres côté MySQL, un choix des colonnes et l’inspection de la structure. Les définitions de routines sont consultables depuis leur panneau.
- **Détails de la ligne**, dans la barre de droite, affiche les champs de la ligne sélectionnée dans une table ou un résultat SQL. La recherche filtre les champs par nom et chaque valeur s’ouvre dans l’inspecteur de cellule.
- **Structure → Index** crée des index secondaires standard, uniques, FULLTEXT ou spatiaux. Les index standard et uniques proposent des colonnes ordonnées, le sens de tri et un préfixe lorsque le type le permet. Le renommage et la suppression sont accessibles sur chaque index secondaire. Le SQL est affiché avant application et enregistré dans le journal.
- L’explorateur de tables propose **Nouvelle table**. Dans **Structure**, vous pouvez ajouter, modifier ou supprimer des colonnes et des clés étrangères. Chaque DDL passe par une revue. Depuis l’inspecteur, une valeur de clé étrangère visible permet d’ouvrir les lignes référencées dans un onglet filtré.
- Dans une table InnoDB, le double-clic ou **Entrée** ouvre l’édition d’une cellule. **Maj + clic** ou **Maj + flèches** sélectionne une plage de la page. Le collage TSV prépare un lot de modifications dans le panneau de droite. L’inspecteur affiche le JSON mis en forme et peut relire les valeurs longues d’une ligne qui a une clé primaire. **Dupliquer la ligne** préremplit une insertion à partir de la ligne sélectionnée et laisse la clé primaire à renseigner ou à générer par MySQL. **Suppr** prépare la suppression de la ligne. Les écritures préparées dans plusieurs tables passent dans une transaction après validation.
- Le panneau inférieur journalise les requêtes SQL, les lectures et les écritures de table ainsi que les opérations de gestion des comptes. Il masque les mots de passe dans les commandes générées depuis **Utilisateurs**. **⌘/Ctrl+R** rafraîchit la vue de table, **⌘/Ctrl+S** ouvre la revue et **⌘/Ctrl+Z** annule un changement depuis la grille.

Le [récapitulatif de parité avec Pulsight](PARITE-PULSIGHT.md) détaille les fonctions portées et les éléments qui étaient des ébauches dans Pulsight.

L’écran **Utilisateurs** lit les métadonnées dans `mysql.user` et `mysql.db`. Le serveur contrôle les autorisations de l’utilisateur connecté. Les rôles, les privilèges dynamiques et les droits d’objet se gèrent depuis l’éditeur SQL. Les ordres de gestion de comptes entraînent des validations implicites sur MySQL. TableBee affiche les opérations confirmées si une écriture s’interrompt. [Manuel MySQL](https://dev.mysql.com/doc/refman/8.0/en/implicit-commit.html)

### Profils de connexion

- **Lecture seule** limite les requêtes à une instruction de lecture dans une transaction MySQL en lecture seule et désactive les écritures structurées. La même restriction s’applique au MCP. Les privilèges du compte MySQL restent la protection côté serveur. [Transactions MySQL](https://dev.mysql.com/doc/refman/8.0/en/set-transaction.html)
- Sur macOS, **Enregistrer le mot de passe dans le trousseau** permet de rouvrir le profil à partir de Keychain. Le stockage des préférences ne contient que les paramètres de connexion. [Apple Keychain Services](https://developer.apple.com/documentation/security/keychain-services)
- Le **Tunnel SSH** utilise OpenSSH sur macOS et Linux, une clé ou l’agent SSH et un hôte déjà approuvé dans `known_hosts`. La connexion MySQL conserve la vérification TLS du nom du serveur lorsqu’elle est activée. [OpenSSH](https://man.openbsd.org/ssh)

## MCP local

Dans **Réglages → MCP**, choisissez le port et cliquez sur **Démarrer**. Le serveur utilise MCP Streamable HTTP à l’adresse `http://127.0.0.1:7410/mcp` par défaut. **Copier les instructions pour votre IA** prépare une configuration locale pour Codex et Claude Code, ainsi que l’URL et l’en-tête d’autorisation pour les autres clients. Le jeton reste identique entre les redémarrages de TableBee. Le port est enregistré et le serveur démarre à la demande. [Transport MCP](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports) · [Codex](https://developers.openai.com/codex/config-reference) · [Claude Code](https://code.claude.com/docs/en/mcp)

Les outils utilisent la même connexion MySQL et le même moteur de résultats que la fenêtre. Ils couvrent les connexions et profils utilisables pendant la session, les bases, tables et routines, la lecture de pages, le tri et l’annulation des résultats SQL, les écritures de données, les comptes, les index, le schéma, les plans d’exécution et le CSV. Ils exposent l’inspection de cellule et la lecture des valeurs pour dupliquer une ligne. Les opérations préparées via `prepare_query`, `prepare_table_changes`, `prepare_account`, `prepare_index` ou `prepare_schema` s’appliquent avec `apply_review`. Les identifiants de revue sont associés au client, à la connexion et à une opération. Le Journal SQL affiche les opérations MCP, avec une référence pour le SQL libre et des mots de passe masqués pour les opérations de gestion de comptes.

## Résultats volumineux

- Rust lit les lignes MySQL progressivement et les écrit dans des fichiers temporaires indexés. Les pages sont disponibles pendant l’exécution.
- Vue demande au plus 100 lignes par appel pour les résultats SQL libres et rend uniquement les cellules proches de la zone visible. Les entiers et décimaux sont transmis sous forme de texte pour préserver leur précision.
- Le cache conserve jusqu’à huit exécutions pour la connexion active, dans un budget de 512 Mio. Les anciens résultats sont évincés lorsque nécessaire. Le tri d’un résultat terminé indexe les lignes par lots sur disque. Le cache limite aussi chaque exécution à 32 jeux de résultats et chaque jeu à 512 colonnes.
- Les cellules de plus de 1 Kio et les valeurs binaires sont affichées en aperçu. Le pilote accepte des paquets MySQL jusqu’à 16 Mio. L’arrêt demande `KILL QUERY` sur une seconde connexion au serveur, puis libère la session utilisée pour la requête.
- Le CSV des tables conserve les filtres, le tri et les colonnes affichées, sur l’ensemble des pages. **Exécuter et exporter** lance la lecture sur une connexion dédiée, avec la base active et les paramètres saisis. Cette connexion possède sa propre session MySQL. **Exporter le résultat reçu** reprend le cache, y compris les aperçus éventuels. Le CSV écrit les octets binaires en hexadécimal et les valeurs SQL NULL sous la forme `\N` non citée. Le fichier est publié à la fin de l’export et l’annulation retire le fichier temporaire.

## Vérifier

```sh
npm run build
node --experimental-strip-types --test scripts/sql.test.mjs
cargo test --manifest-path src-tauri/Cargo.toml
npm run tauri build
```

Les tests d’intégration sur un serveur MySQL jetable vérifient la pagination, les filtres, les écritures sur clés composites, l’annulation de transactions entre tables, le streaming d’un million de lignes, l’arrêt d’une requête, l’administration des comptes et le parcours HTTP MCP. Ils couvrent aussi les changements de schéma, la duplication, le plan d’exécution paramétré, le CSV et la lecture seule. Les tests qui modifient les comptes requièrent un compte administrateur sur le serveur jetable. Pour tester le tunnel avec un serveur SSH de test, `TABLEBEE_TEST_SSH_CONFIG` pointe sur un fichier JSON contenant ses paramètres de connexion.

```sh
TABLEBEE_TEST_MYSQL_URL='mysql://user:password@127.0.0.1:3306/test' \
  cargo test --manifest-path src-tauri/Cargo.toml -- --ignored --nocapture
```
