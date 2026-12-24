# 🛠️ Tools - Sud Suite

Bienvenue dans la suite d'outils **Sud**, une collection de scripts Python répartis en trois packages (`SudMedia`, `SudGit`, `SudSecurity`) qui s'appuient sur une bibliothèque commune, `SudCore`.

## 📥 Télécharger SudSuite (sans rien installer)

1.  Ouvrez la page [Releases](https://github.com/Nicolas-Vinckier/SudSuite/releases/latest).
2.  Sous « Assets », téléchargez `sudsuite.exe`.
3.  Double-cliquez dessus : le menu s'ouvre. Tapez le numéro d'un outil, `0` pour quitter.

Windows peut afficher un avertissement, car le programme n'est pas signé : « Informations
complémentaires », puis « Exécuter quand même ».

Dans un terminal, un outil se lance aussi directement :

```powershell
.\sudsuite.exe                                  # menu principal
.\sudsuite.exe media weight "C:\Users\Moi"      # lance un outil
.\sudsuite.exe media weight --help              # aide d'un outil
```

Le programme contient les 18 outils et fonctionne sans Python (voir « Version Rust »).

### Mettre à jour

Le programme ne se met pas à jour tout seul :

1.  Fermez SudSuite, y compris une synchronisation continue en cours.
2.  Téléchargez le nouveau `sudsuite.exe` depuis la page
    [Releases](https://github.com/Nicolas-Vinckier/SudSuite/releases/latest).
3.  Remplacez l'ancien fichier par le nouveau, au même endroit.

Vos réglages et votre clé de chiffrement sont conservés : ils sont dans le dossier
`.sudsuite` de votre dossier personnel, pas dans le programme.

Pour être prévenu des nouvelles versions : sur la page du dépôt GitHub, **Watch** >
**Custom** > **Releases**.

Avec la version Python, dans le dossier de SudSuite :

```bash
git pull
pip install --upgrade -r requirements.txt
```

## ▶️ Lancer SudSuite avec Python

Un point d'entrée unique et un point d'entrée par package :

```bash
python sudsuite.py                       # menu principal (media / git / security)
python sudsuite.py media                 # menu de SudMedia
python sudsuite.py media compressor ...  # lance un outil directement avec ses arguments
python -m SudMedia                       # menu de SudMedia
python -m SudGit                         # menu de SudGit
python -m SudSecurity                    # menu de SudSecurity
python sudsuite.py --list                # liste les packages (ou les outils d'un package)
```

Chaque outil reste utilisable seul (`python -m SudMedia.image_compressor`).

| Package | Outils (clé du lanceur) |
|---|---|
| `SudMedia` | `compressor`, `sorting`, `rename`, `convert`, `resize`, `master`, `pdf2img`, `excel2pdf`, `archive`, `weight`, `duplicate`, `ocr`, `docx`, `qr` |
| `SudGit` | `git`, `folder` |
| `SudSecurity` | `vault`, `integrity` |
| `SudCore` | bibliothèque partagée (fichiers, console, lanceur), sans point d'entrée |

## 🚀 Outils Inclus

### 1. 📉 Sud Compressor (`image_compressor.py`)

Un compresseur d'images intelligent capable de réduire drastiquement la taille de vos fichiers tout en vous informant des risques de perte de qualité.

- **Formats supportés** : JPEG, PNG, WebP.
- **Mode Sans Perte (Lossless)** : Optimise l'image sans aucune dégradation visuelle (idéal pour l'archivage).
- **Mode Avec Perte (Lossy)** : Permet de choisir un niveau de qualité (1-100) et simule le gain d'espace avant de sauvegarder.
- **Conversion WebP** : Option pour convertir automatiquement vos images en format WebP pour un gain d'espace maximal.
- **Analyse de Risque** : Le script affiche une analyse textuelle (Risque faible, modéré ou élevé) selon la qualité choisie.

### 2. 📂 Sud Sorting (`image_sorting.py`)

Un outil d'organisation automatisé pour vos photos et vidéos. Il trie vos fichiers en vrac dans une structure de dossiers propre et chronologique.

- **Structure de sortie** : `Destination / Année / Mois / Fichier` (ex: `2023 / Janvier / photo.jpg`).
- **3 Modes de Détection de Date** :
  1.  **Date de modification** : Basé sur le système de fichiers.
  2.  **Date de création** : Basé sur les métadonnées de création.
  3.  **Nom du fichier** : Détecte les dates dans les noms.
- **Auto-détection intelligente** : Analyse un échantillon de 10% de vos fichiers pour deviner le format de date (`AAAAMMDD`, `DDMMAAAA` ou `MMDDAAAA`).
- **Mode "Lazy"** : Si vous configurez un dossier vide, le script ne vous posera de questions sur le format que lors du premier tri effectif.
- **Configuration locale** : Les réglages sont enregistrés dans `SudMedia/configs`, créé automatiquement et ignoré par Git.
- **Trie inversé (Restauration)** : Option pour annuler un tri et renvoyer tous les fichiers de la destination vers la source (avec gestion des doublons).
- **Full Cleaning** : Option pour tout réinitialiser (suppression de la config et de TOUTES les photos dans source/destination après confirmation du nombre d'éléments).

### 3. 📦 Sud Archive (`folder_compressor.py`)

Un outil de compression de dossiers intelligent pour archiver vos projets tout en ignorant les fichiers inutiles.

- **3 Modes de Compression** :
  1. **Classique** : Vitesse maximale (ZIP).
  2. **Medium** : Équilibre poids/vitesse (ZIP optimisé).
  3. **Ultra** : Compression maximale (Format `.tar.xz` via LZMA).
- **Filtres Smart** : Ignore automatiquement les dossiers comme `.git`, `node_modules`, `__pycache__`, etc.
- **Exclusions personnalisées** : Peut ignorer des dossiers, fichiers ou extensions via `--exclude-folder`, `--exclude-file` et `--exclude-extension`.
- **Auto-Naming** : Génère automatiquement un nom avec horodatage (ex: `Projet_Archive_20240414_2125.zip`).
- **Progression en temps réel** : Affiche le pourcentage, les fichiers et octets traités, la vitesse actuelle, le temps écoulé et une estimation du temps restant, y compris avec les moteurs externes compatibles.
- **Estimation & Vérification** : Calcule le gain d'espace et vérifie l'intégrité de l'archive après création.

Le fichier `folder_compressor.py` sert uniquement de façade et d'interface en ligne
de commande. Son moteur est découpé dans `SudMedia/utils/folder_archive/` : chemins et
sécurité, progression, détection des outils, compression, extraction et
vérification.

### 4. 🏷️ Sud Rename (`image_renamer.py`)

Un outil de renommage en masse puissant basé sur la date de modification des fichiers. Idéal pour uniformiser les noms de fichiers provenant de différentes sources.

- **Sécurité maximale** : Crée automatiquement un nouveau dossier `[Nom]_renamed` pour ne pas écraser vos fichiers originaux.
- **Basé sur la date** : Utilise la date de dernière modification pour générer le nouveau nom.
- **Format flexible** : Supporte les tokens `YYYY`, `MM`, `DD`, `HH`, `mm`, `SS`.
- **Gestion des collisions** : Utilise le token `#` pour ajouter un index si plusieurs fichiers ont le même horodatage.
- **Support Multi-Média** : Fonctionne avec les images et les vidéos.
- **Sécurité** : Prévisualisation des 5 premiers fichiers avant confirmation du renommage.
- **Prévisualisation** : Affiche un échantillon des changements avant confirmation.

### 5. 🔄 Sud Convert (`image_converter.py`)

Un outil de conversion d'images polyvalent qui permet de changer le format de vos fichiers tout en préservant la qualité maximale.

- **Formats de sortie supportés** : PNG, JPEG, WebP, BMP, TIFF, GIF.
- **Entrée SVG** : les `.svg` sont rastérisés (nécessite `pip install resvg-py`), aussi pour Resize, Master (sortie PNG si aucune conversion n'est demandée), la recherche d'images similaires, l'OCR et le logo QR. Le SVG n'est pas un format de sortie.
- **Conversion Sans Perte** : Utilise les réglages optimaux pour chaque format (ex: `lossless=True` pour le WebP).
- **Idempotence** : Détecte les fichiers déjà convertis dans le dossier de destination et les ignore pour éviter les doublons et gagner du temps.
- **Organisation de sortie** : Crée automatiquement un dossier `[Nom]_convert` ou `converted` pour isoler les fichiers transformés.
- **Double Barre de Progression** : Rendu fluide affichant l'avancement global du lot ainsi que l'état de traitement de l'image actuelle sur une seule ligne.
- **Auto-Gestion du canal Alpha** : Convertit intelligemment la transparence (RGBA vers RGB) vers un fond blanc lors du passage vers des formats comme le JPEG.

### 6. 📏 Sud Resize (`image_resizer.py`)

Un outil puissant pour redimensionner vos images tout en gérant intelligemment le rapport d'aspect. Parfait pour adapter des photos haute résolution à des formats spécifiques (ex: passage du paysage au portrait) sans déformation.

- **Modes de Redimensionnement** :
  1. **Remplissage (Fill)** : Redimensionne et recadre automatiquement l'image au centre pour remplir les dimensions cibles. Idéal pour transformer une photo paysage en portrait.
  2. **Adaptation (Fit)** : Redimensionne l'image pour qu'elle tienne entièrement dans le cadre (ajoute des bandes si nécessaire).
  3. **Étirage (Stretch)** : Redimensionne sans conserver le ratio (déformation).
- **Auto-Naming** : Sauvegarde les fichiers avec les dimensions et un horodatage (`YYYYMMDD_HHMMSS`) pour éviter les écrasements.
- **En masse** : Supporte le traitement de fichiers uniques ou de dossiers entiers.
- **Qualité** : Utilise le rééchantillonnage Lanczos pour une netteté maximale.

### 7. 🚀 Sud Master (`image_master.py`)

L'outil ultime de la suite qui permet de combiner le redimensionnement, la conversion et la compression en une seule opération fluide.

- **Workflow tout-en-un** : Sélectionnez les étapes à la carte (Resize, Convert, Compress) selon vos besoins.
- **Intelligent & Adaptatif** :
  - **Fichier seul** : Sauvegarde le résultat au même endroit avec un suffixe descriptif (ex: `image_800x600_min.webp`).
  - **Dossier complet** : Regroupe tout le traitement dans un dossier de sortie dédié (`_MASTER`).
- **Optimisation séquentielle** : Applique toutes les transformations en une seule fois pour une rapidité maximale et une usure minimale du disque.
- **Bilan Complet** : Affiche un résumé détaillé du gain d'espace total après le traitement combiné.

### 8. 📄 Sud PDF to Image (`pdf_to_image.py`)

Convertit un ou plusieurs PDF en images PNG ou JPEG, avec choix du DPI et recadrage automatique optionnel des marges blanches.

- **Traitement par lot** : Accepte un PDF, plusieurs chemins ou un dossier complet.
- **Qualité réglable** : Permet de choisir précisément la résolution de rendu en DPI.
- **Sorties sûres** : Isole les résultats dans un dossier dédié et protège les noms identiques au sein d'un même lot.

### 9. ⚖️ Sud Weight (`folder_weight.py`)

Analyse le poids d'un dossier, affiche son arborescence triée par taille et peut lister les fichiers les plus lourds.

- **Analyse efficace** : Un seul parcours du dossier avec suivi des erreurs d'accès.
- **Affichage configurable** : Profondeur, top des fichiers et exclusions techniques réglables.
- **Mode automatisable** : Interface interactive ou arguments en ligne de commande.

La version Rust ignore les jonctions Windows, comme les liens symboliques, pour ne
pas compter deux fois un même dossier (voir « Version Rust »).

### 10. 📊 Sud Excel to PDF (`excel_to_pdf.py`)

Convertit des fichiers Excel en PDF en ajustant chaque feuille sur une seule
page, y compris lorsque le tableau est très grand.

- **Une page par feuille** : Excel force la largeur et la hauteur a une page ; LibreOffice utilise `SinglePageSheets` en repli.
- **Traitement par lot** : Accepte des fichiers Excel individuels ou des dossiers.
- **Formats acceptés** : `.xls`, `.xlsx`, `.xlsm` et `.ods`.
- **Sorties sûres** : Ne remplace pas un PDF existant portant le même nom.

### 11. 🔒 Sud Vault Sync (`sud_vault_sync.py`)

Un outil de sécurité robuste permettant de chiffrer un dossier local vers un dossier distant (type Google Drive, OneDrive) et de synchroniser les modifications de manière bidirectionnelle.

- **Gestion Sécurisée de la Clé** : Génération et chargement d'un fichier `sudsuite.key`, stocké hors du dépôt dans `~/.sudsuite/` (ou à l'emplacement donné par la variable `SUDSUITE_KEY`) avec des droits restreints à votre utilisateur. À conserver précieusement et à copier sur vos autres PC.
- **Chiffrement par blocs** : les fichiers sont chiffrés par blocs de 4 Mo (jamais chargés entièrement en mémoire), avec détection des fichiers tronqués, réordonnés ou altérés, et écriture atomique.
- **Format `.sud` v1 uniquement** : les anciens fichiers `.sud` (chiffrés en un seul bloc) ne sont plus lus ; déchiffrez-les avec une version antérieure avant de migrer.
- **Mode Chiffrement (Local -> Cloud)** : Chiffre le contenu complet d'un dossier avec l'extension `.sud` en conservant l'arborescence.
- **Mode Déchiffrement (Cloud -> Local)** : Restaure les fichiers originaux à partir du dossier chiffré.
- **Synchronisation Continue Bidirectionnelle** : Applique intelligemment les ajouts, modifications et suppressions entre le local et le dossier chiffré cloud en permanence.
- **Sécurité** : Les fichiers originaux ne sont écrasés qu'en cas de mise à jour légitime et les modes unidirectionnels ne font que des copies.

### 12. 📥 SudGit Sync (`SudGit/sud_git_sync.py`)

Un outil d'automatisation puissant pour surveiller et mettre à jour (pull) plusieurs dépôts Git locaux simultanément et en parallèle.

- **Synchronisation Parallèle** : Traite plusieurs dépôts en même temps via multithreading (parallélisme configurable, 5 par défaut) pour une rapidité maximale.
- **Auto-Stash Intelligent** : Détecte les modifications locales non commitées, les met en sécurité (stash) avant le pull, puis les restaure automatiquement (stash pop) sans perturber votre travail en cours.
- **Modes de Lancement** :
  - **Unique** : Une vérification complète à la demande.
  - **Continu** : Boucle de surveillance automatique avec intervalle configurable (ex: toutes les 60s).
- **Scan en Masse** : Ajoutez instantanément tous vos projets en scannant un dossier parent (détection automatique des dossiers `.git`).
- **Clean Sync (Prune)** : Utilise `git fetch --prune` pour nettoyer automatiquement les références aux branches supprimées sur le serveur.
- **Sécurité & Visibilité** : Affichage thread-safe et en tableau pour une gestion claire des dépôts. Aucune opération de `push` automatique.
- **Bilan Global** : Statut précis pour chaque dépôt (À jour, Mis à jour, Erreur) et affichage de la durée totale.

### 13. 🔄 SudFolder Sync (`SudGit/sud_folder_sync.py`)

Synchronise deux répertoires en bidirectionnel, par exemple un lecteur réseau `U:\` avec un disque secondaire `D:\Sauvegarde`.

- **Comparaison metadata** : se base sur la date de création, la date de modification et la taille du fichier.
- **Bidirectionnel** : copie les fichiers absents dans l'autre dossier et remplace la version la moins récente.
- **Mode unique ou live** : exécution ponctuelle ou boucle avec intervalle configurable (`30s`, `60s`, etc.).
- **Scan léger** : le mode live vérifie d'abord une signature metadata rapide pour éviter les copies inutiles.
- **Sécurité** : ne propage pas les suppressions automatiquement et signale les conflits ambigus.
- **Suppressions protégées (`--delete`)** : Avant toute opération, un manifeste horodaté liste les fichiers à retirer dans `SudGit/.sud_folder_sync_state/deletion_plans/`. Les fichiers sont déplacés dans `SudGit/.sud_folder_sync_state/trash/` pour restauration. Le tampon est conservé 30 jours par défaut, puis purgé lors d'une exécution suivante ; réglez cette durée avec `--trash-retention-days N`. Si une vague de suppressions viderait entièrement un côté, la synchronisation est bloquée et l'état n'est pas mis à jour. Un scan incomplet interrompt aussi l'exécution.
  Pour restaurer, retrouvez le lot indiqué dans le manifeste puis recopiez le fichier depuis son sous-dossier `left/` ou `right/` vers le dossier d'origine, avec le même chemin relatif.

### 14. 🧬 Sud Duplicate (`SudMedia/sud_duplicate.py`)

Détecte les fichiers strictement identiques et, sur demande, les images
visuellement similaires.

- **Détection sûre** : Préfiltrage par taille puis comparaison SHA-256.
- **Similarité visuelle** : Empreinte perceptuelle dHash avec seuil réglable.
- **Aucune suppression automatique** : Les copies exactes sont déplacées dans
  une quarantaine horodatée.
- **Restauration possible** : Chaque quarantaine contient un manifeste indiquant
  l'origine et la destination de tous les fichiers déplacés.

### 15. 🛡️ Sud Integrity (`SudSecurity/sud_integrity.py`)

Crée puis vérifie un manifeste d'intégrité pour un dossier important.

- **Empreintes SHA-256** : Lecture en flux, adaptée aux fichiers volumineux.
- **Diagnostic complet** : Signale les fichiers modifiés, absents et ajoutés.
- **Format portable** : Chemins relatifs et manifeste JSON lisible.
- **Protection des chemins** : Refuse les entrées qui tentent de sortir du
  dossier contrôlé.

### 16. 🔤 Sud OCR (`SudMedia/sud_ocr.py`)

Extrait le texte des images et des PDF dans des fichiers UTF-8.

- **PDF hybrides** : Réutilise le texte natif quand il existe et n'applique
  l'OCR qu'aux pages scannées.
- **Traitement par lot** : Accepte plusieurs fichiers ou des dossiers complets.
- **Tolérance aux erreurs** : Un document illisible n'arrête pas le reste du lot.
- **Sorties isolées** : Un fichier texte paginé est créé pour chaque document.

### 17. 📦 Sud DOCX Optimizer (`SudMedia/docx_optimizer.py`)

Optimise la taille des documents Word `.docx` sans modifier l'original. Le moteur travaille directement sur le package OOXML et vérifie son intégrité après traitement.

- **Sans perte** : recompression des PNG uniquement, sans changement de format.
- **Intelligent (recommandé)** : convertit en JPEG seulement les PNG opaques à profil photographique et seulement si le gain est significatif.
- **Agressif** : teste tous les PNG opaques et peut aussi recomprimer les JPEG existants.
- **Transparence protégée** : les PNG utilisant réellement un canal alpha restent en PNG.
- **Références OOXML sécurisées** : mise à jour automatique des fichiers `.rels` et de `[Content_Types].xml` lors d'un changement `.png` → `.jpg`.
- **Original préservé** : sortie horodatée par défaut et vérification CRC + relations internes après génération.

### 18. 🔳 Sud QR Code (`SudMedia/qr_code_generator.py`)

Crée des QR codes fonctionnels avec un niveau de personnalisation simple ou très avancé.

- **Niveaux de complexité** : préréglages `simple`, `standard` et `advanced`.
- **Personnalisation fine** : version QR, correction d'erreur, taille des modules, marge, couleurs, transparence, format de sortie et modules arrondis.
- **Logo central** : insertion optionnelle d'une image avec ratio contrôlé, à utiliser avec une correction d'erreur élevée.
- **Sorties sûres** : ne remplace pas un fichier existant sauf avec `--overwrite`.

---

## 🦀 Version Rust

Le dossier `rust/` contient un programme unique, `sudsuite`, avec les mêmes menus et les
mêmes 18 outils que `sudsuite.py`. Il fonctionne sans Python. La version Python reste
disponible en parallèle.

`git folder` et `media sorting` utilisent les mêmes réglages que la version Python (dans
`SudGit/` et `SudMedia/configs/`), et `git folder` le même état et le même tampon : on
peut passer de l'une à l'autre. Hors du dépôt, ces fichiers vont dans `~/.sudsuite/`, ou
dans le dossier donné par la variable `SUDSUITE_DATA_DIR`.

Le nettoyage complet de `media sorting` refuse de supprimer la racine d'un disque, un lien
ou un dossier qui contient votre dossier personnel ou SudSuite.

`security vault` lit et écrit les mêmes fichiers `.sud`, la même clé et le même état que la
version Python. En synchronisation continue, il s'arrête sans rien supprimer si un dossier
déjà synchronisé est vide ou introuvable, et garde les deux versions d'un fichier modifié
des deux côtés.

`media archive` compresse et décompresse avec son propre moteur parallèle : ni 7-Zip ni XZ
ne sont nécessaires, et les options `--engine`, `--sevenzip`, `--xz` et `--diagnostic`
n'existent pas. Les archives se lisent dans les deux versions. Les outils d'images gardent
les profils de couleurs et préviennent quand seule la première image d'une animation est
conservée.

`media pdf2img` et `media ocr` lisent les PDF sans bibliothèque externe. L'OCR des images et
des pages scannées demande toujours **Tesseract**, et `media excel2pdf` demande **Excel** ou
**LibreOffice** ; les macros des classeurs ne sont pas exécutées. `media docx` ne modifie que
les images et leurs liens, et refuse un document signé.

```bash
cd rust
cargo run --release                                   # menu principal
cargo run --release -- media weight "C:\Users\Moi"    # lance un outil
cargo build --release                                 # crée target/release/sudsuite.exe
cargo test                                            # lance les tests
```

Il faut [Rust](https://rustup.rs) et un compilateur C : Visual Studio Build Tools, ou
WinLibs (`winget install BrechtSanders.WinLibs.POSIX.UCRT`) avec la variante GNU de Rust.

### Publier une nouvelle version

GitHub compile le programme et le publie dans les Releases quand on envoie un tag :

```bash
git tag v1.2.3
git push origin v1.2.3
```

Pour un essai sans publier : onglet **Actions** > **Programme Windows** > **Run workflow**. Le
fichier est ensuite en bas de la page de l'exécution, sous « Artifacts ».

## 🛠️ Installation

1.  Assurez-vous d'avoir [Python](https://www.python.org/) installé.
2.  Installez les dépendances Python (toutes, ou par package) :
    ```bash
    pip install -r requirements.txt
    pip install ".[media]"      # Pillow, PyMuPDF, qrcode
    pip install ".[security]"   # cryptography
    pip install ".[banner]"     # pyfiglet : bandeaux ASCII générés (sinon texte simple)
    pip install -e .            # requis pour lancer un outil seul (python -m SudMedia.<outil>)
    ```
3.  `pdf_to_image.py` et l'OCR de PDF nécessitent **PyMuPDF** (inclus dans `.[media]`).
4.  Pour `excel_to_pdf.py`, installez **Microsoft Excel** ou **LibreOffice**.
    Sous Windows, Excel est utilisé en priorité ; LibreOffice sert de repli et
    son exécutable `soffice` est détecté automatiquement.
5.  Pour `sud_ocr.py`, installez **Tesseract OCR** sur le système avec les
    langues souhaitées (`fra` et/ou `eng`). Les PDF nécessitent aussi
    **PyMuPDF**. Le chemin de Tesseract peut être transmis avec `--tesseract`
    s'il n'est pas dans le PATH.
6.  `qr_code_generator.py` nécessite `qrcode[pil]` (inclus dans `.[media]`).

### Vérifier la suite

Depuis la racine de SudSuite (tests de `SudCore`, `SudMedia`, `SudGit` et `SudSecurity`) :

```bash
python -m pytest -q
```

À chaque envoi sur `main`, GitHub lance ces tests et ceux de la version Rust
(`.github/workflows/tests.yml`).

### Traitement parallèle des images

Compressor (réglages groupés), Convert, Resize, Master et la recherche d'images
similaires traitent jusqu'à 8 images à la fois. Ce nombre baisse automatiquement
selon le processeur et la taille de la plus grande image, pour limiter la mémoire
utilisée (`SudMedia/utils/image/workers.py`).

### Fonctions partagées et architecture modulaire (`SudMedia/utils/`)

Les primitives de fichiers (`collect_files`, `hash_file`, `unique_path`, `clean_input_path`, `paths_overlap`, écritures atomiques), les formats (`format_size`, `format_duration`) et la console (`safe_print`, `get_emojis`, `ask_path`) vivent dans **`SudCore`**, partagé par tous les packages ; chaque sous-package de `SudMedia.utils` s'importe directement, sans façade. Les utilitaires et moteurs de SudMedia sont centralisés et organisés par **thèmes de fonctionnalités généralistes** dans le package `SudMedia/utils/` :

- **`SudMedia/utils/filesystem/`** : Parcours filtré (`walk_filtered`, `scan_folder`), collecte de fichiers (`collect_files`, `collect_target_files`), gestion sécurisée des chemins (`clean_input_path`, `unique_path`, `safe_member_path`), écritures atomiques (`atomic_write_text`, `atomic_write_json`) et mise en quarantaine (`quarantine_files`).
- **`SudMedia/utils/hashing/`** : Empreintes binaires (`hash_file`, `content_hash`), empreintes perceptuelles pour images (`difference_hash`, `hamming_distance`) et indexation métrique par BK-Tree (`HammingIndex`).
- **`SudMedia/utils/image/`** : Constantes multimédias, configuration Pillow, redimensionnement géométrique (`resize_image`) et options de sauvegarde / conversion.
- **`SudMedia/utils/progress/`** : Barre de progression universelle (`Progress`), proxy de lecture (`ProgressReader`) et formatage temporel compact (`format_duration`, `format_size_short`).
- **`SudMedia/utils/metrics/`** : Analyse des variations de taille (`analyze_size_change`, `format_size`), estimation de risque qualité (`analyze_quality`) et bilans d'opérations (`ProcessingStats`, `print_processing_summary`).
- **`SudMedia/utils/folder_archive/`** : Moteurs de compression (`compress_zip_*`, `compress_tar_xz_*`), d'extraction et de vérification d'intégrité.
- **`SudMedia/utils/duplicate/`** : Moteur de détection de doublons exacts et visuels (`scan_duplicates`, `quarantine_duplicates`).
- **`SudMedia/utils/ocr/`** : Moteur OCR et extraction textuelle (`extract_document`, `process_documents`, `TesseractBackend`).
- **`SudMedia/utils/office/`** : Conversion Excel/PDF et optimisation DOCX (`convert_spreadsheet_to_pdf`, `optimize_docx`, `verify_docx_package`).


---

## 📖 Utilisation

### Compresser une image

Lancez le script en passant le chemin d'une ou plusieurs images en argument :

```bash
python -m SudMedia.image_compressor photo.jpg
```

Suivez ensuite les instructions interactives dans le terminal.

### Trier ses photos

Lancez simplement le script et suivez le guide de configuration initial :

```bash
python -m SudMedia.image_sorting
```

Le menu interactif vous propose 4 options :

1.  **Utiliser la config actuelle** : Lance le tri configuré.
2.  **Recommencer la config** : Change les dossiers source/destination ou le mode.
3.  **Trie inversé** : Ramène les fichiers triés vers la source.
4.  **Full cleaning** : Supprime la config et vide les dossiers source/dest.

### Compresser ou Décompresser un dossier / des archives

```bash
python -m SudMedia.folder_compressor
```

Laissez-vous guider par le menu interactif pour compresser un dossier ou décompresser une archive / tout un dossier d'archives.

**Compression en ligne de commande :**
```bash
python -m SudMedia.folder_compressor --input ./mon_dossier --mode 1 --exclude-folder cache,tmp --exclude-file secrets.txt --exclude-extension log
```

**Décompression en ligne de commande :**
```bash
# Décompresser une seule archive
python -m SudMedia.folder_compressor -d --input ./mon_archive.zip --output ./destination

# Décompresser toutes les archives d'un dossier (crée un sous-dossier par archive par défaut)
python -m SudMedia.folder_compressor -d --input ./dossier_archives --output ./destination

# Décompresser directement sans créer de sous-dossier par archive
python -m SudMedia.folder_compressor -d --input ./dossier_archives --output ./destination --flat
```

### Renommer ses fichiers en masse

```bash
python -m SudMedia.image_renamer
```

1.  Indiquez le dossier contenant les médias.
2.  Choisissez votre format de renommage (ex: `YYYYMMDD_HHmmSS_#`).
3.  Vérifiez la prévisualisation et confirmez.

### Convertir ses images

```bash
# Unitairement
python -m SudMedia.image_converter photo.jpg

# Par dossier complet
python -m SudMedia.image_converter ./mes_images
```

1.  Passez le chemin du fichier ou dossier en argument.
2.  Choisissez le format cible via le menu interactif.
3.  Vérifiez le bilan final affiché dans le terminal.

### Redimensionner ses images

```bash
# Lancez le script
python -m SudMedia.image_resizer

# Ou passez un chemin en argument
python -m SudMedia.image_resizer ./vacances
```

1.  Indiquez le fichier ou dossier à traiter.
2.  Entrez les dimensions cibles (Largeur et Hauteur).
3.  Sélectionnez la méthode de redimensionnement (le mode "Remplissage" est idéal pour le portrait/paysage).

### Convertir un tableur Excel en PDF sur une page

```bash
python -m SudMedia.excel_to_pdf ./rapport.xlsx
python -m SudMedia.excel_to_pdf ./mes_tableurs -o ./pdf
```

Le script place chaque feuille du tableur sur une seule page PDF. Sous Windows,
il utilise Excel en priorité et LibreOffice en repli. Vous pouvez forcer un
moteur avec `--backend excel` ou `--backend libreoffice`, et indiquer le chemin
de LibreOffice avec `--soffice` si besoin.

### Utiliser le Master Tool (Tout-en-un)

```bash
# Pour un dossier complet
python -m SudMedia.image_master ./mon_dossier

# Pour un fichier unique (sauvegarde locale avec suffixe)
python -m SudMedia.image_master photo.jpg
```

1.  Lancez le script avec un chemin en argument (ou glissez-déposez).
2.  Cochez les étapes souhaitées (`📏`, `🔄`, `🗜️`).
3.  Configurez vos réglages et admirez le gain de place final.

### Synchroniser ses dépôts Git

```bash
python -m SudGit.sud_git_sync
```

1.  Lancez le script via votre terminal.
2.  Dans le menu Principal, allez dans la configuration (choix `3`) pour ajouter vos dossiers Git et régler le parallélisme.
3.  Revenez au menu principal et lancez la GitSync (choix `1`) pour tout mettre à jour en parallèle.

### Synchroniser deux dossiers

```bash
# Mode interactif
python -m SudGit.sud_folder_sync

# Lancement unique
python -m SudGit.sud_folder_sync "U:\\" "D:\\Sauvegarde_U" --once

# Mode live toutes les 30 secondes
python -m SudGit.sud_folder_sync "U:\\" "D:\\Sauvegarde_U" --live --interval 30

# Mode test sans copie
python -m SudGit.sud_folder_sync "U:\\" "D:\\Sauvegarde_U" --once --test

# Sens unique : gauche vers droite (le premier dossier fait référence)
python -m SudGit.sud_folder_sync "U:\\" "D:\\Sauvegarde_U" --once --direction left-to-right

# Sens unique : droite vers gauche (le second dossier fait référence)
python -m SudGit.sud_folder_sync "U:\\" "D:\\Sauvegarde_U" --once --direction right-to-left

# Mode live avec propagation des suppressions connues
python -m SudGit.sud_folder_sync "U:\\" "D:\\Sauvegarde_U" --live --interval 30 --delete

# Mode live compact sur une ligne, sans empiler les passages
python -m SudGit.sud_folder_sync "U:\\" "D:\\Sauvegarde_U" --live --interval 30 --compact
```

Le script compare les métadonnées des fichiers (`création`, `modification`,
`taille`) et copie la version la plus récente vers l'autre dossier. Les
suppressions ne sont propagées que si `--delete` est fourni. Cette option se
base sur un état local de la paire de dossiers : lancez d'abord une synchro
normale pour initialiser cet état, puis utilisez `--delete` pour que les
suppressions futures soient répercutées de l'autre côté. Testez avec
`--delete --test` avant de l'activer en réel. Sous Windows, la date de création
n'est pas toujours restaurable lors d'une copie ; la date de modification reste
donc le critère principal pour éviter les recopies en boucle. Le mode `--test`
(`--dry-run`) fait le scan complet et affiche les modifications prévues sans
écrire dans les dossiers. En mode live, `--compact` rafraîchit une seule ligne
de statut avec le nombre de passages, le dernier bilan, le cumul de la session
et le temps restant avant le prochain passage.

Le sens est réglable avec `--direction both` (bidirectionnel, défaut),
`left-to-right` ou `right-to-left`, en mode unique comme en live. Le menu
interactif propose également ce choix. En sens unique, la source fait référence :
elle remplace un fichier différent même si celui de destination est plus récent,
et `--prefer` est ignoré. Les fichiers présents uniquement en destination ne
remontent pas vers la source. Avec `--delete`, seules les suppressions connues
de la source sont propagées vers la destination ; un fichier supprimé uniquement
en destination est recopié depuis la source. La protection contre les
suppressions totales reste active.

Pour personnaliser les noms affichés, copiez
`SudGit/sud_folder_sync_config.example.json` vers
`SudGit/sud_folder_sync_config.json` (fichier optionnel, ignoré par Git) :

```json
{
  "left_label": "serveur",
  "right_label": "local"
}
```

Ce fichier est chargé automatiquement à côté du script, quel que soit le dossier
de lancement. Les libellés apparaissent dans les questions, les messages et les
bilans, sans renommer les dossiers sur disque. Sans configuration, les noms
restent « Gauche » et « Droite ». Un autre fichier peut être sélectionné avec
`--config chemin/ma_config.json` ; seul le chemin local par défaut est ignoré
automatiquement par Git.

### Rechercher les doublons

```bash
# Doublons exacts, avec confirmation avant quarantaine
python -m SudMedia.sud_duplicate ./mes_fichiers

# Ajoute la recherche d'images visuellement similaires
python -m SudMedia.sud_duplicate ./mes_photos --similar --threshold 6
```

Les groupes similaires sont uniquement signalés : ils ne sont jamais déplacés
automatiquement. Seuls les doublons exacts peuvent être mis en quarantaine.

### Contrôler l'intégrité d'un dossier

```bash
python -m SudSecurity.sud_integrity create ./archives
python -m SudSecurity.sud_integrity verify ./archives_Integrity_20260918_120000.json --root ./archives
```

Conservez idéalement le manifeste hors du dossier surveillé et sur un support
distinct.

### Extraire du texte avec Sud OCR

```bash
python -m SudMedia.sud_ocr ./scans -l fra+eng
python -m SudMedia.sud_ocr document.pdf -o ./texte_extrait
```

Sans Tesseract, l'outil peut encore extraire le texte déjà présent dans un PDF,
mais il ne peut pas reconnaître une image ou une page scannée.

### Optimiser un document DOCX

```bash
# Mode intelligent par défaut
python -m SudMedia.docx_optimizer ./document.docx

# Optimisation sans perte
python -m SudMedia.docx_optimizer ./document.docx --mode lossless

# Gain maximal, qualité JPEG 80
python -m SudMedia.docx_optimizer ./document.docx --mode aggressive --quality 80

# Traiter tous les DOCX d'un dossier
python -m SudMedia.docx_optimizer ./documents -o ./documents_optimises
```

Le mode intelligent conserve les images transparentes en PNG et ne passe un PNG opaque en JPEG que si l'image semble photographique et que le gain dépasse 10 % par défaut. Le mode agressif baisse ce seuil à 1 % et peut recomprimer les JPEG déjà présents.

### Créer un QR code

```bash
# Assistant interactif avec choix de personnalisation et dossier de sortie
python -m SudMedia.qr_code_generator

# Mode standard
python -m SudMedia.qr_code_generator "https://example.com" -o mon_qr.png

# Mode avancé avec couleurs, logo et correction maximale
python -m SudMedia.qr_code_generator "https://example.com" ^
  --preset advanced ^
  --error-correction H ^
  --fill-color "#102030" ^
  --back-color white ^
  --logo logo.png ^
  --rounded ^
  -o mon_qr.png
```

Pour garder le QR lisible, utilisez un contraste fort et `--error-correction H`
si vous ajoutez un logo ou des formes arrondies. Sans argument, l'outil demande
le niveau de personnalisation puis propose `QR_Codes` comme dossier de sortie
par défaut.

---

## 🎨 Crédits

Développé avec ❤️ pour simplifier la vie numérique.
