# 🔒 Politique de confidentialité de SudSuite

Dernière mise à jour : 27 décembre 2026

SudSuite est une application Windows éditée par Nicolas Vinckier. Cette politique s'applique à la
version du Microsoft Store et aux programmes publiés sur GitHub.

**En bref : SudSuite ne collecte aucune donnée personnelle. Vos fichiers sont traités sur votre PC et
l'éditeur n'y a jamais accès.** L'application ne contient ni publicité, ni mesure d'audience, et ne
demande pas de compte.

## Fichiers utilisés

SudSuite lit et écrit seulement les fichiers et dossiers nécessaires aux outils que vous lancez :
photos, vidéos, documents, archives. Ils peuvent contenir des informations personnelles, comme la date
de prise de vue d'une photo. Ces informations servent uniquement à l'outil demandé et ne sont pas
transmises à l'éditeur.

## Informations gardées sur votre PC

SudSuite range dans le dossier `.sudsuite` de votre dossier personnel :

- vos réglages et vos préréglages ;
- les dossiers et dépôts Git que vous avez choisi de synchroniser, et l'état de ces synchronisations ;
- les fichiers mis de côté par une synchronisation ;
- votre clé de chiffrement, si vous utilisez le chiffrement ;
- le modèle de détourage, si vous l'avez téléchargé.

L'éditeur ne reçoit aucune de ces informations. Il ne peut donc ni lire votre clé, ni la retrouver si
vous la perdez.

## Connexions à Internet

SudSuite se connecte à Internet uniquement pour :

- **télécharger le modèle de détourage** depuis GitHub, une seule fois, quand vous le demandez ;
- **synchroniser vos dépôts Git** avec les serveurs que vous avez vous-même configurés, au moyen du
  logiciel Git installé sur votre PC : le contenu de ces dépôts leur est alors envoyé ;
- **chercher et télécharger les mises à jour** sur GitHub. Cela concerne seulement les programmes
  téléchargés sur GitHub, et la recherche automatique se désactive dans les réglages. La version du
  Microsoft Store est mise à jour par Windows.

Comme pour toute connexion, ces services voient votre adresse IP. Ils appliquent leurs propres règles :
[confidentialité de GitHub](https://docs.github.com/fr/site-policy/privacy-policies/github-general-privacy-statement).
Si vous installez SudSuite depuis le Microsoft Store, Microsoft applique aussi
[les siennes](https://privacy.microsoft.com/fr-fr/privacystatement), et peut fournir à l'éditeur des
statistiques d'installation et des rapports d'erreur.

## Supprimer vos données

Désinstaller la version du Microsoft Store n'efface pas le dossier `.sudsuite`, pour ne pas vous faire
perdre votre clé. Supprimez ce dossier vous-même pour tout effacer.

> **Attention** : sans votre clé, les fichiers chiffrés avec elle ne peuvent plus être lus. Vérifiez
> aussi que le dossier ne contient plus de fichiers mis de côté dont vous avez besoin.

## Modifications et contact

Toute modification de cette politique est publiée sur cette page, avec sa date. Pour une question,
ouvrez un ticket sur [GitHub](https://github.com/Nicolas-Vinckier/SudSuite/issues). Les tickets sont
publics : n'y mettez pas d'informations personnelles.
