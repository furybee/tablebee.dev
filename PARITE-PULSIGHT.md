# Fonctions à reprendre de Pulsight

Parité fonctionnelle avec `origin/feat/furybase` au commit `2ddb327`. Le périmètre couvre les parcours MySQL présents dans cette branche et les demandes propres à TableBee. Les éléments dont Pulsight ne montre qu’une ébauche figurent à la fin.

## Connexions

| Fonction | État dans TableBee |
| --- | --- |
| Créer et conserver plusieurs profils nommés | Profils nommés persistants. Le mot de passe reste en mémoire côté Rust pour la durée de l’application et ne figure pas dans les préférences. |
| Parcourir, filtrer et compter les profils | Panneau Connexions, compteur, recherche par nom et initiales, accès au formulaire de modification. |
| Basculer entre profils avec restauration de la base par défaut | Bascule depuis la liste, avec restauration de la base, des onglets, des brouillons et du journal du profil. Les sessions SQL et résultats sont associés à la connexion active. |
| Tester une connexion avant de l’enregistrer ou de l’activer | Action Tester indépendante avec résultat et version du serveur. |
| Valider le formulaire avant envoi et afficher les erreurs par champ | Validation du nom, de l’hôte, du port et de l’utilisateur, côté formulaire et côté Rust. |
| Étiqueter les environnements par couleur | Cinq environnements colorés dans la liste, le bandeau et la revue SQL. |

