//! Installation de la commande dans le profil de l'utilisateur, et mises à jour.
//!
//! Rien ici ne demande de droits d'administrateur. Les réglages et les clés
//! restent dans `~/.sudsuite` : installer, mettre à jour ou désinstaller n'y
//! touche pas. Seule la fenêtre propose de les effacer, avec `erase`.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{ChildStdout, Command};
use std::time::Duration;

use chrono::Local;
use serde_json::{json, Value};

use super::files::{atomic_write_json, expand_user, sha256_file};
use super::launcher::{find_root, STATE_FOLDER};
use super::{process, store};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Dossier des modèles téléchargés, parmi les réglages.
pub const MODELS: &str = "models";
/// Commandes que l'on peut installer pour le terminal.
const COMMANDS: [&str; 4] = ["sudsuite", "sudmedia", "sudgit", "sudsecurity"];
const RELEASES: &str = "https://github.com/Nicolas-Vinckier/SudSuite/releases";
/// Protocoles permis ; les tests publient une version factice sur ce PC.
const PROTOCOLS: &str = if cfg!(debug_assertions) {
    "=file,http,https"
} else {
    "=https"
};

/// Réglage remplaçable par les tests, jamais dans un programme publié.
pub fn setting(name: &str, value: &str) -> String {
    let replaced = env::var(name).ok().filter(|_| cfg!(debug_assertions));
    replaced.unwrap_or_else(|| value.into())
}

fn releases() -> String {
    setting("SUDSUITE_TEST_RELEASES", RELEASES)
}

/// Vrai si le programme a été compilé dans le dépôt : il se met à jour avec Git.
fn is_development() -> bool {
    env::current_exe().is_ok_and(|program| find_root(&program).is_some())
}

fn install_folder() -> io::Result<PathBuf> {
    let base = env::var_os("LOCALAPPDATA")
        .ok_or_else(|| io::Error::other("Installation possible sous Windows seulement."))?;
    Ok(Path::new(&base).join("Programs").join("SudSuite"))
}

pub fn installed_path(program: &str) -> io::Result<PathBuf> {
    Ok(install_folder()?.join(format!("{program}.exe")))
}

pub fn is_installed(program: &str) -> bool {
    installed_path(program).is_ok_and(|path| path.is_file())
}

/// Programme remplacé, supprimé au lancement suivant.
fn old_path(program: &Path) -> PathBuf {
    let mut name = program.file_name().unwrap_or_default().to_os_string();
    name.push(".old");
    program.with_file_name(name)
}

/// Supprime le programme laissé par la dernière mise à jour.
pub fn clean() {
    if store::is_store() {
        return;
    }
    if let Ok(program) = env::current_exe() {
        let _ = fs::remove_file(old_path(&program));
    }
}

/// Met `source` à la place de `target`, même si `target` est en cours
/// d'exécution : Windows permet alors de le renommer, pas de l'écraser.
fn replace(source: &Path, target: &Path) -> io::Result<()> {
    let old = old_path(target);
    let _ = fs::remove_file(&old);
    let replaced = target.is_file();
    if replaced {
        fs::rename(target, &old)?;
    }
    let placed = fs::rename(source, target);
    if replaced {
        if placed.is_err() {
            fs::rename(&old, target)?;
        } else {
            let _ = fs::remove_file(&old);
        }
    }
    placed
}

fn same_folder(entry: &str, folder: &str) -> bool {
    let clean = |path: &str| path.trim().trim_end_matches('\\').to_lowercase();
    clean(entry) == clean(folder)
}

/// PATH complété, ou `None` si le dossier s'y trouve déjà.
fn with_folder(path: &str, folder: &str) -> Option<String> {
    if path.split(';').any(|entry| same_folder(entry, folder)) {
        return None;
    }
    let path = path.trim_end_matches(';');
    let separator = if path.is_empty() { "" } else { ";" };
    Some(format!("{path}{separator}{folder}"))
}

/// PATH sans le dossier, ou `None` s'il n'y est pas.
fn without_folder(path: &str, folder: &str) -> Option<String> {
    let kept: Vec<&str> = path
        .split(';')
        .filter(|entry| !same_folder(entry, folder))
        .collect();
    let kept = kept.join(";");
    (kept != path).then_some(kept)
}

