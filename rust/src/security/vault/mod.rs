//! Sud Vault Sync : chiffre des fichiers avant de les envoyer dans le cloud.

mod crypto;
mod sync;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use clap::Parser;
use fernet::Fernet;

use crate::core::console::{parse_args, print_banner};
use crate::core::files::{clean_input_path, expand_user, paths_overlap};
use crate::core::format::format_size;
use crate::core::interrupt;
use crate::core::parallel;
use crate::core::question::{is_cancel, required, steps, Question};
use crate::core::stage::Place;
use crate::core::style::set_rows;
use crypto::{create_key, decrypt_file, encrypt_file, key_path, load_key};
use sync::{clear_path, encrypted_path, scan, Event, Kind, State, Sync, EXTENSION};

const WORKERS: usize = 4;
const POLL: Duration = Duration::from_secs(3);

#[derive(Parser)]
#[command(about = "Chiffre un dossier et le synchronise avec un dossier du cloud.")]
struct Cli {}

/// Charge la clé ou propose d'en créer une ; `None` si l'utilisateur refuse.
fn manage_key() -> io::Result<Option<Fernet>> {
    let path = key_path();
    if let Some(key) = load_key(&path)? {
        say!("✅ Clé de chiffrement chargée ({}).", path.display());
        return Ok(Some(key));
    }
    say!("⚠️ Clé de chiffrement introuvable : {}", path.display());
    let answer = Question::new("Créer une clé")
        .hint("Sans elle, les fichiers chiffrés sont illisibles : gardez-en une copie.")
        .default("n")
        .yes_no("Voulez-vous générer une nouvelle clé ? (O/N) : ")?
        .to_lowercase();
    if !matches!(answer.as_str(), "o" | "oui") {
        say!("❌ Opération annulée, aucune clé disponible.");
        return Ok(None);
    }
    let key = create_key(&path)?;
    say!(
        "✅ Nouvelle clé générée et sauvegardée : {}",
        path.display()
    );
    say!("🚨 ATTENTION : copiez MANUELLEMENT ce fichier sur l'autre PC");
    say!("   pour pouvoir déchiffrer vos fichiers. Ne le perdez pas, ne le partagez pas !");
    Ok(Some(key))
}

fn ask_folder(title: &str, label: &str) -> io::Result<PathBuf> {
    loop {
        let answer = Question::new(title)
            .hint("Glissez ici le dossier, ou tapez son chemin.")
            .place(Place::Folder)
            .check(&required)
            .text(&format!("Entrez le chemin du dossier {label} : "))?;
        let answer = clean_input_path(&answer);
        if !answer.is_empty() {
            return std::path::absolute(expand_user(&answer));
        }
    }
}

fn check_folders(local: &Path, cloud: &Path) -> io::Result<()> {
    if paths_overlap(local, cloud)? {
        return Err(io::Error::other(
            "Les deux dossiers doivent être distincts et ne pas être imbriqués.",
        ));
    }
    Ok(())
}

/// Copie complète d'un dossier, chiffrée ou déchiffrée selon `kind`.
fn copy_folder(key: &Fernet, source: &Path, target: &Path, kind: Kind) -> io::Result<()> {
    check_folders(source, target)?;
    if !source.is_dir() {
        let label = if kind == Kind::Clear {
            "local"
        } else {
            "distant"
        };
        return Err(io::Error::other(format!("Dossier {label} introuvable.")));
    }
    let files: Vec<String> = scan(source, kind)?.into_keys().collect();
    fs::create_dir_all(target)?;
    let (symbol, operation, label) = match kind {
        Kind::Clear => ("🔒", "Chiffrement", "Taille totale traitée"),
        Kind::Encrypted => ("🔓", "Déchiffrement", "Taille totale restaurée"),
    };
    say!("\n🚀 Début du {}...", operation.to_lowercase());
    let started = Instant::now();
    let _guard = interrupt::guard();
    let sizes = parallel::map(&files, WORKERS, |path| {
        if interrupt::requested() {
            return None;
        }
        let result = match kind {
            Kind::Clear => encrypt_file(
                key,
                &clear_path(source, path),
                &encrypted_path(target, path),
            ),
            Kind::Encrypted => decrypt_file(
                key,
                &encrypted_path(source, path),
                &clear_path(target, path),
            ),
        };
        let suffix = if kind == Kind::Clear { "" } else { EXTENSION };
        match result {
            Ok(size) => {
                say!("{symbol} {operation} : {path}{suffix}");
                Some(size)
            }
            Err(error) => {
                say!("❌ {path}{suffix} : {error}");
                None
            }
        }
    });
    let done: Vec<u64> = sizes.into_iter().flatten().collect();
    let failed = files.len() - done.len();
    let seconds = started.elapsed().as_secs_f64();
    if interrupt::requested() {
        say!("\n👋 Arrêt demandé après {seconds:.2}s.");
    } else {
        say!("\n✅ Terminé en {seconds:.2}s !");
    }
    say!("📄 Fichiers traités : {}", done.len());
    if failed > 0 {
        say!("⚠️ Fichiers non traités : {failed}");
    }
    say!("📦 {label} : {}\n", format_size(done.iter().sum()));
    Ok(())
}

