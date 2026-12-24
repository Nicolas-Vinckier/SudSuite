//! Tests de la commande SudGit Sync sur de vrais dépôts locaux.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{run_with, Folder};

// Aucun réglage Git personnel ni accès réseau.
const VARIABLES: [(&str, &str); 7] = [
    ("GIT_AUTHOR_NAME", "Tests SudGit"),
    ("GIT_AUTHOR_EMAIL", "tests@example.invalid"),
    ("GIT_COMMITTER_NAME", "Tests SudGit"),
    ("GIT_COMMITTER_EMAIL", "tests@example.invalid"),
    (
        "GIT_CONFIG_GLOBAL",
        if cfg!(windows) { "nul" } else { "/dev/null" },
    ),
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_ALLOW_PROTOCOL", "file"),
];

struct Case {
    folder: Folder,
    seed: PathBuf,
    local: PathBuf,
}

impl Case {
    fn new(name: &str) -> Self {
        let folder = Folder::new(name);
        let (seed, local) = (folder.path.join("source"), folder.path.join("copie locale"));
        folder.file("source/initial.txt", b"initial");
        git(&seed, &["init", "-q", "-b", "main"]);
        commit(&seed);
        git(
            &folder.path,
            &[
                "clone",
                "-q",
                seed.to_str().unwrap(),
                local.to_str().unwrap(),
            ],
        );
        Case {
            folder,
            seed,
            local,
        }
    }

    fn advance_remote(&self) -> String {
        fs::write(self.seed.join("distant.txt"), "mise à jour").unwrap();
        commit(&self.seed);
        git(&self.seed, &["rev-parse", "HEAD"])
    }

    fn run(&self, answers: &str) -> (Option<i32>, String) {
        let data = self.folder.path.join("données");
        let mut variables = VARIABLES.to_vec();
        variables.push(("SUDSUITE_DATA_DIR", data.to_str().unwrap()));
        run_with(&["git", "git"], answers, &variables)
    }

    fn sync(&self, branch: &str) -> String {
        self.configure(&[(&self.local, branch)]);
        self.run("1\n0\n").1
    }

    fn configure(&self, repos: &[(&Path, &str)]) {
        let repos: Vec<_> = repos
            .iter()
            .map(|(path, branch)| serde_json::json!({"chemin": path, "branche": branch}))
            .collect();
        let config = serde_json::json!({"depots": repos}).to_string();
        self.folder
            .file("données/SudGit/sud_git_config.json", config.as_bytes());
    }

    fn config(&self) -> serde_json::Value {
        let path = self.folder.path.join("données/SudGit/sud_git_config.json");
        serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
    }
}

