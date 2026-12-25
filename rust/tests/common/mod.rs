//! Dossier temporaire et lancement du programme compilé.
#![allow(dead_code)]

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub struct Folder {
    pub path: PathBuf,
}

impl Folder {
    pub fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("sudsuite_{name}_{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Folder { path }
    }

    pub fn file(&self, name: &str, content: &[u8]) -> PathBuf {
        let path = self.path.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// JPEG minimal, pris le 14 juillet 2019 à 15:30:05.
pub const DATED: &[u8] = b"\xff\xd8\xff\xe1\x00\x42Exif\0\0MM\0\x2a\0\0\0\x08\
    \0\x01\x87\x69\0\x04\0\0\0\x01\0\0\0\x1a\0\0\0\0\
    \0\x01\x90\x03\0\x02\0\0\0\x14\0\0\0\x2c\0\0\0\0\
    2019:07:14 15:30:05\0\xff\xd9";

/// Lance `sudsuite` avec `input` comme saisie ; renvoie le code et la sortie.
pub fn run(arguments: &[&str], input: &str) -> (Option<i32>, String) {
    run_with(arguments, input, &[])
}

/// Comme `run`, avec des variables d'environnement supplémentaires.
pub fn run_with(
    arguments: &[&str],
    input: &str,
    variables: &[(&str, &str)],
) -> (Option<i32>, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_sudsuite"))
        .args(arguments)
        .envs(variables.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    let output = child.wait_with_output().unwrap();
    let text = [output.stdout, output.stderr].concat();
    (output.status.code(), String::from_utf8(text).unwrap())
}
