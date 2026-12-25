//! Sud Sorting : range les médias dans `Destination/Année/Mois`.

mod date;
mod moves;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use clap::Parser;
use serde_json::{json, Value};

use crate::core::console::{parse_args, print_banner};
use crate::core::files::{atomic_write_json, clean_input_path, expand_user, resolve};
use crate::core::launcher::data_folder;
use crate::core::output;
use crate::core::question::{steps, Question};
use crate::core::stage::Place;
use date::{detect_format, Mode, NameFormat};
use moves::{count, media_files, Content};

#[derive(Parser)]
#[command(about = "Trie les images et vidéos par année et par mois.")]
struct Cli {}

/// Réglages enregistrés, au même format que la version Python.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Config {
    source: PathBuf,
    destination: PathBuf,
    mode: Mode,
    format: Option<NameFormat>,
}

impl Config {
    fn parse(data: &[u8]) -> Option<Config> {
        let value: Value = serde_json::from_slice(data).ok()?;
        let text = |key| value.get(key).and_then(Value::as_str);
        // Un chemin relatif dépend du dossier courant : le rendre absolu
        // montre à l'utilisateur quel dossier sera vraiment modifié.
        let folder = |key| {
            let path = text(key).filter(|path| !path.is_empty())?;
            std::path::absolute(path).ok()
        };
        let mode = text("mode_tri")?;
        Some(Config {
            source: folder("source")?,
            destination: folder("destination")?,
            mode: Mode::ALL.into_iter().find(|known| known.name() == mode)?,
            format: match value.get("format_nom") {
                None | Some(Value::Null) => None,
                Some(name) => Some(
                    NameFormat::ALL
                        .into_iter()
                        .find(|known| *name == known.name())?,
                ),
            },
        })
    }

    fn save(&self) -> io::Result<()> {
        atomic_write_json(
            &config_file(),
            &json!({
                "source": self.source.to_string_lossy(),
                "destination": self.destination.to_string_lossy(),
                "mode_tri": self.mode.name(),
                "format_nom": self.format.map(NameFormat::name),
            }),
        )
    }
}

fn config_file() -> PathBuf {
    data_folder("SudMedia")
        .join("configs")
        .join("image_sorting_config.json")
}

fn load_config() -> io::Result<Option<Config>> {
    let data = match fs::read(config_file()) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        data => data?,
    };
    let config = Config::parse(&data);
    if config.is_none() {
        say!("⚠️  Fichier de configuration invalide. Création d'une nouvelle configuration.");
    }
    Ok(config)
}

fn ask_name_format(source: &Path, files: &[PathBuf]) -> io::Result<NameFormat> {
    let names: Vec<_> = files
        .iter()
        .filter_map(|path| path.file_name())
        .map(|name| name.to_string_lossy())
        .collect();
    match detect_format(names.iter().map(|name| &**name)) {
        Some(format) => {
            say!(
                "\n🔍 Analyse des noms de fichiers dans '{}'...",
                source.display()
            );
            say!("Format de date détecté : {}", format.name());
            let answer = Question::new("Est-ce correct ?")
                .yes_no("Est-ce correct ? (o/n) : ")?
                .to_lowercase();
            if matches!(answer.as_str(), "o" | "oui") {
                return Ok(format);
            }
        }
        None => say!("\nℹ️  Aucune date reconnue dans les noms de fichiers."),
    }
    plain!("\nVeuillez choisir le format de date utilisé dans vos noms de fichiers :");
    plain!("1) AAAAMMDD (ex: 20231231)");
    plain!("2) DDMMAAAA (ex: 31122023)");
    plain!("3) MMDDAAAA (ex: 12312023)");
    Question::new("Format des noms").pick(
        "Votre choix (1, 2 ou 3) : ",
        &[
            (NameFormat::ALL[0], "AAAAMMJJ", "20231231"),
            (NameFormat::ALL[1], "JJMMAAAA", "31122023"),
            (NameFormat::ALL[2], "MMJJAAAA", "12312023"),
        ],
    )
}

fn ask_folder(title: &str, label: &str, default: &str) -> io::Result<PathBuf> {
    let shown = std::path::absolute(default)?.display().to_string();
    let answer = Question::new(title)
        .hint("Glissez un dossier ici, ou laissez vide pour garder le dossier proposé.")
        .default(&shown)
        .place(Place::Folder)
        .text(&format!(
            "Dossier {label} (laisser vide pour '{default}') : "
        ))?;
    let answer = clean_input_path(&answer);
    let folder = if answer.is_empty() { default } else { &answer };
    std::path::absolute(expand_user(folder))
}