/// Modifie le PATH de l'utilisateur, sans développer les variables qu'il contient.
#[cfg(windows)]
fn edit_path(key: &str, edit: impl Fn(&str) -> Option<String>) -> io::Result<bool> {
    use winreg::enums::{RegType, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
    use winreg::types::FromRegValue;
    use winreg::{RegKey, RegValue};

    let (key, _) =
        RegKey::predef(HKEY_CURRENT_USER).create_subkey_with_flags(key, KEY_READ | KEY_WRITE)?;
    let (path, kind) = match key.get_raw_value("Path") {
        Ok(value) if matches!(value.vtype, RegType::REG_SZ | RegType::REG_EXPAND_SZ) => {
            (String::from_reg_value(&value)?, value.vtype)
        }
        Ok(_) => {
            return Err(io::Error::other(
                "Le PATH de Windows a un format inattendu.",
            ))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            (String::new(), RegType::REG_EXPAND_SZ)
        }
        Err(error) => return Err(error),
    };
    let Some(path) = edit(&path) else {
        return Ok(false);
    };
    let bytes = path
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<u8>>();
    key.set_raw_value("Path", &RegValue { bytes, vtype: kind })?;
    Ok(true)
}

/// Prévient Windows, pour que les prochains terminaux voient le nouveau PATH.
#[cfg(windows)]
fn announce_path() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
    };
    let name: Vec<u16> = "Environment\0".encode_utf16().collect();
    // SAFETY : `name` est terminé par zéro et vit jusqu'à la fin de l'appel synchrone.
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            name.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            2000,
            std::ptr::null_mut(),
        );
    }
}

fn change_path(edit: impl Fn(&str) -> Option<String>) -> io::Result<()> {
    #[cfg(windows)]
    if edit_path(&setting("SUDSUITE_TEST_KEY", "Environment"), edit)? {
        announce_path();
    }
    #[cfg(not(windows))]
    let _ = edit;
    Ok(())
}

/// Copie ce programme dans le profil et renvoie son emplacement.
pub fn place(program: &str) -> io::Result<PathBuf> {
    store::refuse()?;
    let current = env::current_exe()?;
    let target = installed_path(program)?;
    if fs::canonicalize(&current).ok() != fs::canonicalize(&target).ok() {
        fs::create_dir_all(install_folder()?)?;
        let copy = target.with_extension("exe.new");
        fs::copy(&current, &copy)?;
        replace(&copy, &target)?;
    }
    Ok(target)
}

/// Copie le programme dans le profil et rend la commande disponible partout.
pub fn install(program: &str) -> io::Result<u8> {
    let target = place(program)?;
    let folder = install_folder()?.to_string_lossy().into_owned();
    change_path(|path| with_folder(path, &folder))?;
    say!("✅ {program} {VERSION} est installé.");
    say!("Emplacement : {}", target.display());
    say!("Ouvrez un nouveau terminal, puis tapez {program}.");
    Ok(0)
}

/// Efface un programme dès qu'il est fermé, pendant dix minutes au plus.
/// En cas d'échec, il reste dans le dossier temporaire de Windows.
fn remove_later(program: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let system = env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        // `cmd` prendrait la fin d'un chemin en `/cmd.exe` pour une option `/c`.
        // Le chemin passe par une variable : aucun de ses caractères n'est interprété.
        let _ = std::process::Command::new(Path::new(&system).join(r"System32\cmd.exe"))
            .raw_arg(
                "/d /c for /l %i in (1,1,600) do @(ping -n 2 127.0.0.1 >nul \
                 & del /q \"%SUDSUITE_OLD%\" 2>nul & if not exist \"%SUDSUITE_OLD%\" exit)",
            )
            .env("SUDSUITE_OLD", program)
            .current_dir(&system)
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
    #[cfg(not(windows))]
    let _ = program;
}

/// Commandes du terminal installées sur ce compte.
pub fn installed_commands() -> Vec<&'static str> {
    let mut commands = COMMANDS.to_vec();
    commands.retain(|program| is_installed(program));
    commands
}

