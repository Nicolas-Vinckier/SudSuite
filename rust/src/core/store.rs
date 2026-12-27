//! Version du Microsoft Store : Windows l'installe, la met à jour et la retire.
//! SudSuite n'y propose donc plus de le faire elle-même.

use std::io;
use std::sync::OnceLock;

use super::install::setting;

pub const MANAGED: &str = "Cette version vient du Microsoft Store, qui la met à jour tout seul.";

/// Vrai si ce programme se trouve dans le paquet installé par le Store.
pub fn is_store() -> bool {
    static STORE: OnceLock<bool> = OnceLock::new();
    *STORE.get_or_init(|| !setting("SUDSUITE_TEST_STORE", "").is_empty() || is_packaged())
}

/// Refuse une action réservée au programme téléchargé sur GitHub.
pub fn refuse() -> io::Result<()> {
    if is_store() {
        return Err(io::Error::other(
            "cette version vient du Microsoft Store : installez-la ou retirez-la dans Windows.",
        ));
    }
    Ok(())
}

/// L'identité du paquet ne suffit pas : un programme lancé par une autre
/// application du Store en hérite. Il doit aussi se trouver dans son dossier.
#[cfg(windows)]
fn is_packaged() -> bool {
    use std::ffi::OsString;
    use std::fs;
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;

    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::Storage::Packaging::Appx::GetCurrentPackagePath;

    // Longueur maximale d'un chemin Windows.
    let mut path = vec![0u16; 32_768];
    let mut length = path.len() as u32;
    // SAFETY : `length` donne la taille réelle de `path`, qui vit pendant l'appel.
    if unsafe { GetCurrentPackagePath(&mut length, path.as_mut_ptr()) } != ERROR_SUCCESS {
        return false;
    }
    let end = path.iter().position(|unit| *unit == 0).unwrap_or(0);
    let folder = PathBuf::from(OsString::from_wide(&path[..end]));
    let program = std::env::current_exe().and_then(fs::canonicalize);
    matches!(
        (program, fs::canonicalize(folder)),
        (Ok(program), Ok(folder)) if program.starts_with(&folder)
    )
}

#[cfg(not(windows))]
fn is_packaged() -> bool {
    false
}
