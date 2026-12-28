# 👩‍💻 Développer SudSuite

Pour utiliser les outils, voir le [README](README.md). Les règles de conception sont dans
[RULES.md](RULES.md).

SudSuite existe en deux versions, avec les mêmes menus et les mêmes 22 outils :

- **Rust**, dans `rust/` : `sudsuite.exe`, sa version fenêtre et un programme par catégorie, publiés dans les Releases ;
- **Python**, à la racine du dépôt.

## 🦀 Version Rust

Il faut [Rust](https://rustup.rs) et un compilateur C : Visual Studio Build Tools, ou WinLibs
(`winget install BrechtSanders.WinLibs.POSIX.UCRT`) avec la variante GNU de Rust.

```bash
cd rust
cargo run --release                                   # menu principal
cargo run --release --bin sudmedia                    # une seule catégorie
cargo run --release --bin sudsuite-fenetre            # version fenêtre
cargo run --release -- media weight "C:\Users\Moi"    # lance un outil
cargo build --release                                 # crée les .exe dans target/release/
```

| Dossier de `rust/src/` | Contenu |
|---|---|
| `lib.rs` | déclaration des outils et point d'entrée de chaque programme |
| `main.rs`, `bin/` | les programmes : `sudsuite`, `sudmedia`, `sudgit`, `sudsecurity`, `sudsuite-fenetre` |
| `core/` | code partagé : fichiers, menus, questions, progression, installation, parallélisme |
| `media/`, `git/`, `security/` | outils de chaque catégorie |
| `../assets/` | logo (`logo.svg`), icône et sa version simplifiée pour les petites tailles ; `sudsuite.ico` en est tiré et `build.rs` l'ajoute aux `.exe` |
| `window/` | version fenêtre : accueil, écran commun aux outils, « Alléger des images » |
| `../store/` | paquet Microsoft Store : manifeste, logos et script de construction |

Les tests d'ensemble sont dans `rust/tests/`.

### Affichage

Un outil n'écrit jamais directement avec `println!` :

| Pour | Utiliser |
|---|---|
| Un message ou un bilan | `say!` : ✅, ⚠️ et ❌ deviennent des couleurs, « Libellé : valeur » s'aligne |
| L'énoncé d'une question en mode ligne | `plain!`, sans effet dans un terminal |
| Une question | `Question` (`core/question.rs`) : texte, choix, oui ou non, avec contrôle de la réponse |
| Plusieurs questions à la suite | `steps`, pour qu'Échap revienne à la précédente. Il relance les questions : ne rien modifier sur le disque à l'intérieur |
| Demander un fichier ou un dossier | `Question::place`, pour que la fenêtre propose le bon sélecteur |
| Proposer un dossier de sortie | `output::folder("Nom du sous-dossier")`, vide hors de la fenêtre ou si l'utilisateur préfère à côté des originaux |
| Lancer un autre programme | `process::command`, qui évite une console noire derrière la fenêtre ; `process::follow` suit sa sortie |

Dès que l'entrée ou la sortie est redirigée (script, tests), l'affichage repasse en texte simple,
ligne par ligne.

La fenêtre fait tourner les mêmes outils, sans code propre à chacun : l'outil s'exécute dans un
thread et `core/stage.rs` transmet ses messages, sa progression et ses questions. Un nouvel outil y
apparaît donc tout seul ; ajoutez-lui des synonymes dans `window/search.rs` pour la recherche de
l'accueil. Un outil d'au moins deux réglages reçoit aussi des préréglages (`window/presets.rs`,
enregistrés dans `presets.json`) ; marquez `.personal()` un champ secret ou propre à chaque usage, pour
qu'il n'y soit jamais écrit. Pour que **Arrêter** agisse pendant une longue boucle, appelez
`interrupt::checkpoint()` là où rien n'est à moitié fait. Les couleurs viennent de
`theme::colors()`, jamais d'une valeur écrite dans un écran : chacune existe en clair et en sombre
(`window/theme.rs`). Seul « Alléger des images » a son propre
écran.

## 🐍 Version Python

```bash
pip install -r requirements.txt    # toutes les dépendances
pip install -e ".[all,dev]"        # ou : installation modifiable, avec pytest et ruff
```

On peut aussi n'installer que `.[media]`, `.[security]` ou `.[banner]` (bandeaux ASCII).

| Package | Outils |
|---|---|
| `SudMedia` | `compressor`, `sorting`, `rename`, `convert`, `resize`, `master`, `cutout`, `pdf2img`, `excel2pdf`, `archive`, `weight`, `duplicate`, `ocr`, `docx`, `qr`, `video`, `transcode`, `sound` |
| `SudGit` | `git`, `folder` |
| `SudSecurity` | `vault`, `integrity` |
| `SudCore` | code partagé : fichiers, console, lanceur, écritures atomiques |

Chaque package a son menu (`python -m SudMedia`) et chaque outil se lance seul
(`python -m SudMedia.image_compressor`). Un nouvel outil se déclare dans `TOOLS`, dans le
`launcher.py` de son package.

Les moteurs de SudMedia sont rangés par thème dans `SudMedia/utils/` :

| Dossier | Contenu |
|---|---|
| `filesystem/` | parcours filtré, collecte de fichiers, chemins sûrs, quarantaine |
| `hashing/` | empreintes de fichiers et empreintes visuelles |
| `image/` | formats, date de prise de vue, redimensionnement, sauvegarde, nombre d'images traitées à la fois |
| `cutout/` | détourage, par le modèle ISNet et ONNX Runtime |
| `progress/` | barre de progression |
| `metrics/` | tailles, risque de perte de qualité, bilans |
| `folder_archive/` | compression, extraction et contrôle des archives |
| `duplicate/` | recherche de doublons |
| `ocr/` | extraction de texte |
| `office/` | Excel vers PDF, optimisation DOCX |
| `video/` | vidéos et sons, par FFmpeg |

Les images sont traitées par lots de 8 au plus. Ce nombre baisse selon le processeur et la taille
de la plus grande image, pour limiter la mémoire utilisée.

## Différences entre les deux versions

| Outil | Programme Rust | Version Python |
|---|---|---|
| `media archive` | moteur intégré | peut utiliser 7-Zip et XZ (`--engine`, `--sevenzip`, `--xz`, `--diagnostic`) |
| `media cutout` | calcul par RTen, intégré au programme | calcul par ONNX Runtime |
| `media weight` | ignore aussi les jonctions Windows, pour ne rien compter deux fois | ignore les liens symboliques |
| `media sorting` | le nettoyage complet refuse la racine d'un disque, un lien, ou un dossier contenant le dossier personnel ou SudSuite | sans ces refus |
| `media docx` | refuse un document signé | |
| `security vault` | s'arrête si un dossier déjà synchronisé est vide ou introuvable ; garde les deux versions en cas de conflit | sans ces protections |
| Réglages | `~/.sudsuite/`, ou ceux du dépôt si le programme s'y trouve | dans le dépôt (`SudGit/`, `SudMedia/configs/`) |

Les fichiers `.sud` (format v1) sont chiffrés par blocs de 4 Mo, avec détection des fichiers
tronqués, réordonnés ou altérés. Les anciens fichiers, chiffrés en un seul bloc, ne sont plus
lus : déchiffrez-les avec une version antérieure.

## ✅ Tests

Les essais réels des outils vidéo sont ignorés si FFmpeg n'est pas dans le `PATH`, comme sur GitHub. De même,
les essais réels du détourage sont ignorés tant que le modèle n'a pas été téléchargé dans
`~/.sudsuite/models` : lancez l'outil une fois pour l'obtenir.

```bash
python -m ruff check .
python -m pytest -q

cd rust
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

GitHub lance ces commandes à chaque envoi sur `main` et sur chaque pull request
([tests.yml](.github/workflows/tests.yml)).

## 📦 Publier une version

Mettez d'abord à jour `version` dans `rust/Cargo.toml` : `sudsuite update` compare ce numéro à celui
du tag, et la publication échoue s'ils diffèrent. Envoyer un tag suffit ensuite : GitHub teste, compile et publie les cinq programmes dans les Releases, en une
quinzaine de minutes ([release.yml](.github/workflows/release.yml)).

```bash
git tag v1.2.3
git push origin v1.2.3
```

Pour un essai sans publier : onglet **Actions** > **Programme Windows** > **Run workflow**. Les
fichiers sont ensuite en bas de la page de l'exécution, sous « Artifacts ».

## 🏪 Microsoft Store

Le Store signe lui-même les paquets MSIX, gratuitement : c'est la version qui passe le Contrôle
intelligent des applications. Le même workflow prépare ce paquet, l'installe et essaie la commande
`sudsuite`, puis le propose sous « Artifacts ». Rien n'est envoyé au Store, et le paquet n'est pas
joint aux Releases : non signé, il ne s'installerait pas.

**Une seule fois**

1.  Créez un compte développeur gratuit de particulier sur
    [storedeveloper.microsoft.com](https://storedeveloper.microsoft.com).
2.  Dans Partner Center, créez une application **MSIX** et réservez son nom.
3.  Copiez les valeurs de la page **Identité du produit** dans les variables du dépôt GitHub
    (**Settings** > **Secrets and variables** > **Actions** > **Variables**) :

    | Variable | Valeur de Partner Center |
    |---|---|
    | `STORE_NAME` | `Package/Identity/Name` |
    | `STORE_PUBLISHER` | `Package/Identity/Publisher`, avec `CN=` |
    | `STORE_PUBLISHER_NAME` | `Package/Properties/PublisherDisplayName` |
    | `STORE_DISPLAY_NAME` | nom réservé, s'il n'est pas « SudSuite » |

Sans ces variables, le paquet ne sert qu'aux essais et Partner Center le refuse.

À la première demande, justifiez `runFullTrust` (programme de bureau classique qui lit et écrit les
fichiers choisis par l'utilisateur) et donnez comme politique de confidentialité l'adresse de
[CONFIDENTIALITE.md](CONFIDENTIALITE.md) sur `main`, à tenir à jour si une fonction utilise Internet.

**À chaque version** : ouvrez l'exécution de « Programme Windows ». Son résumé donne le lien du
`.msix` et les étapes pour le déposer dans Partner Center. L'envoi automatique demanderait un annuaire
Microsoft Entra, que Partner Center a refusé à notre compte de particulier (décembre 2026).

**Différences avec le programme de GitHub** (`core/store.rs`) : l'installation, la mise à jour et la
désinstallation intégrées sont désactivées, car Windows s'en charge. Les réglages et la clé restent dans
`~/.sudsuite`, communs aux deux versions, et ne sont pas effacés à la désinstallation. N'écrivez rien
dans `AppData` : Windows y isole les applications du Store, et l'effacerait avec elles.

Pour construire le paquet sur son PC, avec le SDK Windows :

```powershell
cargo build --release
.\store\build-msix.ps1      # crée target\store\SudSuite-<version>-x64.msix
```
