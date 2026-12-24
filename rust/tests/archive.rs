//! Tests de la commande Sud Archive.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::{Duration, SystemTime};

use common::{run, Folder};
use zip::write::SimpleFileOptions;

fn archive(arguments: &[&str]) -> (Option<i32>, String) {
    run(&[&["media", "archive"], arguments].concat(), "")
}

fn tree(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    fn visit(root: &Path, folder: &Path, files: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                visit(root, &path, files);
            } else {
                let name = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .replace('\\', "/");
                files.insert(name, fs::read(path).unwrap());
            }
        }
    }
    let mut files = BTreeMap::new();
    visit(folder, folder, &mut files);
    files
}

#[test]
fn aller_retour_des_trois_modes() {
    let folder = Folder::new("archive_modes");
    let long = format!("sous dossier/{}/é.txt", "long".repeat(30));
    folder.file("source/a.txt", &b"bonjour ".repeat(5000));
    folder.file("source/vide", b"");
    folder.file(&format!("source/{long}"), "accentué".as_bytes());
    folder.file("source/node_modules/x", b"ignore");
    let date = SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    let file = fs::File::options()
        .write(true)
        .open(folder.path.join("source/a.txt"))
        .unwrap();
    file.set_modified(date).unwrap();
    let mut expected = tree(&folder.path.join("source"));
    expected.remove("node_modules/x");
    let source = folder.path.join("source");
    for (mode, name) in [("1", "a.zip"), ("2", "b.zip"), ("3", "c.tar.xz")] {
        let output = folder.path.join("sorties").join(name);
        let (source, output) = (source.to_str().unwrap(), output.to_str().unwrap());
        let (code, text) = archive(&["-i", source, "-m", mode, "-o", output, "--verify", "full"]);
        assert_eq!(code, Some(0), "{text}");
        assert!(
            text.contains("Gain d'espace") && text.contains("Fichiers            : 3"),
            "{text}"
        );
    }
    // Toutes les archives du dossier, puis une seconde fois sans doublon.
    let (sorties, extraits) = (folder.path.join("sorties"), folder.path.join("extraits"));
    let arguments = [
        "-d",
        "-i",
        sorties.to_str().unwrap(),
        "-o",
        extraits.to_str().unwrap(),
    ];
    let (code, text) = archive(&arguments);
    assert_eq!(code, Some(0), "{text}");
    for name in ["a", "b", "c"] {
        assert_eq!(tree(&extraits.join(name)), expected);
        let modified = fs::metadata(extraits.join(name).join("a.txt"))
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(modified, date);
    }
    let (_, text) = archive(&arguments);
    assert_eq!(
        text.matches("Déjà extraite à l'identique").count(),
        2,
        "{text}"
    );
    assert!(text.contains("Fichiers identiques : 3") && text.contains("Nouveaux fichiers   : 0"));
    assert_eq!(fs::read_dir(&extraits).unwrap().count(), 3);
}

#[test]
fn conflits_et_archives_dangereuses() {
    let folder = Folder::new("archive_conflits");
    let write = |name: &str, entries: &[(&str, &str)]| {
        let mut writer = zip::ZipWriter::new(fs::File::create(folder.path.join(name)).unwrap());
        for (name, content) in entries {
            writer
                .start_file(*name, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(content.as_bytes()).unwrap();
        }
        writer
    };
    let options = SimpleFileOptions::default();
    write(
        "bon.zip",
        &[("même", "x"), ("autre", "nouveau"), ("s/neuf", "n")],
    )
    .finish()
    .unwrap();
    write("sortie.zip", &[("ok", "x"), ("../évadé", "x")])
        .finish()
        .unwrap();
    let mut link = write("lien.zip", &[("ok", "x")]);
    link.add_symlink("lien", "/etc/passwd", options).unwrap();
    link.finish().unwrap();
    folder.file("abîmé.tar.xz", b"\xfd7zXZ\x00tronque");
    // Les fichiers en attente d'écriture ne masquent pas un chemin dangereux.
    let mut tar = tar::Builder::new(liblzma::write::XzEncoder::new(Vec::new(), 1));
    for name in ["ok", "évadé"] {
        let mut header = tar::Header::new_gnu();
        header.set_size(1);
        header.set_mode(0o644);
        let raw = if name == "ok" { "ok" } else { "../évadé" };
        header.as_old_mut().name[..raw.len()].copy_from_slice(raw.as_bytes());
        header.set_cksum();
        tar.append(&header, &b"x"[..]).unwrap();
    }
    folder.file(
        "évasion.tar.xz",
        &tar.into_inner().unwrap().finish().unwrap(),
    );
    folder.file("bon/même", b"x");
    folder.file("bon/autre", b"ancien");
    let path = folder.path.to_str().unwrap();
    let (code, text) = archive(&["-d", "-i", path]);
    assert_eq!(code, Some(1), "{text}");
    assert!(
        text.matches("Chemin dangereux").count() == 2 && text.contains("Lien refusé"),
        "{text}"
    );
    assert!(
        text.contains("Archives traitées   : 1/5") && text.contains("renommés   : 1"),
        "{text}"
    );
    let read = |name: &str| fs::read_to_string(folder.path.join(name)).unwrap();
    assert_eq!(
        (read("bon/autre"), read("bon/autre_2")),
        ("ancien".into(), "nouveau".into())
    );
    assert_eq!(read("bon/s/neuf"), "n");
    assert!(!folder.path.parent().unwrap().join("évadé").exists());
    // Cinq archives et le dossier extrait : rien d'autre ne reste.
    assert_eq!(fs::read_dir(&folder.path).unwrap().count(), 6);
}

#[test]
fn plusieurs_dossiers_et_exclusions() {
    let folder = Folder::new("archive_lot");
    for name in [
        "x/docs/a.txt",
        "x/docs/a.log",
        "y/Docs/b.txt",
        "y/Docs/prive/c.txt",
    ] {
        folder.file(name, name.as_bytes());
    }
    let path = |name: &str| folder.path.join(name).to_str().unwrap().to_string();
    let (first, second, output) = (path("x/docs"), path("y/Docs"), path("tout.zip"));
    let (code, text) = archive(&[
        "-i",
        &first,
        &second,
        "-m",
        "1",
        "-o",
        &output,
        "--batch-archive",
        "single",
        "--exclude-ext",
        ".log",
        "--exclude-folder",
        "Prive",
    ]);
    assert_eq!(code, Some(0), "{text}");
    assert_eq!(archive(&["-i", &output]).0, Some(0));
    let names: Vec<_> = tree(&folder.path.join("tout")).into_keys().collect();
    assert_eq!(names, ["Docs_2/b.txt", "docs/a.txt"]);

    let answers = format!("1\n\"{first}\" \"{second}\"\n1\n2\n{}\n", path("séparées"));
    let (code, text) = run(&["media", "archive"], &answers);
    assert_eq!(code, Some(0), "{text}");
    assert_eq!(
        fs::read_dir(folder.path.join("séparées")).unwrap().count(),
        2
    );
    let answers = format!("2\n{}\nn\n", path("x"));
    assert!(run(&["media", "archive"], &answers)
        .1
        .contains("Aucune archive (.zip"));
    for invalid in [
        "9\n".to_string(),
        format!("1\n{first}\n9\n"),
        "1\nabsent\n".into(),
        format!("2\n{}\n", path("x/docs/a.txt")),
    ] {
        assert_eq!(run(&["media", "archive"], &invalid).0, Some(2));
    }
}
