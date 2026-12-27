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

#[test]
fn fenetre_installee_comme_une_application() {
    let folder = Folder::new("fenêtre");
    let key = format!("{KEY}Fenetre{}", std::process::id());
    let run = |program: &Path, arguments: &[&str]| {
        let output = Command::new(program)
            .args(arguments)
            .env("LOCALAPPDATA", &folder.path)
            .env("TMP", &folder.path)
            .env("TEMP", &folder.path)
            .env("SUDSUITE_DATA_DIR", folder.path.join("données"))
            .env("USERPROFILE", &folder.path)
            .env("SUDSUITE_TEST_FOLDERS", &folder.path)
            .env("SUDSUITE_TEST_KEY", &key)
            .env("SUDSUITE_TEST_UNINSTALL", format!("{key}\\Application"))
            .output()
            .unwrap();
        let text = String::from_utf8([output.stdout, output.stderr].concat()).unwrap();
        (output.status.code(), text)
    };
    let query = || {
        let output = Command::new("reg")
            .args(["query", &format!("HKCU\\{key}\\Application")])
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    let built = Path::new(env!("CARGO_BIN_EXE_sudsuite-fenetre"));
    let installed = folder.path.join("Programs/SudSuite/sudsuite-fenetre.exe");
    let shortcuts = ["Programs", "Desktop"].map(|name| folder.path.join(name).join("SudSuite.lnk"));
    for _ in 0..2 {
        let (code, text) = run(built, &["--install"]);
        assert_eq!(code, Some(0), "{text}");
    }
    assert!(installed.is_file());
    // Le raccourci cite le programme installé, accents compris.
    let target: Vec<u8> = "sudsuite-fenetre.exe"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    for shortcut in &shortcuts {
        let data = fs::read(shortcut).unwrap();
        assert!(data.windows(target.len()).any(|part| part == target));
    }
    let entry = query();
    assert!(entry.contains(env!("CARGO_PKG_VERSION")) && entry.contains("--uninstall --quiet"));
    // Les résultats sont réunis dans « Documents », sauf choix contraire.
    let settings = folder.path.join("données/window.json");
    let results = fs::read_to_string(&settings).unwrap();
    assert!(results.contains("Documents") && results.contains("SudSuite"));

    let (code, text) = run(&installed, &["--uninstall", "--quiet"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(!installed.exists() && !shortcuts.iter().any(|shortcut| shortcut.exists()));
    assert!(query().is_empty() && settings.is_file());
    assert_eq!(run(built, &["--uninstall", "--quiet"]).0, Some(1));

    // « Tout supprimer » : seuls restent les fichiers mis de côté et inconnus.
    let own = folder.path.join(".sudsuite");
    let state = own.join("SudGit/.sud_folder_sync_state");
    let write = |path: &Path| {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "x").unwrap();
    };
    let aside = state.join("trash/paire/lot/left/photo.jpg");
    let unknown = own.join("notes.txt");
    let erased = [
        own.join("sudsuite.key"),
        own.join("updates.json"),
        own.join("window.json"),
        own.join("presets.json"),
        own.join("models/isnet-general-use.onnx"),
        own.join("SudMedia/configs/image_sorting_config.json"),
        own.join("SudGit/sud_git_config.json"),
        state.join("deletion_plans/paire/lot.txt"),
        folder.path.join("Programs/SudSuite/sudgit.exe"),
    ];
    let result = folder.path.join("Documents/SudSuite/image.png");
    for path in erased.iter().chain([&aside, &unknown, &result]) {
        write(path);
    }
    assert_eq!(run(built, &["--install"]).0, Some(0));
    let (code, text) = run(&installed, &["--uninstall", "--quiet", "--all"]);
    assert_eq!(code, Some(0), "{text}");
    for path in &erased {
        assert!(!path.exists(), "{}", path.display());
    }
    assert!(aside.is_file() && unknown.is_file() && result.is_file());
    // Sans eux, le dossier des réglages disparaît, même avec des lots vides.
    fs::remove_file(&aside).unwrap();
    fs::remove_file(&unknown).unwrap();
    assert_eq!(run(built, &["--install"]).0, Some(0));
    assert_eq!(
        run(&installed, &["--uninstall", "--quiet", "--all"]).0,
        Some(0)
    );
    assert!(!own.exists() && result.is_file());
    assert!(!folder.path.join("Programs/SudSuite").exists());
    // Le programme retiré par lui-même s'efface une fois fermé.
    let leftovers = || {
        let entries = fs::read_dir(&folder.path).unwrap().flatten();
        entries
            .filter(|entry| entry.path().extension().is_some_and(|kind| kind == "old"))
            .count()
    };
    let start = std::time::Instant::now();
    while leftovers() > 0 && start.elapsed().as_secs() < 30 {
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    assert_eq!(leftovers(), 0);
    let _ = Command::new("reg")
        .args(["delete", &format!("HKCU\\{key}"), "/f"])
        .output();
}

#[test]
fn version_du_store() {
    let folder = Folder::new("store");
    let key = format!("{KEY}Store{}", std::process::id());
    let run = |program: &str, arguments: &[&str]| {
        let output = Command::new(program)
            .args(arguments)
            .env("LOCALAPPDATA", &folder.path)
            .env("USERPROFILE", &folder.path)
            .env("SUDSUITE_DATA_DIR", folder.path.join("données"))
            .env("SUDSUITE_TEST_FOLDERS", &folder.path)
            .env("SUDSUITE_TEST_KEY", &key)
            .env("SUDSUITE_TEST_UNINSTALL", format!("{key}\\Application"))
            .env("SUDSUITE_TEST_STORE", "1")
            .output()
            .unwrap();
        let text = String::from_utf8([output.stdout, output.stderr].concat()).unwrap();
        (output.status.code(), text)
    };
    let command = env!("CARGO_BIN_EXE_sudsuite");
    let window = env!("CARGO_BIN_EXE_sudsuite-fenetre");
    // Windows s'occupe des mises à jour, même depuis le dépôt.
    let (code, text) = run(command, &["update"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("Microsoft Store") && !text.contains("git pull"));
    // Rien n'est copié dans le profil, ni écrit dans le registre.
    for (program, arguments) in [
        (command, &["install"][..]),
        (command, &["uninstall"]),
        (window, &["--install"]),
        (window, &["--uninstall", "--quiet"]),
        (window, &["--uninstall", "--quiet", "--all"]),
    ] {
        let (code, text) = run(program, arguments);
        assert_eq!(code, Some(1), "{arguments:?} {text}");
        assert!(text.contains("Microsoft Store"), "{arguments:?} {text}");
    }
    assert!(!folder.path.join("Programs").exists() && !registry(&key).contains("Programs"));
}
