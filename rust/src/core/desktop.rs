//! Installation de la fenêtre comme une application Windows : menu Démarrer,
//! Bureau et liste des applications installées. Aucun droit d'administrateur.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::install::{self, setting};
use super::output::{self, user_folder};
use super::store;

pub const PROGRAM: &str = "sudsuite-fenetre";
const UNINSTALL: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\SudSuite";

fn shortcuts() -> [PathBuf; 2] {
    [("Programs", "Programs"), ("Desktop", "Desktop")]
        .map(|(key, name)| user_folder(key, name).join("SudSuite.lnk"))
}

/// Vrai si ce programme est la copie installée, et non le fichier téléchargé.
pub fn is_current() -> bool {
    let current = std::env::current_exe().and_then(fs::canonicalize);
    let installed = install::installed_path(PROGRAM).and_then(fs::canonicalize);
    matches!((current, installed), (Ok(current), Ok(installed)) if current == installed)
}

/// Installe ce programme ; renvoie l'emplacement de la copie à lancer.
pub fn install(on_desktop: bool) -> io::Result<PathBuf> {
    let program = install::place(PROGRAM)?;
    let [start, desktop] = shortcuts();
    create_shortcut(&program, &start)?;
    if on_desktop {
        create_shortcut(&program, &desktop)?;
    }
    register(&program)?;
    if !output::is_decided() {
        output::choose(Some(&output::proposed()))?;
    }
    Ok(program)
}

/// Retire le programme. Avec `everything`, les commandes du terminal, les
/// réglages et la clé aussi ; les résultats sont toujours conservés.
pub fn uninstall(everything: bool) -> io::Result<bool> {
    store::refuse()?;
    let removed = install::remove(PROGRAM)?;
    for shortcut in shortcuts() {
        let _ = fs::remove_file(shortcut);
    }
    if everything {
        install::erase()?;
    }
    // En dernier : après un échec, Windows permet encore de recommencer.
    unregister()?;
    Ok(removed)
}

/// Après une mise à jour, Windows doit afficher le nouveau numéro de version.
pub fn refresh() {
    if is_current() {
        if let Ok(program) = install::installed_path(PROGRAM) {
            let _ = register(&program);
        }
    }
}

fn uninstall_key() -> String {
    setting("SUDSUITE_TEST_UNINSTALL", UNINSTALL)
}

#[cfg(windows)]
fn register(program: &Path) -> io::Result<()> {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(uninstall_key())?;
    let shown = program.display();
    let folder = program.parent().unwrap_or(program).display();
    for (name, value) in [
        ("DisplayName", "SudSuite".to_string()),
        ("DisplayVersion", install::VERSION.to_string()),
        ("DisplayIcon", shown.to_string()),
        ("Publisher", "Nicolas Vinckier".to_string()),
        ("InstallLocation", folder.to_string()),
        ("UninstallString", format!("\"{shown}\" --uninstall")),
        (
            "QuietUninstallString",
            format!("\"{shown}\" --uninstall --quiet"),
        ),
    ] {
        key.set_value(name, &value)?;
    }
    let size = fs::metadata(program)?.len() / 1024;
    key.set_value("EstimatedSize", &(size as u32))?;
    key.set_value("NoModify", &1u32)?;
    key.set_value("NoRepair", &1u32)
}

#[cfg(windows)]
fn unregister() -> io::Result<()> {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    match RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(uninstall_key()) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(windows)]
fn create_shortcut(program: &Path, shortcut: &Path) -> io::Result<()> {
    use windows::core::{Interface, HSTRING};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

    if let Some(folder) = shortcut.parent() {
        fs::create_dir_all(folder)?;
    }
    let save = || -> windows::core::Result<()> {
        // SAFETY : COM est initialisé dans ce thread pendant tout l'usage de `link`,
        // et chaque texte vit jusqu'à la fin de l'appel qui le reçoit.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&HSTRING::from(program))?;
            link.SetDescription(&HSTRING::from("Images, documents, dossiers et sécurité"))?;
            link.cast::<IPersistFile>()?
                .Save(&HSTRING::from(shortcut), true)
        }
    };
    // La fenêtre a déjà ses propres réglages COM : un thread à part les évite.
    std::thread::scope(|scope| {
        let thread = scope.spawn(|| {
            // SAFETY : chaque initialisation réussie a sa libération, dans ce thread.
            unsafe {
                CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
                let result = save();
                CoUninitialize();
                result
            }
        });
        thread.join()
    })
    .map_err(|_| io::Error::other("Raccourci impossible à créer."))?
    .map_err(io::Error::other)
}

#[cfg(not(windows))]
fn register(_: &Path) -> io::Result<()> {
    let _ = uninstall_key();
    Ok(())
}

#[cfg(not(windows))]
fn unregister() -> io::Result<()> {
    Ok(())
}

#[cfg(not(windows))]
fn create_shortcut(_: &Path, _: &Path) -> io::Result<()> {
    Ok(())
}