fn report(path: &str, event: Result<Event, &io::Error>) {
    match event {
        Ok(Event::AddEncrypted) => say!("🔒 [Local -> Cloud] Ajout chiffré : {path}"),
        Ok(Event::AddDecrypted) => say!("🔓 [Cloud -> Local] Ajout déchiffré : {path}"),
        Ok(Event::UpdateEncrypted) => say!("🔄 [Local -> Cloud] Maj chiffrée : {path}"),
        Ok(Event::UpdateDecrypted) => say!("🔄 [Cloud -> Local] Maj déchiffrée : {path}"),
        Ok(Event::DeleteLocal) => say!("🗑️ [Cloud -> Local] Suppression : {path}"),
        Ok(Event::DeleteCloud) => say!("🗑️ [Local -> Cloud] Suppression : {path}{EXTENSION}"),
        Ok(Event::Conflict) => say!(
            "⚠️ Modifié des deux côtés, version du cloud gardée sous « (conflit cloud) » : {path}"
        ),
        Err(error) => say!("⚠️ Erreur de synchronisation sur '{path}' : {error}"),
    }
}

fn synchronize(key: &Fernet, local: &Path, cloud: &Path) -> io::Result<()> {
    check_folders(local, cloud)?;
    let mut state = State::load(local);
    for folder in [local, cloud] {
        if !folder.is_dir() {
            // Recréer un dossier déjà synchronisé ferait croire que tout y a été supprimé.
            if !state.is_empty() {
                return Err(io::Error::other(format!(
                    "Dossier introuvable, vérifiez la connexion du disque ou du cloud : {}",
                    folder.display()
                )));
            }
            fs::create_dir_all(folder)?;
        }
    }
    say!("\n🛡️ Démarrage de la surveillance... (Appuyez sur Ctrl+C pour arrêter)");
    let _guard = interrupt::guard();
    let sync = Sync { key, local, cloud };
    while !interrupt::requested() {
        let changed = sync.step(&mut state, &mut report);
        if !matches!(changed, Ok(false)) && local.is_dir() {
            state.save(local)?;
        }
        changed?;
        interrupt::sleep(POLL);
    }
    say!("\n\n⏹️ Arrêt de la synchronisation continue demandé par l'utilisateur.");
    say!("✅ État sauvegardé. À bientôt !");
    Ok(())
}

fn run_choice(key: &Fernet, choice: &str) -> io::Result<()> {
    match choice {
        "1" => {
            plain!("\n--- 🔒 Mode Chiffrement (Local -> Cloud) ---");
            let (local, cloud) = steps(|| {
                let local = ask_folder("Fichiers clairs", "local (fichiers clairs)")?;
                Ok((local, ask_folder("Dossier du cloud", "distant (Cloud)")?))
            })?;
            copy_folder(key, &local, &cloud, Kind::Clear)
        }
        "2" => {
            plain!("\n--- 🔓 Mode Déchiffrement (Cloud -> Local) ---");
            let (cloud, local) = steps(|| {
                let cloud = ask_folder("Dossier du cloud", "distant (Cloud)")?;
                let label = "local (où recréer les fichiers clairs)";
                Ok((cloud, ask_folder("Fichiers clairs", label)?))
            })?;
            copy_folder(key, &cloud, &local, Kind::Encrypted)
        }
        "3" => {
            plain!("\n--- 🔄 Mode Synchronisation Continue ---");
            say!("⚠️ ATTENTION : Ce mode REPRODUIT LES SUPPRESSIONS des deux côtés.");
            let (local, cloud) = steps(|| {
                let local = ask_folder("Fichiers clairs", "local")?;
                Ok((local, ask_folder("Dossier du cloud", "distant (Cloud)")?))
            })?;
            synchronize(key, &local, &cloud)
        }
        _ => Err(io::Error::other("Option invalide.")),
    }
}

pub fn run(arguments: &[String]) -> io::Result<u8> {
    print_banner("SudVaultSync");
    if let Err(code) = parse_args::<Cli>("vault", arguments) {
        return Ok(code);
    }
    let Some(key) = manage_key()? else {
        return Ok(1);
    };
    let line = "=".repeat(40);
    loop {
        plain!("\n{line}\n MENU PRINCIPAL - SUD VAULT SYNC\n{line}");
        plain!("1. 🔒 Chiffrer un dossier complet (Local -> Cloud) [Copie]");
        plain!("2. 🔓 Déchiffrer un dossier complet (Cloud -> Local) [Copie]");
        plain!("3. 🔄 Lancer la Synchronisation Continue (Bidirectionnelle)");
        plain!("0. ❌ Quitter\n{line}");
        let choice = Question::new("Action").choose(
            "\n👉 Votre choix : ",
            &[
                ("1", "Chiffrer un dossier", "Copie chiffrée vers le cloud."),
                (
                    "2",
                    "Déchiffrer un dossier",
                    "Copie lisible depuis le cloud.",
                ),
                (
                    "3",
                    "Synchroniser en continu",
                    "Dans les deux sens, suppressions comprises.",
                ),
                ("0", "Quitter", ""),
            ],
        )?;
        if choice == "0" {
            set_rows(0);
            plain!("👋 Au revoir !");
            return Ok(0);
        }
        match run_choice(&key, &choice) {
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Err(error),
            Err(error) if is_cancel(&error) => {}
            Err(error) => say!("❌ {error}"),
            Ok(()) => {}
        }
    }
}
