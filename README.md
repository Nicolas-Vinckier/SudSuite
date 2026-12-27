<img src="rust/assets/logo.svg" alt="SudSuite" width="420">

# SudSuite

22 outils pour Windows, réunis dans un seul programme : images, vidéos, documents, archives,
synchronisation et chiffrement. Tout se fait en français et sur votre PC, dans une fenêtre ou dans
un terminal.

**[📥 Télécharger SudSuite](https://github.com/Nicolas-Vinckier/SudSuite/releases/latest)**
· [Les outils](#-les-outils) · [Mettre à jour](#-mettre-à-jour) · [Version Python](#-version-python) · [Développement](DEVELOPPEMENT.md)

## 🚀 Démarrer

1.  Ouvrez la page [Releases](https://github.com/Nicolas-Vinckier/SudSuite/releases/latest) et
    téléchargez un programme (sous « Assets »).

    | Programme | Pour |
    |---|---|
    | `sudsuite-fenetre.exe` | Tout faire à la souris, dans une fenêtre |
    | `sudsuite.exe` | Le terminal et les scripts |

2.  Double-cliquez dessus. La fenêtre propose de [s'installer](#installer-la-fenêtre) ; vous pouvez
    aussi l'utiliser telle quelle.
3.  Choisissez une rubrique, puis un outil.

Les deux ont les mêmes outils.

- **Dans la fenêtre**, chaque outil tient sur une page : déposez vos fichiers, ajustez les réglages
  si besoin, puis lancez. Chaque **?** explique un réglage, et le bas de la page annonce ce qui va
  se passer. Quelques options avancées n'existent que dans le terminal.
  Pour trouver un outil, tapez simplement un mot sur l'accueil, comme « pdf » ou « alléger » :
  toutes les rubriques sont parcourues. `Entrée` ouvre le premier résultat, `Échap` efface.
- **Dans le terminal**, répondez aux questions avec les flèches et `Entrée`, ou les numéros ;
  `Échap` revient en arrière.

> [!NOTE]
> Le programme n'est pas signé : Windows peut afficher un avertissement au premier lancement.
> Cliquez sur « Informations complémentaires », puis « Exécuter quand même ».
>
> Si le message vient du **Contrôle intelligent des applications**, ce choix n'existe pas : Windows
> bloque tout programme non signé qu'il ne connaît pas, sans exception possible.

Avec `sudsuite.exe`, vous pouvez aussi lancer un outil directement, depuis un terminal ouvert
dans son dossier :

```powershell
.\sudsuite.exe                          # menu principal
.\sudsuite.exe media                    # menu d'une catégorie
.\sudsuite.exe media resize .\vacances  # un outil, avec un fichier ou un dossier
.\sudsuite.exe media ocr --help         # toutes les options d'un outil
```

### Réutiliser ses réglages

Un **préréglage** garde les réglages d'un outil sous un nom, par exemple « Web 1920 px WebP » :

1.  Dans la fenêtre, ouvrez un outil comme **Tout faire en une fois** et choisissez vos réglages :
    largeur de 1920 pixels, format WebP, qualité de 75.
2.  Sur la ligne **Préréglages**, cliquez sur **+ Enregistrer ces réglages** et donnez un nom.
3.  La fois suivante, un clic sur ce nom remet tous les réglages.

Pour modifier un préréglage, choisissez-le, changez les réglages, puis enregistrez sous le même nom.
Pour le supprimer, choisissez-le, puis cliquez sur **Supprimer**.

Chaque outil a ses propres préréglages. Vos fichiers n'en font pas partie, ni le contenu d'un QR code
ou le mot de passe d'un Wi-Fi. Les outils qui n'ont qu'un réglage, comme **Convertir des images**,
n'en proposent pas, ni la synchronisation et le chiffrement d'un dossier.

### Choisir le thème

Dans **Réglages**, en bas à gauche de la fenêtre, choisissez **Système**, **Clair** ou **Sombre**.
Le changement est immédiat et gardé pour la prochaine ouverture. **Système**, le choix de départ,
suit le thème de Windows.

### Installer la fenêtre

Au premier lancement, `sudsuite-fenetre.exe` propose de s'installer : SudSuite apparaît dans le menu
Démarrer et, si vous le voulez, sur le Bureau. Aucun droit d'administrateur n'est nécessaire et le
fichier téléchargé peut ensuite être supprimé. Pour le faire plus tard, cliquez sur **Installer**,
en bas à gauche.

Les résultats sont alors réunis dans `Documents\SudSuite`, avec un sous-dossier par outil :

```text
Documents\SudSuite\
├── Images allégées\
├── Images converties\
├── Archives\
├── QR codes\
└── ...
```

Rien n'y est remplacé : un second résultat du même nom reçoit un numéro. Dans **Réglages**, vous
pouvez choisir un autre dossier, ou garder les résultats à côté des fichiers d'origine, comme sans
installation. Les outils du terminal ne changent pas.

Pour désinstaller SudSuite, passez par **Paramètres > Applications installées** dans Windows. Vos
réglages et votre clé sont conservés, sauf si vous cochez **Tout supprimer**, qui efface aussi les
commandes installées pour le terminal. Vos résultats et les fichiers mis de côté par une
synchronisation restent toujours.

> [!WARNING]
> Sans votre clé, les fichiers chiffrés avec elle ne peuvent plus être lus. Gardez-en une copie avant
> de tout supprimer.

### Installer la commande

Pour lancer `sudsuite` depuis n'importe quel terminal, installez-la une fois :

```powershell
.\sudsuite.exe install      # puis, dans un nouveau terminal : sudsuite
sudsuite uninstall          # la retire, en gardant vos réglages et votre clé
```

Cette installation concerne le terminal. Le programme est copié dans `%LOCALAPPDATA%\Programs\SudSuite` et ce dossier est ajouté au `PATH`
de votre compte. Aucun droit d'administrateur n'est nécessaire. Le fichier téléchargé peut ensuite
être supprimé.

### Une seule catégorie

Si vous n'avez besoin que d'une catégorie, téléchargez son programme à la place, sur la même page :

| Programme | Contenu |
|---|---|
| `sudmedia.exe` | Images, vidéos, documents, fichiers et dossiers |
| `sudgit.exe` | Synchronisation de dossiers et de dépôts Git |
| `sudsecurity.exe` | Chiffrement et contrôle d'intégrité |

Il s'ouvre directement sur ses outils, et la catégorie disparaît des commandes :
`sudsuite media resize` devient `sudmedia resize`. Les réglages et la clé sont partagés entre tous
les programmes.

Certains outils ont besoin d'un autre logiciel :

| Pour | Il faut |
|---|---|
| Lire le texte d'une image ou d'un scan (`ocr`) | [Tesseract](https://github.com/UB-Mannheim/tesseract/wiki), avec la langue française |
| Convertir un tableur en PDF (`excel2pdf`) | Microsoft Excel ou LibreOffice |
| Alléger, convertir une vidéo ou en extraire le son (`video`, `transcode`, `sound`) | [FFmpeg](https://ffmpeg.org/) : `winget install Gyan.FFmpeg.Essentials`, puis rouvrez SudSuite |
| Mettre à jour des dépôts (`git`) | [Git](https://git-scm.com/) |

## 🧰 Les outils

| Commande | À quoi ça sert |
|---|---|
| **Images** | |
| [`media compressor`](#compresser-des-images) | Alléger des images |
| [`media convert`](#convertir-des-images) | Changer le format d'images |
| [`media resize`](#redimensionner-des-images) | Changer les dimensions d'images |
| [`media master`](#tout-faire-en-une-fois) | Redimensionner, convertir et compresser en une fois |
| [`media cutout`](#supprimer-larrière-plan) | Détourer le sujet d'une image |
| [`media sorting`](#trier-ses-photos) | Ranger photos et vidéos par année et par mois |
| [`media rename`](#renommer-ses-photos) | Renommer photos et vidéos selon leur date |
| [`media qr`](#créer-un-qr-code) | Créer un QR code |
| **Documents** | |
| [`media pdf2img`](#transformer-un-pdf-en-images) | Transformer un PDF en images |
| [`media excel2pdf`](#transformer-un-tableur-en-pdf) | Transformer un tableur en PDF |
| [`media ocr`](#extraire-le-texte-ocr) | Extraire le texte d'images et de PDF |
| [`media docx`](#alléger-un-document-word) | Alléger un document Word |
| **Fichiers et dossiers** | |
| [`media archive`](#compresser-ou-décompresser-un-dossier) | Compresser un dossier, ouvrir une archive |
| [`media weight`](#voir-ce-qui-prend-de-la-place) | Voir ce qui prend de la place |
| [`media duplicate`](#trouver-les-doublons) | Trouver les fichiers en double |
| **Vidéo et audio** | |
| [`media video`](#alléger-des-vidéos) | Alléger des vidéos et des sons |
| [`media transcode`](#convertir-vidéos-et-sons) | Changer le format de vidéos et de sons |
| [`media sound`](#extraire-le-son) | Extraire le son de vidéos |
| **Synchronisation** | |
| [`git folder`](#synchroniser-deux-dossiers) | Synchroniser deux dossiers |
| [`git git`](#mettre-à-jour-ses-dépôts-git) | Mettre à jour plusieurs dépôts Git |
| **Sécurité** | |
| [`security vault`](#chiffrer-un-dossier) | Chiffrer un dossier vers le cloud |
| [`security integrity`](#contrôler-lintégrité-dun-dossier) | Vérifier qu'un dossier n'a pas changé |

Dans les exemples qui suivent, `sudsuite` désigne le programme : tapez `.\sudsuite.exe` dans
son dossier. Sans argument, chaque outil pose ses questions.

> [!IMPORTANT]
> Quand un outil parcourt un dossier, il ignore les sous-dossiers techniques. Leur contenu n'est
> donc **ni copié, ni archivé, ni chiffré, ni contrôlé** :
>
> - archives, intégrité, doublons : `build`, `dist`, `node_modules`, `venv` et tout dossier dont le
>   nom commence par `.` ou `__` ;
> - synchronisation de dossiers : `.git`, `.svn`, `.hg`, `.idea`, `.vscode`, `.venv`, `venv`,
>   `node_modules`, `__pycache__` ;
> - chiffrement : `.git`, `node_modules`, `__pycache__`.

### 🖼️ Images

Ces outils acceptent une ou plusieurs images, ou des dossiers entiers, et traitent plusieurs
images à la fois. Une image animée est réduite à sa première image, avec un avertissement.

#### Compresser des images

```powershell
sudsuite media compressor photo.jpg
```

- **Sans perte** : l'image reste identique.
- **Avec perte** : vous choisissez une qualité de 1 à 100. L'outil estime le risque de
  dégradation et la place gagnée.
- Conversion en WebP proposée, pour gagner encore plus.

#### Convertir des images

```powershell
sudsuite media convert .\mes_images
```

Vers PNG, JPEG, WebP, BMP, TIFF ou GIF. Les SVG sont acceptés en entrée. Les résultats vont dans
un dossier à part et les images déjà converties sont ignorées. La transparence devient un fond
blanc quand le format choisi ne la gère pas, comme le JPEG.

#### Redimensionner des images

```powershell
sudsuite media resize .\vacances
```

- **Remplissage** : remplit le cadre en recadrant au centre, par exemple pour passer du
  paysage au portrait.
- **Adaptation** : garde l'image entière et ajoute des bandes.
- **Étirage** : remplit le cadre en déformant l'image.

#### Tout faire en une fois

```powershell
sudsuite media master .\mon_dossier
```

Choisissez les étapes voulues parmi redimensionner, convertir et compresser. Pour un dossier, les
résultats vont dans un dossier `_MASTER` ; pour une seule image, à côté de l'original.

#### Supprimer l'arrière-plan

```powershell
sudsuite media cutout photo.jpg
```

Garde le sujet (personne, animal, objet) et retire le décor. Le fond devient **transparent**, en
PNG, ou **blanc**, en JPEG. Une image sans sujet net, comme un paysage, est ignorée.

Le détourage se fait sur votre PC : aucune image n'est envoyée. Il utilise un modèle de 170 Mo,
[ISNet](https://github.com/xuebinqin/DIS), qui n'est pas dans le programme. SudSuite le télécharge
depuis GitHub la première fois, avec votre accord, et contrôle son empreinte ; ensuite, l'outil
fonctionne sans connexion. Pour récupérer la place, supprimez le dossier `models` des
[réglages](#-réglages-et-clé).

#### Trier ses photos

```powershell
sudsuite media sorting
```

Déplace photos et vidéos dans des dossiers `Année / Mois`, comme `2023 / Janvier`, selon la
date de prise de vue, la date de modification, la date de création ou la date écrite dans le nom
du fichier. Les réglages sont gardés pour la fois suivante, et le **tri inverse** remet les
fichiers dans le dossier de départ.

> [!WARNING]
> Le **nettoyage complet** supprime les réglages et **toutes les photos** des dossiers de
> départ et d'arrivée. Une confirmation est demandée avant.

#### Renommer ses photos

```powershell
sudsuite media rename
```

Copie photos et vidéos dans un nouveau dossier `[Nom]_renamed`, avec un nom tiré de leur date de
prise de vue. Les originaux ne changent pas et un aperçu est affiché avant de confirmer.

Le format se compose avec `YYYY`, `MM`, `DD`, `HH`, `mm` et `SS`, plus `#` pour numéroter les
fichiers de même date. Exemple : `YYYYMMDD_HHmmSS_#`.

La **date de prise de vue** est celle que l'appareil a notée dans le fichier (EXIF pour les photos
JPEG, HEIC, PNG, WebP et TIFF, en-tête des vidéos MP4 et MOV). Une copie ou un téléchargement ne la
change pas. Si elle manque, comme sur une capture d'écran ou une photo reçue par messagerie, la date
écrite dans le nom est utilisée si elle commence par l'année (`IMG-20240229-WA0012`,
`2024-02-29 123456`), sinon la date de modification. Le bilan le signale.

#### Créer un QR code

```powershell
sudsuite media qr
sudsuite media qr "https://example.com" -o mon_qr.png
sudsuite media qr "https://example.com" --preset advanced --logo logo.png --fill-color "#102030" -o mon_qr.png
```

Couleurs, fond transparent, modules arrondis et logo au centre. Pour qu'il reste lisible, gardez
un fort contraste, et ajoutez `--error-correction H` avec un logo ou des formes arrondies.

### 📄 Documents

#### Transformer un PDF en images

```powershell
sudsuite media pdf2img document.pdf
```

Une image PNG ou JPEG par page, avec la résolution (DPI) de votre choix. Les marges blanches
peuvent être recadrées automatiquement.

#### Transformer un tableur en PDF

```powershell
sudsuite media excel2pdf rapport.xlsx
sudsuite media excel2pdf .\mes_tableurs -o .\pdf
```

Chaque feuille tient sur une seule page, même un très grand tableau. Accepte `.xls`, `.xlsx`,
`.xlsm` et `.ods`. Excel est utilisé s'il est installé, sinon LibreOffice.

#### Extraire le texte (OCR)

```powershell
sudsuite media ocr .\scans
sudsuite media ocr document.pdf -l fra -o .\texte
```

Crée un fichier texte par document. Le texte déjà présent dans un PDF est repris tel quel ;
seules les pages scannées passent par Tesseract. Sans Tesseract, les images et les pages
scannées ne peuvent donc pas être lues.

Par défaut, l'outil cherche du français et de l'anglais (`-l fra+eng`).

#### Alléger un document Word

```powershell
sudsuite media docx document.docx
sudsuite media docx .\documents -o .\documents_allégés --mode lossless
```

Réduit le poids des images du document. L'original n'est pas modifié.

| Mode | Effet |
|---|---|
| `lossless` | Aucune perte de qualité |
| `smart` (par défaut) | Convertit les photos en JPEG si le gain dépasse 10 % |
| `aggressive` | Gain maximal, avec une perte de qualité possible |

### 📂 Fichiers et dossiers

#### Compresser ou décompresser un dossier

```powershell
sudsuite media archive
sudsuite media archive -i .\projet --mode 3 --exclude-folder cache,tmp
sudsuite media archive -d -i archive.zip -o .\destination
```

| Mode | Format | Pour |
|---|---|---|
| `1` | ZIP | Aller vite |
| `2` | ZIP (BZip2) | Un compromis entre vitesse et poids |
| `3` | TAR.XZ | Le fichier le plus petit |

L'archive est contrôlée après sa création. Avec `-d`, donnez une archive ou un dossier d'archives : chacune est extraite
dans son propre sous-dossier, sauf avec `--no-subfolder`.

#### Voir ce qui prend de la place

```powershell
sudsuite media weight "C:\Users\Moi\Documents" --depth 2 --top 10
```

Affiche les sous-dossiers du plus lourd au plus léger et, avec `--top`, les plus gros fichiers.

#### Trouver les doublons

```powershell
sudsuite media duplicate .\mes_fichiers
sudsuite media duplicate .\mes_photos --similar --threshold 6
```

Trouve les fichiers strictement identiques. Rien n'est supprimé : après votre accord, les copies
sont déplacées dans un dossier de quarantaine, avec la liste de leurs emplacements d'origine.

`--similar` signale aussi les images qui se ressemblent, sans jamais les déplacer.

### 🎬 Vidéo et audio

Ces trois outils acceptent des fichiers ou des dossiers entiers et utilisent
[FFmpeg](https://ffmpeg.org/), gratuit, à installer une fois :

```powershell
winget install Gyan.FFmpeg.Essentials
```

Les originaux ne changent pas et la date de prise de vue est gardée. Les sous-titres ne sont pas
repris. Une vidéo HDR peut paraître plus terne une fois réencodée.

#### Alléger des vidéos

```powershell
sudsuite media video film.mov
```

Crée un MP4 (H.264) qui s'ouvre partout, ou un M4A pour un son. Trois qualités au choix :
**fidèle**, **équilibrée** ou **légère**. Limiter l'image à 1080p, 720p ou 480p allège encore plus ;
une vidéo n'est jamais agrandie. Si le résultat n'est pas plus léger, il n'est pas gardé.

#### Convertir vidéos et sons

```powershell
sudsuite media transcode .\films
```

Vers MP4, MKV, WebM, MP3, M4A, WAV ou FLAC. Quand le contenu convient déjà au nouveau format, il est
recopié tel quel : c'est immédiat et sans perte. Une conversion relancée ignore les fichiers déjà
faits.

#### Extraire le son

```powershell
sudsuite media sound concert.mp4
```

Vers MP3, M4A, WAV ou FLAC. Le M4A garde le plus souvent le son d'origine, sans perte.

### 🔄 Synchronisation

#### Synchroniser deux dossiers

```powershell
sudsuite git folder                                      # pose les questions
sudsuite git folder U:\ D:\Sauvegarde --once --test      # montre sans rien modifier
sudsuite git folder U:\ D:\Sauvegarde --once             # une seule fois
sudsuite git folder U:\ D:\Sauvegarde --live --interval 30   # en continu, toutes les 30 s
```

Copie les fichiers manquants et garde la version la plus récente de chaque fichier.

| Option | Effet |
|---|---|
| `--test` | Affiche ce qui serait fait, sans rien modifier |
| `--direction left-to-right` | Sens unique : le premier dossier fait référence |
| `--direction right-to-left` | Sens unique : le second dossier fait référence |
| `--delete` | Répercute aussi les suppressions |
| `--compact` | En continu, affiche une seule ligne d'état |

> [!IMPORTANT]
> **En sens unique**, la source remplace le fichier d'en face même s'il est plus récent.

**Suppressions.** Sans `--delete`, un fichier supprimé d'un côté est recopié depuis l'autre. Avec
`--delete`, les suppressions faites *depuis la dernière synchronisation* sont répercutées : faites
donc d'abord une synchronisation normale, puis essayez avec `--delete --test`.

Les fichiers retirés sont gardés 30 jours (`--trash-retention-days` pour changer) dans
`.sud_folder_sync_state\trash`, dans le [dossier des réglages](#-réglages-et-clé). Pour en
restaurer un, recopiez-le depuis `left` ou `right` vers son dossier d'origine. Si tout un côté
devait être vidé, la synchronisation s'arrête sans rien supprimer.

**Noms affichés.** Pour remplacer « Gauche » et « Droite », créez `sud_folder_sync_config.json`
dans le même dossier de réglages :

```json
{
  "left_label": "serveur",
  "right_label": "local"
}
```

#### Mettre à jour ses dépôts Git

```powershell
sudsuite git git
```

Met à jour (`pull`) plusieurs dépôts en parallèle, une fois ou en continu. Ajoutez vos dépôts avec
le choix `3`, un par un ou en analysant un dossier parent. Vos modifications non committées sont
mises de côté, puis remises en place. Rien n'est jamais envoyé (`push`).

### 🔒 Sécurité

#### Chiffrer un dossier

```powershell
sudsuite security vault
```

Chiffre un dossier vers un autre, par exemple celui de Google Drive ou OneDrive. Trois choix :

1.  **Chiffrer** : copie chiffrée du dossier local vers le cloud.
2.  **Déchiffrer** : copie lisible du cloud vers le dossier local.
3.  **Synchroniser en continu** : répercute dans les deux sens les ajouts, les modifications
    **et les suppressions**.

La synchronisation s'arrête sans rien supprimer si un dossier déjà synchronisé est vide ou
introuvable. Un fichier modifié des deux côtés est gardé en deux versions.

> [!CAUTION]
> La clé est créée au premier usage dans `.sudsuite\sudsuite.key`, dans votre dossier
> personnel. **Sans elle, vos fichiers chiffrés sont perdus.** Gardez-en une copie en lieu sûr,
> hors du dossier chiffré, et copiez-la sur vos autres PC pour y lire vos fichiers.

Dans la fenêtre, « Copier la clé ailleurs » s'en charge ; sur l'autre PC, « J'en ai déjà une »
l'installe.

#### Contrôler l'intégrité d'un dossier

```powershell
sudsuite security integrity create .\archives -o archives.json
sudsuite security integrity verify archives.json --root .\archives
```

Enregistre l'empreinte de chaque fichier, puis signale ceux qui ont été modifiés, ajoutés ou
supprimés. Rangez le fichier `.json` hors du dossier contrôlé, si possible sur un autre support.

## ⬆️ Mettre à jour

**Dans la fenêtre** : une pastille **Mise à jour** apparaît à côté de **Réglages** quand une nouvelle
version existe. Cliquez dessus, puis sur **Installer la version…** : SudSuite la télécharge, la vérifie
et redémarre. Rien ne s'installe sans votre clic. **Rechercher**, au même endroit, vérifie tout de
suite.

**Dans un terminal** :

```powershell
sudsuite update
```

Télécharge la dernière version, vérifie son empreinte et son démarrage, puis remplace l'ancienne.
En cas de problème, la version en place est gardée. La même action se trouve dans le menu
**Installation et mises à jour**.

Le terminal prévient aussi quand une nouvelle version existe, sans jamais l'installer seul. La
recherche interroge GitHub une fois par jour dans le terminal, à l'ouverture puis toutes les quatre
heures dans la fenêtre, sans rien envoyer de vos fichiers. Elle se désactive au même endroit, ou dans
les **Réglages** de la fenêtre.

> [!NOTE]
> La version 1.0.0 ne sait pas encore se mettre à jour : téléchargez une dernière fois
> SudSuite depuis la page
> [Releases](https://github.com/Nicolas-Vinckier/SudSuite/releases/latest).

## 📁 Réglages et clé

Ils sont dans le dossier `.sudsuite` de votre dossier personnel, par exemple
`C:\Users\Moi\.sudsuite` :

| Élément | Emplacement |
|---|---|
| Clé de chiffrement | `sudsuite.key` |
| Synchronisation (dossiers et dépôts Git) | `SudGit\` |
| Tri des photos | `SudMedia\` |
| Modèle de détourage | `models\` |
| Recherche des mises à jour | `updates.json` |
| Réglages de la fenêtre | `window.json` |

Pour les placer ailleurs, définissez les variables d'environnement `SUDSUITE_KEY` (fichier de la
clé) et `SUDSUITE_DATA_DIR` (dossier des réglages). Si le programme est rangé dans le dossier du
code source de SudSuite, il utilise les réglages de la version Python qui s'y trouvent.

## 🔒 Confidentialité

SudSuite ne collecte aucune donnée et n'envoie vos fichiers à personne : tout est traité sur votre PC.
Il n'utilise Internet que pour :

- chercher et télécharger ses mises à jour sur GitHub, ce que vous pouvez désactiver ;
- télécharger une fois le modèle de détourage depuis GitHub, quand vous le demandez ;
- synchroniser vos dépôts Git avec les serveurs que vous avez vous-même configurés.

## 🐍 Version Python

Les mêmes outils existent en Python (3.10 ou plus récent). Les archives, les fichiers chiffrés et
la clé sont compatibles entre les deux versions.

```bash
git clone https://github.com/Nicolas-Vinckier/SudSuite.git
cd SudSuite
pip install -r requirements.txt
python sudsuite.py                      # menu principal
python sudsuite.py media resize photo.jpg
```

Dans les exemples plus haut, remplacez `sudsuite` par `python sudsuite.py`. Pour mettre à jour :

```bash
git pull
pip install --upgrade -r requirements.txt
```

Les différences avec le programme Windows sont décrites dans
[DEVELOPPEMENT.md](DEVELOPPEMENT.md#différences-entre-les-deux-versions).