fn git(folder: &Path, arguments: &[&str]) -> String {
    let output = Command::new("git")
        .args(arguments)
        .current_dir(folder)
        .envs(VARIABLES)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn commit(folder: &Path) {
    git(folder, &["add", "-A"]);
    git(folder, &["commit", "-q", "-m", "Mise à jour"]);
}

#[test]
fn travail_en_cours_et_stash_personnel_restaures() {
    let case = Case::new("git_travail");
    let local = &case.local;
    git(local, &["checkout", "-q", "-b", "travail"]);
    fs::write(local.join("autre.txt"), "").unwrap();
    git(
        local,
        &["stash", "push", "-q", "-u", "-m", "stash personnel"],
    );
    let stashes = git(local, &["stash", "list"]);
    fs::write(local.join("initial.txt"), "index").unwrap();
    git(local, &["add", "initial.txt"]);
    fs::write(local.join("initial.txt"), "travail").unwrap();
    fs::write(local.join("brouillon.txt"), "").unwrap();
    let status = git(local, &["status", "--porcelain"]);
    let remote = case.advance_remote();

    let text = case.sync("");
    assert!(text.contains("mis à jour : 1"), "{text}");
    assert_eq!(git(local, &["rev-parse", "main"]), remote);
    assert_eq!(git(local, &["branch", "--show-current"]), "travail");
    assert_eq!(git(local, &["status", "--porcelain"]), status);
    assert_eq!(
        fs::read_to_string(local.join("initial.txt")).unwrap(),
        "travail"
    );
    assert_eq!(git(local, &["stash", "list"]), stashes);
    assert!(case.sync("").contains("déjà à jour"));
}

#[test]
fn commit_detache_restaure() {
    let case = Case::new("git_detache");
    let initial = git(&case.local, &["rev-parse", "HEAD"]);
    git(&case.local, &["checkout", "-q", "--detach"]);
    fs::write(case.local.join("brouillon.txt"), "").unwrap();
    let remote = case.advance_remote();
    let text = case.sync("main");
    assert!(text.contains("mis à jour : 1"), "{text}");
    assert_eq!(git(&case.local, &["rev-parse", "main"]), remote);
    assert_eq!(git(&case.local, &["rev-parse", "HEAD"]), initial);
    assert_eq!(git(&case.local, &["branch", "--show-current"]), "");
    assert!(case.local.join("brouillon.txt").exists());
}

#[test]
fn echecs_sans_perte_de_modifications() {
    let case = Case::new("git_echecs");
    let local = &case.local;
    let untouched = || {
        assert_eq!(git(local, &["branch", "--show-current"]), "main");
        assert_eq!(
            fs::read_to_string(local.join("initial.txt")).unwrap(),
            "modifié"
        );
        assert_eq!(git(local, &["stash", "list"]), "");
    };
    fs::write(local.join("initial.txt"), "modifié").unwrap();
    // Branche cible inexistante : le checkout échoue.
    let text = case.sync("absente");
    assert!(
        text.contains("Erreur lors du checkout") && text.contains("ignorés  : 1"),
        "{text}"
    );
    untouched();
    // Historiques divergents : le pull échoue.
    fs::write(local.join("local.txt"), "x").unwrap();
    git(local, &["add", "local.txt"]);
    git(local, &["commit", "-q", "-m", "local"]);
    case.advance_remote();
    let text = case.sync("");
    assert!(text.contains("Erreur lors du pull"), "{text}");
    untouched();
    git(local, &["remote", "set-url", "origin", "inexistant"]);
    assert!(case.sync("").contains("Erreur de fetch"));
    untouched();
}

#[test]
fn conflit_garde_le_stash() {
    let case = Case::new("git_conflit");
    fs::write(case.local.join("initial.txt"), "travail").unwrap();
    fs::write(case.seed.join("initial.txt"), "distant").unwrap();
    commit(&case.seed);
    let text = case.sync("");
    assert!(
        text.contains("restent dans le stash") && text.contains("ignorés  : 1"),
        "{text}"
    );
    assert!(git(&case.local, &["stash", "list"]).contains("sudgit-stash-"));
}

#[test]
fn plusieurs_depots_et_branche_detectee() {
    let case = Case::new("git_plusieurs");
    case.advance_remote();
    // Sans branche désignée par le serveur, une branche locale habituelle est choisie.
    let alone = case.folder.path.join("seul");
    git(&case.folder.path, &["clone", "-q", "source", "seul"]);
    git(&alone, &["remote", "remove", "origin"]);
    git(&alone, &["branch", "SudBranch"]);
    case.configure(&[
        (&case.local, ""),
        (&case.folder.path.join("absent"), ""),
        (&alone, ""),
    ]);
    let (code, text) = case.run("1\n0\n");
    assert_eq!(code, Some(0));
    assert!(
        text.contains("non-Git ou inexistant")
            && text.contains("Branche cible : \x1b[96mSudBranch")
    );
    assert!(
        text.contains("mis à jour : 1") && text.contains("ignorés  : 2"),
        "{text}"
    );
    assert!(case.local.join("distant.txt").exists());
}

#[test]
fn menu_de_configuration() {
    let case = Case::new("git_menu");
    let (_, text) = case.run("1\nx\n3\n2\n4\n0\n0\n");
    for message in [
        "Aucun dépôt configuré",
        "Choix invalide",
        "à supprimer",
        "à modifier",
    ] {
        assert!(text.contains(message), "{message} : {text}");
    }
    let (local, parent) = (case.local.display(), case.folder.path.display());
    let answers = format!(
        "3\n1\n\"{local}\"\n\n1\n{local}\nune-branche-vraiment-longue\n4\n1\n  develop  \n5\n2\n6\n-3\n7\n\
         3\n{parent}\n2\n9\n2\nabc\n1\n{parent}\nn\n1\n{parent}/absent\n0\n0\n"
    );
    let (code, text) = case.run(&answers);
    assert_eq!(code, Some(0), "{text}");
    for message in [
        "déjà configuré",
        "(auto)",
        "une-branche-vra...",
        "[OK]",
        "Scan terminé",
        "Numéro invalide",
        "Entrée invalide",
        "n'existe pas",
    ] {
        assert!(text.contains(message), "{message} : {text}");
    }
    let config = case.config();
    assert_eq!(
        (&config["intervalle"], &config["parallelisme"]),
        (&10.into(), &1.into())
    );
    assert_eq!(config["use_emojis"], false);
    assert_eq!(config["depots"][0]["branche"], "develop");
    assert_eq!(config["depots"].as_array().unwrap().len(), 2);

    // Une liste illisible n'est jamais écrasée.
    case.folder.file("données/SudGit/sud_git_config.json", b"{");
    let (code, text) = case.run("3\n0\n");
    assert_eq!(code, Some(1));
    assert!(text.contains("Configuration illisible"));
}
