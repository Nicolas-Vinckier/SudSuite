//! Sud Sorting : range les médias dans `Destination/Année/Mois`.

mod date;
mod moves;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use clap::Parser;
use serde_json::{json, Value};

use crate::core::console::{ask, ask_choice, parse_args, print_banner};
use crate::core::files::{atomic_write_json, clean_input_path, expand_user, resolve};
use crate::core::launcher::data_folder;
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
        println!("⚠️  Fichier de configuration invalide. Création d'une nouvelle configuration.");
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
            println!(
                "\n🔍 Analyse des noms de fichiers dans '{}'...",
                source.display()
            );
            println!("Format de date détecté : {}", format.name());
            let answer = ask("Est-ce correct ? (o/n) : ")?.to_lowercase();
            if matches!(answer.as_str(), "o" | "oui") {
                return Ok(format);
            }
        }
        None => println!("\nℹ️  Aucune date reconnue dans les noms de fichiers."),
    }
    println!("\nVeuillez choisir le format de date utilisé dans vos noms de fichiers :");
    println!("1) AAAAMMDD (ex: 20231231)");
    println!("2) DDMMAAAA (ex: 31122023)");
    println!("3) MMDDAAAA (ex: 12312023)");
    ask_choice("Votre choix (1, 2 ou 3) : ", &NameFormat::ALL)
}

fn ask_folder(label: &str, default: &str) -> io::Result<PathBuf> {
    let answer = ask(&format!(
        "Dossier {label} (laisser vide pour '{default}') : "
    ))?;
    let answer = clean_input_path(&answer);
    let folder = if answer.is_empty() { default } else { &answer };
    std::path::absolute(expand_user(folder))
}

fn configure() -> io::Result<Config> {
    println!("\n--- Configuration du tri des médias ---");
    let source = ask_folder("source", "Source_photo")?;
    let destination = ask_folder("de destination", "Destination_photo")?;
    println!("\nComment souhaitez-vous extraire la date des fichiers ?");
    println!("1) Par la date de modification du fichier (recommandé pour les transferts simples)");
    println!("2) Par la date de création du fichier");
    println!(
        "3) Par le nom du fichier (idéal pour les photos de téléphone, ex: IMG_20230101_120000.jpg)"
    );
    let mode = ask_choice("Votre choix (1, 2 ou 3) : ", &Mode::ALL)?;
    let config = Config {
        source,
        destination,
        mode,
        format: None,
    };
    config.save()?;
    println!("Configuration sauvegardée dans {}", config_file().display());
    Ok(config)
}

/// Demande le format des noms s'il manque et qu'il y a des fichiers à analyser.
fn complete(config: &mut Config) -> io::Result<()> {
    if config.mode != Mode::Name || config.format.is_some() {
        return Ok(());
    }
    let files = media_files(&config.source);
    if files.is_empty() {
        println!("\nℹ️  Aucun média dans la source. Le format sera demandé lors du premier tri.");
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
    println!("\n{line}\nATTENTION : CETTE ACTION EST IRRÉVERSIBLE\n{line}");
    println!("\nCette opération va supprimer :");
    println!(
        "  - Le fichier de configuration : {}",
        config_file().display()
    );
    println!("  - Dossier source      : '{}'", config.source.display());
    println!(
        "  - Dossier destination : '{}'",
        config.destination.display()
    );
    println!("\nBILAN DE SUPPRESSION :");
    println!(
        "  - {} fichiers seront SUPPRIMÉS DÉFINITIVEMENT.",
        content.files
    );
    if content.others > 0 {
        println!(
            "    ⚠️  dont {} qui ne sont ni des photos ni des vidéos.",
            content.others
        );
    }
    println!(
        "  - {} dossiers seront SUPPRIMÉS DÉFINITIVEMENT.",
        content.folders
    );
    let answer = ask(
        "\nÊtes-vous ABSOLUMENT sûr de vouloir tout supprimer ? (écrire 'OUI' en majuscules) : ",
    )?;
    if answer != "OUI" {
        println!("\nOpération annulée. Rien n'a été supprimé.");
        return Ok(0);
    }
    let mut failed = false;
    for folder in folders {
        match fs::remove_dir_all(folder) {
            Ok(()) => println!("Suppression de : {} [OK]", folder.display()),
            Err(error) => {
                failed = true;
                println!("❌ Impossible de supprimer {} : {error}", folder.display());
            }
        }
    }
    if failed {
        println!("\n⚠️  Nettoyage incomplet. La configuration est conservée pour réessayer.");
        return Ok(1);
    }
    fs::remove_file(config_file())?;
    println!("\n✅ Nettoyage terminé. Tout a été réinitialisé.");
    Ok(0)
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
            println!("\nUne configuration existante a été trouvée :");
            println!("  - Dossier source      : {}", config.source.display());
            println!("  - Dossier destination : {}", config.destination.display());
            println!("  - Mode de tri         : {}", config.mode.name());
            if config.mode == Mode::Name {
                let format = config.format.map_or("à définir", NameFormat::name);
                println!("  - Format de nom       : {format}");
            }
            println!("\nQue voulez-vous faire ?");
            println!("1) Utiliser la configuration présente");
            println!("2) Recommencer la configuration");
            println!("3) Tri inverse (déplacer Destination -> Source)");
            println!("4) Nettoyage complet (TOUT SUPPRIMER : photos + configuration)");
            let actions = [
                Action::Sort,
                Action::Configure,
                Action::Restore,
                Action::Clean,
            ];
            match ask_choice("Votre choix (1, 2, 3 ou 4) : ", &actions)? {
                Action::Sort => config,
                Action::Configure => configure()?,
                Action::Restore => return moves::restore(&config),
                Action::Clean => return full_cleaning(&config),
            }
        }
        None => {
            println!("\nCréation d'une nouvelle configuration.");
            configure()?
        }
    };
    complete(&mut config)?;
    println!("\n--- Lancement du tri ---");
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
