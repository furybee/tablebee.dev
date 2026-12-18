import { SITE, pathFor, type Lang } from './site';

interface LegalSection {
  heading: string;
  paragraphs: string[];
  links?: { label: string; href: string }[];
}

interface LegalPage {
  slug: string;
  heading: string;
  title: string;
  description: string;
  sections: LegalSection[];
}

const publisher = 'Sébastien FONTAINE EI';
const publicationDirector = 'Sébastien Fontaine';
const publisherAddress = '34 avenue François Mauriac, Apt 216, 93330 Neuilly-sur-Marne, France';
const email = 'hello@sebastienfontaine.me';
const contact = { label: email, href: `mailto:${email}` };
const publisherPhone = { label: '+33 6 01 25 25 10', href: 'tel:+33601252510' };
const host = 'Scaleway SAS, 8 rue de la Ville-l’Évêque, 75008 Paris, France';
const hostPhone = { label: '+33 1 84 13 00 00', href: 'tel:+33184130000' };
const cloudflare = { label: 'Cloudflare', href: 'https://www.cloudflare.com/privacypolicy/' };
const cnil = { label: 'CNIL', href: 'https://www.cnil.fr/fr/adresser-une-plainte' };
const payments = [
  { label: 'Buy Me a Coffee', href: 'https://buymeacoffee.com/privacy-policy' },
  { label: 'Stripe', href: 'https://stripe.com/privacy' },
  { label: 'PayPal', href: 'https://www.paypal.com/myaccount/privacy/privacyhub' },
];

