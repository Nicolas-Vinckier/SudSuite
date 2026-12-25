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
use crate::core::files::{clean_input_path, copy_new, expand_user, paths_overlap, reason, resolve};
use crate::core::format::format_size;
use crate::core::interrupt;
use crate::core::parallel;
use crate::core::question::{is_cancel, required, steps, Question};
use crate::core::stage::{self, Place, Way};
use crate::core::style::set_rows;
pub use crypto::key_path;
use crypto::{create_key, decrypt_file, encrypt_file, load_key, write_key};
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
    if stage::windowed() {
        let size = |path: &String| {
            let path = match kind {
                Kind::Clear => clear_path(source, path),
                Kind::Encrypted => encrypted_path(source, path),
            };
            fs::metadata(path).map_or(0, |metadata| metadata.len())
        };
        stage::plan(files.len(), files.iter().map(size).sum(), 0);
    }
    say!("\n🚀 Début du {}...", operation.to_lowercase());
    let started = Instant::now();
    let _guard = interrupt::guard();
    let sizes = parallel::map(&files, WORKERS, |path| {
        if interrupt::requested() {
            return None;
        }
        stage::doing(path);
        let copy = match kind {
            Kind::Clear => encrypted_path(target, path),
            Kind::Encrypted => clear_path(target, path),
        };
        let note = if copy.exists() {
            "Remplace la copie précédente"
        } else {
            "Nouveau fichier"
        };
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
                let (way, file) = match kind {
                    Kind::Clear => (Way::Right, clear_path(source, path)),
                    Kind::Encrypted => (Way::Left, encrypted_path(source, path)),
                };
                let read = fs::metadata(file).map_or(0, |metadata| metadata.len());
                stage::deed(way, path, note, read);
                Some(size)
            }
            Err(error) => {
                say!("❌ {path}{suffix} : {error}");
                stage::deed(Way::Failed, path, &reason(&error), 0);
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
        Ok(event) => {
            let (way, note) = match event {
                Event::AddEncrypted => (Way::Right, "Nouveau, chiffré"),
                Event::UpdateEncrypted => (Way::Right, "Modifié sur ce PC"),
                Event::AddDecrypted => (Way::Left, "Nouveau, déchiffré"),
                Event::UpdateDecrypted => (Way::Left, "Modifié dans le cloud"),
                Event::DeleteLocal => (Way::RemovedLeft, "Supprimé dans le cloud"),
                Event::DeleteCloud => (Way::RemovedRight, "Supprimé sur ce PC"),
                Event::Conflict => (Way::Kept, "Copie « (conflit cloud) » ajoutée sur ce PC"),
            };
            stage::deed(way, path, note, 0);
        }
        Err(error) => stage::deed(Way::Failed, path, &reason(error), 0),
    }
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
        stage::rest(POLL);
        interrupt::sleep(POLL);
    }
    say!("\n\n⏹️ Arrêt de la synchronisation continue demandé par l'utilisateur.");
    say!("✅ État sauvegardé. À bientôt !");
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Encrypt,
    Decrypt,
    /// Dans les deux sens, en continu, suppressions comprises.
    Follow,
}

/// Coffre réglé dans la fenêtre.
#[derive(Clone)]
pub struct Request {
    pub action: Action,
    /// Fichiers lisibles.
    pub local: PathBuf,
    /// Fichiers chiffrés.
    pub cloud: PathBuf,
}

impl Request {
    pub fn check(&self) -> io::Result<()> {
        check_folders(&self.local, &self.cloud)
    }

    pub fn run(&self) -> io::Result<()> {
        let key = load_key(&key_path())?
            .ok_or_else(|| io::Error::other("Aucune clé sur ce PC : créez-la ou importez-la."))?;
        match self.action {
            Action::Encrypt => copy_folder(&key, &self.local, &self.cloud, Kind::Clear),
            Action::Decrypt => copy_folder(&key, &self.cloud, &self.local, Kind::Encrypted),
            Action::Follow => synchronize(&key, &self.local, &self.cloud),
        }
    }
}

/// Vrai si ce PC a une clé ; erreur si elle est illisible.
pub fn has_key() -> io::Result<bool> {
    Ok(load_key(&key_path())?.is_some())
}

pub fn new_key() -> io::Result<()> {
    create_key(&key_path()).map(drop)
}

/// Copie la clé dans un dossier ; jamais dans `cloud`, où elle ouvrirait tout.
pub fn copy_key(source: &Path, folder: &Path, cloud: Option<&Path>) -> io::Result<PathBuf> {
    if let Some(cloud) = cloud {
        if resolve(folder)?.starts_with(resolve(cloud)?) {
            return Err(io::Error::other(
                "Pas dans le dossier du cloud : la clé permettrait d'y ouvrir vos fichiers.",
            ));
        }
    }
    let target = folder.join(source.file_name().unwrap_or_default());
    if target.exists() {
        if fs::read(&target)? == fs::read(source)? {
            return Ok(target);
        }
        return Err(io::Error::other(format!(
            "Une autre clé s'y trouve déjà : {}. Elle n'a pas été remplacée.",
            target.display()
        )));
    }
    copy_new(source, &target)?;
    Ok(target)
}

/// Installe en `target` une clé venue d'ailleurs ; n'en remplace jamais une autre.
pub fn import_key(file: &Path, target: &Path) -> io::Result<()> {
    if target.exists() {
        return Err(io::Error::other("Ce PC a déjà une clé."));
    }
    let valid = fs::metadata(file)?.len() < 1024 && matches!(load_key(file), Ok(Some(_)));
    if !valid {
        return Err(io::Error::other("Ce fichier n'est pas une clé SudSuite."));
    }
    write_key(target, fs::read_to_string(file)?.trim())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cle_copiee_et_importee_sans_rien_remplacer() {
        let base = std::env::temp_dir().join(format!("sudsuite_copie_cle_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let (key, usb, cloud) = (base.join("a.key"), base.join("usb"), base.join("cloud"));
        fs::create_dir_all(&usb).unwrap();
        fs::create_dir_all(cloud.join("sous")).unwrap();
        create_key(&key).unwrap();

        // Dans le cloud, la clé ouvrirait tout.
        assert!(copy_key(&key, &cloud.join("sous"), Some(&cloud)).is_err());
        let copy = copy_key(&key, &usb, Some(&cloud)).unwrap();
        assert_eq!(fs::read(&copy).unwrap(), fs::read(&key).unwrap());
        assert_eq!(copy_key(&key, &usb, None).unwrap(), copy);

        let other = base.join("autre/b.key");
        import_key(&copy, &other).unwrap();
        assert_eq!(fs::read(&other).unwrap(), fs::read(&key).unwrap());
        assert!(import_key(&copy, &other).is_err());
        fs::write(base.join("texte"), "pas une clé").unwrap();
        assert!(import_key(&base.join("texte"), &base.join("c.key")).is_err());
        assert!(!base.join("c.key").exists());

        // Une autre clé du même nom reste intacte.
        fs::write(&copy, "autre").unwrap();
        assert!(copy_key(&key, &usb, None).is_err());
        assert_eq!(fs::read(&copy).unwrap(), b"autre");
        fs::remove_dir_all(&base).unwrap();
    }
}