/// Dossier personnel des réglages. Un autre emplacement, choisi par une
/// variable d'environnement, n'est jamais effacé.
fn own_folder() -> PathBuf {
    expand_user("~/.sudsuite")
}

pub fn has_key() -> bool {
    own_folder().join("sudsuite.key").is_file()
}

/// Fichiers de l'utilisateur mis de côté par la synchronisation de dossiers,
/// s'il en reste.
pub fn set_aside() -> Option<PathBuf> {
    let trash = own_folder().join("SudGit").join(STATE_FOLDER).join("trash");
    contains_files(&trash).then_some(trash)
}

/// Dans le doute, un dossier illisible compte comme rempli.
fn contains_files(folder: &Path) -> bool {
    match fs::read_dir(folder) {
        Err(error) => error.kind() != io::ErrorKind::NotFound,
        Ok(entries) => entries.into_iter().any(|entry| {
            entry.map_or(true, |entry| {
                !entry.file_type().is_ok_and(|kind| kind.is_dir()) || contains_files(&entry.path())
            })
        }),
    }
}

/// Efface `path`, sauf `kept` et les dossiers qui y mènent.
fn erase_path(path: &Path, kept: Option<&Path>) -> io::Result<()> {
    if kept == Some(path) {
        return Ok(());
    }
    let result = match path.symlink_metadata() {
        Err(error) => Err(error),
        Ok(metadata) if !metadata.is_dir() => fs::remove_file(path),
        Ok(_) if kept.is_some_and(|kept| kept.starts_with(path)) => {
            for entry in fs::read_dir(path)? {
                erase_path(&entry?.path(), kept)?;
            }
            Ok(())
        }
        Ok(_) => fs::remove_dir_all(path),
    };
    match result {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Retire les commandes du terminal, les réglages et la clé. Les fichiers mis
/// de côté par une synchronisation sont gardés, comme tout fichier inconnu.
pub fn erase() -> io::Result<()> {
    for program in COMMANDS {
        remove(program)?;
    }
    let folder = own_folder();
    let kept = set_aside();
    for name in [
        "updates.json",
        "window.json",
        "presets.json",
        "sudsuite.key",
        "SudMedia",
        "SudGit",
        MODELS,
    ] {
        erase_path(&folder.join(name), kept.as_deref())?;
    }
    // Refusé tant que le dossier contient quelque chose.
    let _ = fs::remove_dir(folder);
    Ok(())
}

/// Retire le programme du profil ; faux s'il n'y est pas.
pub fn remove(program: &str) -> io::Result<bool> {
    let target = installed_path(program)?;
    if !target.is_file() {
        return Ok(false);
    }
    let _ = fs::remove_file(old_path(&target));
    let _ = fs::remove_file(target.with_extension("exe.new"));
    // Un programme en cours ne peut pas s'effacer, mais il peut être déplacé.
    if fs::remove_file(&target).is_err() {
        let away = env::temp_dir().join(format!("{program}-{}.old", std::process::id()));
        let away = match fs::rename(&target, &away) {
            Ok(()) => away,
            Err(_) => {
                fs::rename(&target, old_path(&target))?;
                old_path(&target)
            }
        };
        remove_later(&away);
    }
    let folder = install_folder()?;
    let others = fs::read_dir(&folder)?
        .flatten()
        .any(|entry| entry.path().extension().is_some_and(|kind| kind == "exe"));
    if !others {
        let name = folder.to_string_lossy().into_owned();
        change_path(|path| without_folder(path, &name))?;
        let _ = fs::remove_dir(&folder);
    }
    Ok(true)
}

/// Retire le programme ; les réglages et les clés sont conservés.
pub fn uninstall(program: &str) -> io::Result<u8> {
    store::refuse()?;
    if !remove(program)? {
        say!("⚠️  {program} n'est pas installé.");
        return Ok(1);
    }
    say!("✅ {program} est désinstallé.");
    say!("Vos réglages et vos clés sont conservés dans ~/.sudsuite.");
    Ok(0)
}

fn parse_version(text: &str) -> Option<[u32; 3]> {
    let mut parts = text.trim().trim_start_matches('v').split('.');
    let mut next = || parts.next()?.parse().ok();
    let version = [next()?, next()?, next()?];
    parts.next().is_none().then_some(version)
}

fn is_newer(version: &str) -> bool {
    parse_version(version) > parse_version(VERSION)
}

/// Windows fournit curl : inutile d'embarquer un client HTTPS.
fn curl_command(arguments: &[&str]) -> Command {
    let system = env::var_os("SystemRoot").map(|root| Path::new(&root).join("System32/curl.exe"));
    let program = system
        .filter(|path| path.is_file())
        .unwrap_or_else(|| "curl".into());
    let mut command = process::command(program);
    command
        .args(["--silent", "--show-error", "--fail", "--proto", PROTOCOLS])
        .args(arguments);
    command
}

fn curl(arguments: &[&str], timeout: u64) -> io::Result<String> {
    let output = process::run(&mut curl_command(arguments), Duration::from_secs(timeout))?;
    if !output.status.success() {
        return Err(io::Error::other(process::failure(&output)));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Télécharge un gros fichier, remis à `read` au fur et à mesure. Il n'y a pas
/// de durée maximale : seule une connexion muette pendant une minute l'arrête.
pub fn fetch(address: &str, read: impl FnOnce(ChildStdout) + Send) -> io::Result<()> {
    let limits = ["--connect-timeout", "20", "--speed-time", "60"];
    let mut command = curl_command(&limits);
    let output = process::stream(command.args(["--location", address]), read)?;
    if !output.status.success() {
        return Err(io::Error::other(process::failure(&output)));
    }
    Ok(())
}

/// Dernière version publiée : GitHub y redirige l'adresse `latest`.
fn latest() -> io::Result<String> {
    let address = format!("{}/latest", releases());
    let redirect = curl(
        &[
            "--head",
            "--output",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
            "--write-out",
            "%{redirect_url}",
            &address,
        ],
        20,
    )?;
    let tag = redirect.trim().rsplit('/').next().unwrap_or_default();
    parse_version(tag)
        .map(|[major, minor, patch]| format!("{major}.{minor}.{patch}"))
        .ok_or_else(|| io::Error::other("Réponse inattendue de GitHub."))
}

/// Télécharge un programme et vérifie son empreinte publiée.
fn download(releases: &str, version: &str, program: &str, target: &Path) -> io::Result<()> {
    let address = format!("{releases}/download/v{version}/{program}.exe");
    let expected = curl(&["--location", &format!("{address}.sha256")], 30)?;
    let expected = expected.split_whitespace().next().unwrap_or_default();
    let output = target.to_string_lossy();
    curl(&["--location", "--output", &output, &address], 900)?;
    if expected.len() != 64 || !sha256_file(target)?.eq_ignore_ascii_case(expected) {
        return Err(io::Error::other(
            "Le fichier téléchargé ne correspond pas à son empreinte.",
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Update {
    UpToDate,
    /// Le nouveau programme est en place ; celui-ci doit se fermer.
    Done,
    Failed,
}

impl Update {
    pub fn code(self) -> u8 {
        u8::from(self == Update::Failed)
    }
}

/// Version d'un programme ; `None` s'il ne démarre pas.
fn version_of(path: &Path, program: &str) -> io::Result<Option<[u32; 3]>> {
    let answer = process::run(
        process::command(path).arg("--version"),
        Duration::from_secs(60),
    )?;
    let answer = String::from_utf8_lossy(&answer.stdout).into_owned();
    Ok(answer.trim().strip_prefix(program).and_then(parse_version))
}

/// Empêche deux mises à jour en même temps, même depuis deux fenêtres. Windows
/// efface ce fichier dès que le programme le ferme ou s'arrête.
fn lock(program: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
        options
            .share_mode(0)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE);
    }
    options
        .open(program.with_extension("exe.lock"))
        .map_err(|error| match error.raw_os_error() {
            // ERROR_SHARING_VIOLATION
            Some(32) => io::Error::other("Une autre mise à jour est en cours."),
            _ => error,
        })
}

/// Télécharge une version, la contrôle et la met à la place de `current`, qui
/// peut rester en cours d'exécution.
fn bring(program: &str, version: &str, current: &Path) -> io::Result<()> {
    let _lock = lock(current)?;
    // Une autre fenêtre a pu la mettre en place.
    if version_of(current, program)? >= parse_version(version) {
        return Ok(());
    }
    let fresh = current.with_extension("exe.new");
    let result = download(&releases(), version, program, &fresh).and_then(|()| {
        // Le nouveau programme doit démarrer ici avant de remplacer l'ancien.
        if version_of(&fresh, program)? != parse_version(version) {
            return Err(io::Error::other("Le programme téléchargé ne démarre pas."));
        }
        if !current.is_file() {
            return Err(io::Error::other("SudSuite a été désinstallé."));
        }
        replace(&fresh, current)
    });
    if result.is_err() {
        let _ = fs::remove_file(&fresh);
    }
    result
}

/// Cherche une nouvelle version et l'installe à la place du programme en cours.
pub fn update(program: &str) -> io::Result<Update> {
    if store::is_store() {
        say!("{}", store::MANAGED);
        return Ok(Update::UpToDate);
    }
    if is_development() {
        say!("⚠️  Ce programme vient du dépôt : mettez-le à jour avec git pull.");
        return Ok(Update::Failed);
    }
    say!("Recherche d'une nouvelle version...");
    let version = latest()?;
    remember(&version);
    if !is_newer(&version) {
        say!("✅ {program} {VERSION} est à jour.");
        return Ok(Update::UpToDate);
    }
    say!("Téléchargement de la version {version}...");
    let _guard = super::interrupt::guard();
    if let Err(error) = bring(program, &version, &env::current_exe()?) {
        say!("❌ Mise à jour abandonnée, la version {VERSION} reste en place : {error}");
        return Ok(Update::Failed);
    }
    say!("✅ {program} {version} est installé. Relancez le programme.");
    Ok(Update::Done)
}

/// Recherche automatique : une fois par jour, et seulement si elle est activée.
struct Memory {
    automatic: bool,
    checked: String,
    latest: String,
}

/// Fichier de réglages propre à cet utilisateur.
pub fn settings_file(name: &str) -> PathBuf {
    env::var_os("SUDSUITE_DATA_DIR")
        .map_or_else(|| expand_user("~/.sudsuite"), PathBuf::from)
        .join(name)
}

fn memory_file() -> PathBuf {
    settings_file("updates.json")
}

fn recall() -> Memory {
    let value: Value = fs::read(memory_file())
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .unwrap_or_default();
    let text = |key: &str| value[key].as_str().unwrap_or_default().to_string();
    Memory {
        automatic: value["automatic"].as_bool().unwrap_or(true),
        checked: text("checked"),
        latest: text("latest"),
    }
}

fn save(memory: &Memory) -> io::Result<()> {
    atomic_write_json(
        &memory_file(),
        &json!({
            "automatic": memory.automatic,
            "checked": memory.checked,
            "latest": memory.latest,
        }),
    )
}

fn today() -> String {
    Local::now().format("%Y-%m-%d").to_string()
}

fn remember(version: &str) {
    // Sans cette trace, la recherche recommence simplement plus tôt.
    let _ = save(&Memory {
        checked: today(),
        latest: version.into(),
        ..recall()
    });
}

pub fn is_automatic() -> bool {
    !store::is_store() && recall().automatic
}

pub fn set_automatic(automatic: bool) -> io::Result<()> {
    save(&Memory {
        automatic,
        ..recall()
    })
}

/// Cherche tout de suite une version plus récente, sans rien installer.
pub fn search() -> io::Result<Option<String>> {
    if is_development() {
        return Err(io::Error::other(
            "ce programme vient du dépôt, mettez-le à jour avec git pull.",
        ));
    }
    let version = latest()
        .map_err(|_| io::Error::other("GitHub ne répond pas, vérifiez votre connexion."))?;
    remember(&version);
    Ok(is_newer(&version).then_some(version))
}

/// Version plus récente à proposer dans le menu, sans rien installer.
pub fn newer_version() -> Option<String> {
    if store::is_store() || is_development() {
        return None;
    }
    let mut memory = recall();
    if !memory.automatic {
        return None;
    }
    if memory.checked != today() {
        // Sans réseau, le prochain essai attend aussi le lendemain.
        memory.latest = latest().unwrap_or(memory.latest);
        remember(&memory.latest);
    }
    is_newer(&memory.latest).then_some(memory.latest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_et_path() {
        assert_eq!(parse_version("v2.10.3"), Some([2, 10, 3]));
        for invalid in ["", "v1.2", "1.2.3.4", "1.2.x", "releases"] {
            assert_eq!(parse_version(invalid), None, "{invalid}");
        }
        assert!(is_newer("999.0.0") && !is_newer(VERSION) && !is_newer("0.9.9") && !is_newer(""));

        let folder = "C:\\Users\\é\\SudSuite";
        assert_eq!(with_folder("", folder).unwrap(), folder);
        let path = with_folder("%USERPROFILE%\\bin;C:\\x;", folder).unwrap();
        assert_eq!(path, format!("%USERPROFILE%\\bin;C:\\x;{folder}"));
        assert_eq!(with_folder(&path, "c:\\users\\é\\sudsuite\\"), None);
        assert_eq!(
            without_folder(&path, folder).unwrap(),
            "%USERPROFILE%\\bin;C:\\x"
        );
        assert_eq!(without_folder("C:\\x", folder), None);
    }

    #[cfg(windows)]
    #[test]
    fn path_du_registre_sans_developpement() {
        use winreg::enums::{RegType, HKEY_CURRENT_USER};
        use winreg::RegKey;
        let name = format!("Software\\SudSuiteTest{}", std::process::id());
        assert!(edit_path(&name, |path| with_folder(path, "%TEMP%\\é")).unwrap());
        assert!(!edit_path(&name, |path| with_folder(path, "%temp%\\é")).unwrap());
        let user = RegKey::predef(HKEY_CURRENT_USER);
        let value = user.open_subkey(&name).unwrap().get_raw_value("Path");
        assert_eq!(value.unwrap().vtype, RegType::REG_EXPAND_SZ);
        assert!(edit_path(&name, |path| {
            assert_eq!(path, "%TEMP%\\é");
            without_folder(path, "%TEMP%\\é")
        })
        .unwrap());
        user.delete_subkey_all(&name).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn telechargement_controle_et_remplacement() {
        let base = env::temp_dir().join(format!("sudsuite_maj_{}", std::process::id()));
        let release = base.join("download/v9.0.0");
        fs::create_dir_all(&release).unwrap();
        fs::write(release.join("outil.exe"), "nouveau").unwrap();
        let held = lock(&base.join("outil.exe")).unwrap();
        assert!(lock(&base.join("outil.exe")).is_err());
        drop(held);
        assert!(!base.join("outil.exe.lock").exists());
        let sum = sha256_file(&release.join("outil.exe")).unwrap();
        let publish = |sum: &str| {
            fs::write(
                release.join("outil.exe.sha256"),
                format!("{sum}  outil.exe\n"),
            )
            .unwrap();
        };
        let address = format!("file:///{}", base.to_string_lossy().replace('\\', "/"));
        let fresh = base.join("outil.exe.new");
        publish(&"0".repeat(64));
        assert!(download(&address, "9.0.0", "outil", &fresh).is_err());
        publish(&sum);
        download(&address, "9.0.0", "outil", &fresh).unwrap();
        assert!(download(&address, "9.0.1", "outil", &fresh).is_err());

        // Le programme remplacé est en cours d'exécution.
        let target = base.join("outil.exe");
        let ping = Path::new(&env::var_os("SystemRoot").unwrap()).join("System32/ping.exe");
        fs::copy(ping, &target).unwrap();
        let mut running = std::process::Command::new(&target)
            .args(["-n", "20", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        assert!(fs::remove_file(&target).is_err());
        replace(&fresh, &target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"nouveau");
        assert!(replace(&base.join("absent"), &target).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"nouveau");
        running.kill().unwrap();
        running.wait().unwrap();
        fs::remove_dir_all(base).unwrap();
    }
}
