//! Installation, mise à jour et désinstallation, sans toucher au vrai profil.
#![cfg(windows)]

mod common;

use std::fs;
use std::path::Path;
use std::process::Command;

use common::Folder;

const KEY: &str = "Software\\SudSuiteTest";

fn registry(key: &str) -> String {
    let output = Command::new("reg")
        .args(["query", &format!("HKCU\\{key}"), "/v", "Path"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn installation_puis_retrait() {
    let folder = Folder::new("installation");
    let key = format!("{KEY}{}", std::process::id());
    let run = |program: &Path, action: &str| {
        let output = Command::new(program)
            .arg(action)
            .env("LOCALAPPDATA", &folder.path)
            // Le programme retiré y est déplacé : il disparaît avec le dossier.
            .env("TMP", &folder.path)
            .env("TEMP", &folder.path)
            .env("SUDSUITE_DATA_DIR", folder.path.join("données"))
            .env("SUDSUITE_TEST_KEY", &key)
            .output()
            .unwrap();
        (
            output.status.code(),
            String::from_utf8(output.stdout).unwrap(),
        )
    };
    let built = Path::new(env!("CARGO_BIN_EXE_sudgit"));
    let installed = folder.path.join("Programs/SudSuite/sudgit.exe");
    assert_eq!(run(built, "uninstall").0, Some(1));
    for _ in 0..2 {
        let (code, text) = run(built, "install");
        assert_eq!(code, Some(0), "{text}");
    }
    assert!(installed.is_file());
    assert_eq!(registry(&key).matches("SudSuite").count(), 2);
    let version = format!("sudgit {}\n", env!("CARGO_PKG_VERSION"));
    assert_eq!(run(&installed, "--version").1.replace('\r', ""), version);
    // Depuis le dépôt, la mise à jour passe par Git.
    assert!(run(built, "update").1.contains("git pull"));
    // Le programme installé se retire lui-même.
    let (code, text) = run(&installed, "uninstall");
    assert_eq!(code, Some(0), "{text}");
    assert!(!folder.path.join("Programs/SudSuite").exists());
    assert!(!registry(&key).contains("Programs"));
    let _ = Command::new("reg")
        .args(["delete", &format!("HKCU\\{key}"), "/f"])
        .output();
    let _ = fs::remove_dir(folder.path.join("Programs"));
}