fn configure() -> io::Result<Config> {
    plain!("\n--- Configuration du tri des médias ---");
    let config = steps(|| {
        let folder = |task, name: &str| {
            output::folder(task).map_or_else(|| name.into(), |folder| folder.display().to_string())
        };
        let source = folder("Photos à trier", "Source_photo");
        let source = ask_folder("Photos à trier", "source", &source)?;
        let destination = folder("Photos triées", "Destination_photo");
        let destination = ask_folder("Ranger dans", "de destination", &destination)?;
        plain!("\nComment souhaitez-vous extraire la date des fichiers ?");
        plain!(
            "1) Par la date de prise de vue (recommandé), sinon celle du nom ou de modification"
        );
        plain!("2) Par la date de modification du fichier");
        plain!("3) Par la date de création du fichier");
        plain!(
        "4) Par le nom du fichier (idéal pour les photos de téléphone, ex: IMG_20230101_120000.jpg)"
    );
        let mode = Question::new("Date utilisée").pick(
            "Votre choix (1, 2, 3 ou 4) : ",
            &[
                (
                    Mode::Taken,
                    "Prise de vue",
                    "Recommandé. À défaut, date du nom puis de modification.",
                ),
                (
                    Mode::Modified,
                    "Modification",
                    "Change parfois après une copie ou un téléchargement.",
                ),
                (Mode::Created, "Création", "Date de création du fichier."),
                (
                    Mode::Name,
                    "Nom du fichier",
                    "Photos de téléphone, comme IMG_20230101_120000.",
                ),
            ],
        )?;
        Ok(Config {
            source,
            destination,
            mode,
            format: None,
        })
    })?;
    config.save()?;
    say!("Configuration sauvegardée dans {}", config_file().display());
    Ok(config)
}

/// Demande le format des noms s'il manque et qu'il y a des fichiers à analyser.
fn complete(config: &mut Config) -> io::Result<()> {
    if config.mode != Mode::Name || config.format.is_some() {
        return Ok(());
    }
    let files = media_files(&config.source);
    if files.is_empty() {
        say!("\nℹ️  Aucun média dans la source. Le format sera demandé lors du premier tri.");
        return Ok(());
    }
    config.format = Some(ask_name_format(&config.source, &files)?);
    config.save()
}

/// Refuse un dossier dont la suppression emporterait bien plus que des photos.
fn check_deletable(folder: &Path) -> io::Result<()> {
    let real = resolve(folder)?;
    let protected = [resolve(&expand_user("~"))?, resolve(&config_file())?];
    let is_link = folder.symlink_metadata()?.file_type().is_symlink();
    if is_link || real.parent().is_none() || protected.iter().any(|path| path.starts_with(&real)) {
        return Err(io::Error::other(format!(
            "Suppression refusée : '{}' est un lien, la racine d'un disque, ou contient votre \
             dossier personnel ou SudSuite. Rien n'a été supprimé.",
            folder.display()
        )));
    }
    Ok(())
}

/// Supprime définitivement la source, la destination et la configuration.
fn full_cleaning(config: &Config) -> io::Result<u8> {
    let folders: Vec<&PathBuf> = [&config.source, &config.destination]
        .into_iter()
        .filter(|folder| folder.is_dir())
        .collect();
    let mut content = Content::default();
    for folder in &folders {
        check_deletable(folder)?;
        count(folder, &mut content);
    }
    let line = "!".repeat(50);
    say!("\n{line}\nATTENTION : CETTE ACTION EST IRRÉVERSIBLE\n{line}");
    say!("\nCette opération va supprimer :");
    say!(
        "  - Le fichier de configuration : {}",
        config_file().display()
    );
    say!("  - Dossier source      : '{}'", config.source.display());
    say!(
        "  - Dossier destination : '{}'",
        config.destination.display()
    );
    say!("\nBILAN DE SUPPRESSION :");
    say!(
        "  - {} fichiers seront SUPPRIMÉS DÉFINITIVEMENT.",
        content.files
    );
    if content.others > 0 {
        say!(
            "    ⚠️  dont {} qui ne sont ni des photos ni des vidéos.",
            content.others
        );
    }
    say!(
        "  - {} dossiers seront SUPPRIMÉS DÉFINITIVEMENT.",
        content.folders
    );
    let answer = Question::new("Tout supprimer")
        .hint("Définitif, sans corbeille. Écrivez OUI en majuscules pour confirmer.")
        .default("non")
        .text(
            "\nÊtes-vous ABSOLUMENT sûr de vouloir tout supprimer ? (écrire 'OUI' en majuscules) : ",
        )?;
    if answer != "OUI" {
        say!("\nOpération annulée. Rien n'a été supprimé.");
        return Ok(0);
    }
    let mut failed = false;
    for folder in folders {
        match fs::remove_dir_all(folder) {
            Ok(()) => say!("Suppression de : {} [OK]", folder.display()),
            Err(error) => {
                failed = true;
                say!("❌ Impossible de supprimer {} : {error}", folder.display());
            }
        }
    }
    if failed {
        say!("\n⚠️  Nettoyage incomplet. La configuration est conservée pour réessayer.");
        return Ok(1);
    }
    fs::remove_file(config_file())?;
    say!("\n✅ Nettoyage terminé. Tout a été réinitialisé.");
    Ok(0)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Sort,
    /// Remettre tout dans le dossier de départ.
    Restore,
    /// Supprimer les deux dossiers, après confirmation.
    Clean,
}