export const legalPages = [
  {
    en: {
      slug: 'legal-notice',
      heading: 'Legal notice',
      title: 'Legal notice and publisher details | TableBee',
      description: 'Publisher, publication director, hosting provider and intellectual property information for TableBee.',
      sections: [
        {
          heading: 'Publisher',
          paragraphs: [
            `TableBee and tablebee.dev are published by ${publisher}, a French sole trader operating under the name FuryBee.`,
            publisherAddress,
            'SIREN 841 696 529 · SIRET 841 696 529 00038 · VAT FR52841696529',
            `${publicationDirector} is the publication director.`,
          ],
          links: [contact, publisherPhone, { label: 'FuryBee legal notice', href: 'https://www.furybee.org/legal/' }],
        },
        {
          heading: 'Hosting and delivery',
          paragraphs: [host, 'Cloudflare, Inc. (101 Townsend Street, San Francisco, CA 94107, United States) delivers and protects the site.'],
          links: [hostPhone, { label: 'Scaleway legal notice', href: 'https://www.scaleway.com/en/legal-notice/' }],
        },
        {
          heading: 'Source code and branding',
          paragraphs: [
            'The TableBee source code is licensed under the GNU General Public License, version 3 only. Third-party components retain their own licenses.',
            'The TableBee and FuryBee names and logos identify the project and official releases. Use your own branding for an independent release. You may describe it as based on TableBee.',
          ],
          links: [{ label: 'TableBee repository on GitHub', href: SITE.repository }, { label: 'GPLv3 license', href: SITE.licenseUrl }],
        },
      ],
    },
    fr: {
      slug: 'mentions-legales',
      heading: 'Mentions légales',
      title: 'Mentions légales et éditeur du site | TableBee',
      description: 'Informations sur l’éditeur, le directeur de publication, l’hébergeur et la propriété intellectuelle de TableBee.',
      sections: [
        {
          heading: 'Éditeur',
          paragraphs: [
            `TableBee et tablebee.dev sont édités par ${publisher}, entrepreneur individuel exerçant sous le nom commercial FuryBee.`,
            publisherAddress,
            'SIREN 841 696 529 · SIRET 841 696 529 00038 · TVA FR52841696529',
            `La direction de la publication est assurée par ${publicationDirector}.`,
          ],
          links: [contact, publisherPhone, { label: 'Mentions légales de FuryBee', href: 'https://www.furybee.org/legal/' }],
        },
        {
          heading: 'Hébergement et diffusion',
          paragraphs: [host, 'Cloudflare, Inc. (101 Townsend Street, San Francisco, CA 94107, États-Unis) assure la diffusion et la protection du site.'],
          links: [hostPhone, { label: 'Mentions légales de Scaleway', href: 'https://www.scaleway.com/fr/mentions-legales/' }],
        },
        {
          heading: 'Code source et identité visuelle',
          paragraphs: [
            'Le code source de TableBee est sous licence publique générale GNU, version 3 uniquement. Les composants tiers restent sous leurs propres licences.',
            'Les noms et logos TableBee et FuryBee identifient le projet et les versions officielles. Utilisez votre propre identité visuelle pour une version indépendante. Vous pouvez indiquer qu’elle est basée sur TableBee.',
          ],
          links: [{ label: 'Dépôt TableBee sur GitHub', href: SITE.repository }, { label: 'Licence GPLv3', href: SITE.licenseUrl }],
        },
      ],
    },
  },
  {
    en: {
      slug: 'privacy',
      heading: 'Privacy policy',
      title: 'Privacy policy for the website and app | TableBee',
      description: 'How TableBee handles desktop app data, site visits, update checks, donations and privacy requests.',
      sections: [
        {
          heading: 'Who is responsible',
          paragraphs: [`${publisher}, operating as FuryBee, is the data controller for tablebee.dev.`, publisherAddress],
          links: [contact],
        },
        {
          heading: 'Desktop app and database connections',
          paragraphs: [
            'TableBee saves connection profiles, settings, SQL drafts and favorites on your device. On macOS, you can choose to save server connection passwords in Keychain. Query results can be held in local temporary files, and exports are saved to the location you choose.',
            'The app sends queries and credentials to the database server you configure, using an SSH tunnel if configured. TableBee has no FuryBee account or usage telemetry.',
            'If you start MCP, TableBee exposes your active connection through a local endpoint. An assistant you connect can use that connection and may send the information it receives to its own provider under that provider’s privacy policy.',
          ],
        },
        {
          heading: 'Website, downloads and updates',
          paragraphs: [
            'The site has no visitor accounts, advertising cookies or audience analytics. The demo uses sample data. The desktop app contacts tablebee.dev to check for and download updates.',
            'Scaleway hosts the site and Cloudflare handles traffic delivery and protection. Requests can generate technical records such as an IP address, request time, requested page, browser information and response status. These records support delivery, troubleshooting and abuse prevention. FuryBee relies on its legitimate interest in running and protecting the service and keeps records for as long as needed for those purposes.',
            'Cloudflare may use security cookies and process request data outside the European Economic Area. Its privacy policy explains its transfer safeguards.',
          ],
          links: [cloudflare],
        },
        {
          heading: 'Donations and external sites',
          paragraphs: [
            'Donation links open a page hosted by Buy Me a Coffee, Stripe or PayPal. That service handles your payment and personal data under its own policy. FuryBee may receive the donation details the service shares, such as the amount and, where provided, donor contact details. FuryBee uses those details to handle the donation and meet applicable accounting obligations.',
            'GitHub handles activity on the linked repository under its own privacy policy.',
          ],
          links: payments,
        },
        {
          heading: 'Your rights and contacting FuryBee',
          paragraphs: [
            'When you contact FuryBee, it uses your email address and message to respond, based on its legitimate interest in handling enquiries. It keeps correspondence as long as needed to resolve the request or meet applicable legal obligations.',
            'You can request access, correction, erasure, restriction or portability of your data, and object to processing where applicable. You can also lodge a complaint with the CNIL, the French data protection authority.',
          ],
          links: [contact, cnil],
        },
      ],
    },
    fr: {
      slug: 'confidentialite',
      heading: 'Politique de confidentialité',
      title: 'Politique de confidentialité du site et de l’app | TableBee',
      description: 'Données locales de TableBee, visites du site, vérification des mises à jour, dons et droits sur vos données.',
      sections: [
        {
          heading: 'Responsable du traitement',
          paragraphs: [`${publisher}, exerçant sous le nom commercial FuryBee, est responsable du traitement pour tablebee.dev.`, publisherAddress],
          links: [contact],
        },
        {
          heading: 'Application et connexions aux bases',
          paragraphs: [
            'TableBee conserve sur votre appareil vos profils de connexion, réglages, brouillons SQL et favoris. Sur macOS, vous pouvez enregistrer les mots de passe de vos connexions serveur dans le Trousseau. Les résultats peuvent être conservés dans des fichiers temporaires locaux. Vous choisissez l’emplacement de vos exports.',
            'L’application transmet les requêtes et les identifiants au serveur de base de données que vous configurez, via un tunnel SSH si vous en utilisez un. TableBee fonctionne sans compte FuryBee et sans télémétrie d’usage.',
            'Lorsque vous démarrez MCP, TableBee rend votre connexion active accessible via un serveur local. Un assistant que vous y connectez peut utiliser cette connexion et transmettre les informations reçues à son propre fournisseur selon sa politique de confidentialité.',
          ],
        },
        {
          heading: 'Site, téléchargements et mises à jour',
          paragraphs: [
            'Le site fonctionne sans compte visiteur, cookie publicitaire ni mesure d’audience. La démonstration utilise des données fictives. L’application contacte tablebee.dev pour rechercher et télécharger les mises à jour.',
            'Scaleway héberge le site et Cloudflare assure sa diffusion et sa protection. Les requêtes peuvent générer des traces techniques comme l’adresse IP, l’heure, la page demandée, des informations sur le navigateur et le statut de la réponse. FuryBee s’appuie sur son intérêt légitime à faire fonctionner et à protéger le service. Ces traces sont conservées le temps nécessaire à la diffusion, au diagnostic des erreurs et à la prévention des abus.',
            'Cloudflare peut utiliser des cookies de sécurité et traiter des données de requête hors de l’Espace économique européen. Les garanties de transfert figurent dans sa politique de confidentialité.',
          ],
          links: [cloudflare],
        },
        {
          heading: 'Dons et sites externes',
          paragraphs: [
            'Les liens de don ouvrent une page hébergée par Buy Me a Coffee, Stripe ou PayPal. Ce prestataire traite le paiement et vos données selon sa propre politique. FuryBee peut recevoir les informations que le prestataire partage, dont le montant et, si elles sont fournies, les coordonnées du donateur. FuryBee les utilise pour gérer le don et satisfaire aux obligations comptables applicables.',
            'GitHub traite l’activité sur le dépôt selon sa propre politique de confidentialité.',
          ],
          links: payments,
        },
        {
          heading: 'Vos droits et le contact FuryBee',
          paragraphs: [
            'Si vous écrivez à FuryBee, votre adresse e-mail et votre message servent à répondre à votre demande, sur la base de son intérêt légitime à traiter les sollicitations reçues. Les échanges sont conservés le temps de traiter la demande ou de respecter les obligations légales applicables.',
            'Vous pouvez demander l’accès à vos données, leur rectification, leur effacement, la limitation du traitement ou leur portabilité, et vous opposer au traitement selon les conditions applicables. Vous pouvez également adresser une réclamation à la CNIL.',
          ],
          links: [contact, cnil],
        },
      ],
    },
  },
] satisfies Record<Lang, LegalPage>[];

export function legalPath(lang: Lang, slug: string) {
  return `${pathFor(lang)}${slug}/`;
}
