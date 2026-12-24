//! Tests de la commande Sud Vault Sync.

mod common;

use std::fs;

use common::{run_with, Folder};

fn run(folder: &Folder, answers: &str) -> (Option<i32>, String) {
    // Jamais la clé réelle de l'utilisateur ; sans nom, les droits ne changent pas.
    let key = folder.path.join("clés/test.key");
    let variables = [("SUDSUITE_KEY", key.to_str().unwrap()), ("USERNAME", "")];
    run_with(&["security", "vault"], answers, &variables)
}

#[test]
fn menu_chiffrement_et_dechiffrement() {
    let folder = Folder::new("vault_menu");
    let path = |name: &str| folder.path.join(name).display().to_string();
    folder.file("local/sous/secret.txt", "très secret".as_bytes());
    folder.file("local/vide", b"");
    let (local, cloud, restored) = (path("local"), path("cloud"), path("restauré"));

    let (code, text) = run(&folder, "n\n");
    assert_eq!(code, Some(1), "{text}");
    assert!(!folder.path.join("clés").exists());

    let answers =
        format!("o\nx\n1\n{local}\n\"{cloud}\"\n1\n{local}\n{local}\n2\n{cloud}\n{restored}\n0\n");
    let (code, text) = run(&folder, &answers);
    assert_eq!(code, Some(0), "{text}");
    for message in [
        "Nouvelle clé",
        "Option invalide",
        "Fichiers traités : 2",
        "imbriqués",
        "Au revoir",
    ] {
        assert!(text.contains(message), "{message} : {text}");
    }
    let encrypted = fs::read(folder.path.join("cloud/sous/secret.txt.sud")).unwrap();
    assert!(encrypted.starts_with(b"SUDVAULT1\n"));
    assert_eq!(
        fs::read_to_string(folder.path.join("restauré/sous/secret.txt")).unwrap(),
        "très secret"
    );
    assert_eq!(fs::read(folder.path.join("restauré/vide")).unwrap(), b"");

    // La clé existante est reprise ; un fichier corrompu n'empêche pas les autres.
    folder.file("cloud/corrompu.sud", b"invalide");
    let (_, text) = run(
        &folder,
        &format!(
            "2\n{cloud}\n{}\n1\n{}\n{cloud}\n",
            path("bis"),
            path("absent")
        ),
    );
    assert!(
        text.contains("Clé de chiffrement chargée") && text.contains("non reconnu"),
        "{text}"
    );
    assert!(
        text.contains("Fichiers non traités : 1") && text.contains("Dossier local introuvable")
    );
    assert!(folder.path.join("bis/vide").exists() && !folder.path.join("bis/corrompu").exists());
}