/// Tri réglé dans la fenêtre ; `mode` et `format` sont des rangs dans `ALL`.
#[derive(Clone)]
pub struct Setup {
    pub source: PathBuf,
    pub destination: PathBuf,
    pub mode: usize,
    pub format: Option<usize>,
}

impl Setup {
    /// Derniers réglages enregistrés.
    pub fn saved() -> Option<Setup> {
        let config = Config::parse(&fs::read(config_file()).ok()?)?;
        Some(Setup {
            source: config.source,
            destination: config.destination,
            mode: Mode::ALL.iter().position(|mode| *mode == config.mode)?,
            format: NameFormat::ALL
                .iter()
                .position(|format| Some(*format) == config.format),
        })
    }

    pub fn run(&self, order: Order) -> io::Result<u8> {
        let mut config = Config {
            source: self.source.clone(),
            destination: self.destination.clone(),
            mode: Mode::ALL[self.mode],
            format: self.format.map(|index| NameFormat::ALL[index]),
        };
        config.save()?;
        match order {
            Order::Restore => return moves::restore(&config),
            Order::Clean => return full_cleaning(&config),
            Order::Sort => {}
        }
        if config.mode == Mode::Name && config.format.is_none() {
            let files = media_files(&config.source);
            let names: Vec<_> = files.iter().filter_map(|path| path.file_name()).collect();
            let names: Vec<_> = names.iter().map(|name| name.to_string_lossy()).collect();
            let format = detect_format(names.iter().map(|name| &**name)).ok_or_else(|| {
                io::Error::other(
                    "Aucune date reconnue dans les noms de fichiers. Choisissez leur format, ou \
                     une autre date.",
                )
            })?;
            config.format = Some(format);
        }
        moves::sort(&config)
    }
}

#[derive(Clone, Copy)]
enum Action {
    Sort,
    Configure,
    Restore,
    Clean,
}

pub fn run(arguments: &[String]) -> io::Result<u8> {
    print_banner("SudSorting");
    if let Err(code) = parse_args::<Cli>("sorting", arguments) {
        return Ok(code);
    }
    let mut config = match load_config()? {
        Some(config) => {
            say!("\nUne configuration existante a été trouvée :");
            say!("  - Dossier source      : {}", config.source.display());
            say!("  - Dossier destination : {}", config.destination.display());
            say!("  - Mode de tri         : {}", config.mode.name());
            if config.mode == Mode::Name {
                let format = config.format.map_or("à définir", NameFormat::name);
                say!("  - Format de nom       : {format}");
            }
            plain!("\nQue voulez-vous faire ?");
            plain!("1) Utiliser la configuration présente");
            plain!("2) Recommencer la configuration");
            plain!("3) Tri inverse (déplacer Destination -> Source)");
            plain!("4) Nettoyage complet (TOUT SUPPRIMER : photos + configuration)");
            let actions = [
                (Action::Sort, "Trier", "Avec ces réglages."),
                (Action::Configure, "Changer les réglages", ""),
                (
                    Action::Restore,
                    "Tri inverse",
                    "Remet les fichiers dans le dossier source.",
                ),
                (
                    Action::Clean,
                    "Tout supprimer",
                    "Photos et réglages, définitivement.",
                ),
            ];
            match Question::new("Action").pick("Votre choix (1, 2, 3 ou 4) : ", &actions)? {
                Action::Sort => config,
                Action::Configure => configure()?,
                Action::Restore => return moves::restore(&config),
                Action::Clean => return full_cleaning(&config),
            }
        }
        None => {
            say!("\nCréation d'une nouvelle configuration.");
            configure()?
        }
    };
    complete(&mut config)?;
    say!("\n--- Lancement du tri ---");
    moves::sort(&config)
}

#[cfg(test)]
mod tests {
    use std::env;

    use super::*;

    #[test]
    fn configuration_lue_ou_refusee() {
        let config = Config::parse(
            r#"{"source": "Photos été", "destination": "tri", "mode_tri": "nom", "format_nom": "DDMMAAAA"}"#.as_bytes(),
        )
        .unwrap();
        assert_eq!(
            config.source,
            env::current_dir().unwrap().join("Photos été")
        );
        assert_eq!(
            (config.mode, config.format),
            (Mode::Name, Some(NameFormat::DayMonthYear))
        );
        for invalid in [
            "{",
            "[]",
            r#"{"source": "a", "destination": "b"}"#,
            r#"{"source": "", "destination": "b", "mode_tri": "nom"}"#,
            r#"{"source": "a", "destination": "b", "mode_tri": "x"}"#,
            r#"{"source": "a", "destination": "b", "mode_tri": "nom", "format_nom": "x"}"#,
        ] {
            assert_eq!(Config::parse(invalid.as_bytes()), None, "{invalid}");
        }
    }

    #[test]
    fn dossiers_trop_larges_jamais_supprimables() {
        let home = resolve(&expand_user("~")).unwrap();
        for folder in home.ancestors() {
            assert!(check_deletable(folder).is_err(), "{}", folder.display());
        }
        let folder = env::temp_dir().join(format!("sudsuite_sup_{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        assert!(check_deletable(&folder).is_ok());
        fs::remove_dir_all(folder).unwrap();
    }
}
