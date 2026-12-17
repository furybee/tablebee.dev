# TableBee website

Site Astro statique, en français et en anglais, inspiré du site d’Oxyde. Il présente le client SQL de bureau et son serveur MCP local. MySQL est pris en charge. SQLite, PostgreSQL et SingleStore sont prévus. La démonstration MySQL utilise des données fictives et trois vues interactives.

## Développement

Node.js 24.22.1 ou version compatible et pnpm 12.29.0.

```sh
cd website
pnpm install --frozen-lockfile
npm run dev
npm run verify
```

Le build écrit les fichiers dans `website/dist/`. La vérification contrôle les liens internes, la couverture du sitemap, les balises canoniques et les alternances de langue réciproques, les titres et descriptions, le JSON-LD et les visuels de partage.

Après `npm run verify`, lancer les tests navigateur depuis la racine du dépôt. Ils utilisent le site compilé et simulent le manifeste des téléchargements pour les deux langues.

```sh
npm ci
npx playwright install --only-shell chromium
npm run test:site
```

## Configuration avant publication

- L’URL publique est `https://tablebee.dev`. Définir `TABLEBEE_SITE_URL` au moment du build pour générer une version destinée à un autre domaine.
- Le texte des pages et des FAQ vit dans `src/data/site.ts`, les guides bilingues dans `src/data/guides.ts`. Les fichiers publics `sitemap.xml`, `robots.txt` et `llms.txt` sont générés au build.

Servir le contenu de `dist/` à la racine du domaine, avec un document d’index pour les chemins se terminant par `/` et `404.html` comme page d’erreur. Le sitemap public est disponible à `/sitemap.xml`.

Sur Forge, `deploy/` fournit la configuration Nginx et Compose du site dans `/data/projects/beebot/tablebee`. Le site sert la version désignée par le lien `releases/current` et utilise le réseau Traefik existant. Le workflow **TableBee builds** vérifie le site et dépose ses fichiers statiques dans l’artefact `tablebee-website`.

### Publier les installateurs

Depuis la racine du dépôt, exécuter `node website/scripts/publish-downloads.mjs RUN_ID` avec l’identifiant d’un build GitHub Actions réussi sur `develop` ou `main`. Le script utilise la session GitHub CLI et l’accès SSH à Forge pour publier les installateurs et leurs sommes SHA-256 dans un dossier versionné. Il met à jour `/releases/latest.json` une fois les fichiers vérifiés. Les deux pages de téléchargement lisent ce manifeste à l’ouverture.

L’option `--available` publie les plateformes déjà terminées pendant un build. Elle sert à ouvrir les premiers téléchargements ou à compléter ceux du même commit.

Une publication complète avec signatures met également à jour `/releases/updater.json`. Le fichier contient les liens des archives macOS, de l’installateur NSIS et des paquets Linux, avec les signatures qui lient chaque fichier au numéro de version. Les applications installées vérifient ces signatures avec la clé publique Tauri intégrée à TableBee.