[Formulaire et test de connexion](https://github.com/furybee/pulsight/blob/2ddb327/app/Http/Controllers/ConnectionController.php#L27-L91) · [Liste des connexions](https://github.com/furybee/pulsight/blob/2ddb327/resources/js/Components/Panes/Content/Left/ConnectionsList.vue) · [Couleurs d’environnement](https://github.com/furybee/pulsight/blob/2ddb327/resources/js/Components/Panes/UltraTopPane.vue#L77-L91)

## Éditeur SQL, onglets et résultats

| Fonction | État dans TableBee |
| --- | --- |
| Exécuter l’instruction sous le curseur | Sélection ou instruction courante, avec exécution du script entier dans le menu Exécuter. |
| Formater une instruction, une sélection ou tout l’éditeur | Menu de formatage, édition de la sélection ou de l’instruction et formatage de tout l’onglet. Raccourci dans Ace. |
| Compléter les identifiants du schéma | Suggestions de tables et de colonnes contextuelles. |
| Trier les résultats libres par colonne | Tri croissant, décroissant et retour à l’ordre d’origine. Index trié sur disque avec comparaisons numériques exactes pour les grands entiers et décimaux. |
| Réorganiser les onglets par glisser-déposer et les fermer au clic milieu | Réorganisation, clic milieu, fermeture et navigation au clavier. |
| Garder le contexte de travail de chaque onglet | Texte, sélection, position, annulation et préférences de la vue. Jusqu’à huit exécutions récentes restent accessibles sous le budget disque. |
| Ouvrir les bons types d’onglets | Onglets SQL, Données / Structure, routines et Réglages. |
| Journal SQL détaillé en bas | Panneau redimensionnable, coloration, heure et durée, requêtes libres, lectures de tables et écritures. Les requêtes générées affichent leurs paramètres sous forme de marqueurs SQL. |

[Éditeur Ace](https://github.com/furybee/pulsight/blob/2ddb327/resources/js/Components/Panes/Content/Center/Editor/TableEditor/SQLQueryEditor.vue) · [Tri du SQL libre](https://github.com/furybee/pulsight/blob/2ddb327/resources/js/Components/Panes/Content/Center/Editor/SQLEditor.vue#L43-L67) · [Onglets](https://github.com/furybee/pulsight/blob/2ddb327/resources/js/Components/Tabs/TabNavs.vue) · [Journal](https://github.com/furybee/pulsight/blob/2ddb327/resources/js/Components/Panes/Content/Bottom/QueryHistoryViewer.vue)

## Exploration et navigation dans les tables

| Fonction | État dans TableBee |
| --- | --- |
| Choisir une base active pour l’éditeur et les outils | Le choix d’une base change le schéma par défaut sur la session SQL active. |
| Parcourir les connexions, bases, tables et routines depuis des panneaux dédiés | Quatre panneaux dédiés, avec recherche par nom et initiales. |
| Afficher le type et les métadonnées des objets | Type, moteur et collation, plus colonnes dépliables dans le navigateur. |
| Naviguer dans toute une table depuis un onglet Données | Pagination côté serveur, taille de page, saut de page, rafraîchissement et estimation de la taille de table. |
| Trier les données d’une table côté serveur | Tri depuis les en-têtes et remise à zéro, avec filtres préservés. |
| Filtrer par colonne avec plusieurs lignes de filtres | Filtres combinés, activation individuelle, application avec Entrée et opérateurs paramétrés. Choix des colonnes affichées avec clés primaires conservées pour les écritures. |
| Inspecter la structure | Grille des colonnes avec ordre, type, collation, encodage, valeur par défaut, nullabilité, attributs et commentaire. |
| Inspecter les index et la définition SQL | Vues Index et Définition SQL, avec les informations d’ordre, d’unicité et de préfixe. |
| Consulter les fonctions et procédures | Liste filtrable et définition dans un onglet distinct qui permet le formatage. |

[Routes de données et de structure](https://github.com/furybee/pulsight/blob/2ddb327/routes/api.php) · [Requêtes et filtres](https://github.com/furybee/pulsight/blob/2ddb327/app/Http/Controllers/Api/Connection/Database/TableController.php#L26-L187) · [Pagination](https://github.com/furybee/pulsight/blob/2ddb327/resources/js/Components/Panes/Content/Center/Editor/TableEditor/TablePaginator.vue) · [Routines](https://github.com/furybee/pulsight/blob/2ddb327/resources/js/Components/Panes/Content/Center/Editor/SQLFunctionEditor.vue)

## Édition des données et validation

| Fonction | État dans TableBee |
| --- | --- |
| Sélection et navigation de grille façon tableur | Cellule active, navigation par flèches et ouverture de l’édition par double-clic ou Entrée. |
| Modifier une cellule avec un brouillon local | Brouillon local, distinction entre chaîne vide et NULL, abandon avec Échap et surlignage des cellules modifiées. |
| Ajouter une ligne via un formulaire | Formulaire avec valeur, NULL ou valeur par défaut selon la colonne. |
| Préparer la suppression d’une ligne | Sélection de ligne, action Supprimer et marquage avant écriture. |
| Examiner les modifications avant le premier envoi | Panneau latéral global, compteur, serveur via connexion active, base, table, action, ancienne et nouvelle valeurs. |
| Annuler la dernière modification ou revenir aux données reçues | Annulation globale ou individuelle, Ctrl/Cmd+Z sur la grille et action Tout annuler. |
| Valider puis appliquer les écritures ensemble | Application explicite sur une transaction InnoDB, y compris entre plusieurs tables du même serveur. Clés primaires complètes, paramètres liés, détection des conflits et brouillons conservés en cas d’échec. |
| Rafraîchir les données après une écriture et tracer les actions | Actualisation ciblée des onglets concernés et journal des écritures. |
| Confirmer les opérations sensibles du SQL libre | Revue du SQL exact et du contexte avant les écritures détectées et les instructions dont l’effet doit être vérifié. Signalement des UPDATE et DELETE sans WHERE de premier niveau. |

[Grille éditable](https://github.com/furybee/pulsight/blob/2ddb327/resources/js/Components/Panes/Content/Center/Editor/Common/TableGrid.vue) · [Panneau des modifications](https://github.com/furybee/pulsight/blob/2ddb327/resources/js/Components/Panes/Content/Right/TableChangesList.vue) · [Application transactionnelle](https://github.com/furybee/pulsight/blob/2ddb327/app/Http/Controllers/Api/Connection/Database/TableController.php#L259-L389)

## Interface et préférences

| Fonction | État dans TableBee |
| --- | --- |
| Internationaliser l’application | Français et anglais, choix persistant dans Réglages, libellés, erreurs et formats localisés. |
| Choisir et conserver un thème | Thème TableBee et les dix thèmes de Pulsight, sauvegardés dans Réglages et synchronisés avec Ace. |
| Disposer des trois zones d’outils indépendantes | Barre d’exploration à gauche, barre de suivi à droite avec les modifications en haut et le journal en bas. Le panneau des modifications s’ouvre à droite et le journal en bas sur toute la largeur. |
| Retrouver les commandes au même endroit | + SQL en haut à droite. Formatage et exécution sous l’éditeur. Pagination et filtres au-dessus de la grille, choix de la vue et ajout de ligne en dessous. |
| Raccourcis de travail | Exécution et formatage dans Ace, actualisation de la table, revue et annulation des brouillons, navigation et suppression dans la grille. |

[Thèmes natifs](https://github.com/furybee/pulsight/blob/2ddb327/app/Providers/NativeAppServiceProvider.php) · [Disposition](https://github.com/furybee/pulsight/blob/2ddb327/resources/js/Pages/Welcome.vue) · [Raccourcis](https://github.com/furybee/pulsight/blob/2ddb327/resources/js/globalKeys/index.ts)

## Éléments à vérifier avant de les inclure dans la parité

- Le sélecteur de Pulsight liste PostgreSQL, SQLite, SQL Server, MariaDB, SingleStore et MongoDB. PostgreSQL n’a qu’un formulaire vide et les autres moteurs n’ont pas de parcours complet constaté sur cette branche. [Types déclarés](https://github.com/furybee/pulsight/blob/2ddb327/database/seeders/ConnectionTypeSeeder.php) · [Formulaire PostgreSQL](https://github.com/furybee/pulsight/blob/2ddb327/resources/js/Pages/Connections/form/PostgreSQLForm.vue)
- Les groupes de connexions et niveaux de `safe_mode` figurent dans les migrations. Les actions de modification et suppression de profils du contrôleur sont des squelettes. [Schéma](https://github.com/furybee/pulsight/blob/2ddb327/database/migrations/2023_12_13_153906_create_connections_table.php) · [Contrôleur](https://github.com/furybee/pulsight/blob/2ddb327/app/Http/Controllers/ConnectionController.php#L93-L128)
- Le choix des colonnes est câblé côté serveur, mais son menu principal est commenté. Le formulaire de structure récupère les index et le DDL. Les champs visuels de nom et de filtre n’ont pas de flux d’édition du schéma. La définition d’une routine est consultable et modifiable dans l’éditeur, sans bouton de sauvegarde. [Choix des colonnes](https://github.com/furybee/pulsight/blob/2ddb327/resources/js/Components/Panes/Content/Center/Editor/TableEditor/TableFilters.vue#L1-L54) · [Structure](https://github.com/furybee/pulsight/blob/2ddb327/resources/js/Components/Panes/Content/Center/Editor/TableEditor/TableStructure.vue) · [Éditeur de routine](https://github.com/furybee/pulsight/blob/2ddb327/resources/js/Components/Panes/Content/Center/Editor/SQLFunctionEditor.vue#L92-L117)
- Connexion à un compte Laravel, inscription, vérification d’adresse et écran de profil relèvent du socle web de Pulsight. Ils n’interviennent pas dans le parcours local du client MySQL. [Routes web](https://github.com/furybee/pulsight/blob/2ddb327/routes/web.php)
