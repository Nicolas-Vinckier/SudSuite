//! Chiffrement par blocs, compatible avec les fichiers de la version Python.
//!
//! Un fichier `.sud` contient l'en-tête `MAGIC` puis des jetons Fernet précédés
//! de leur longueur (4 octets, gros-boutiste). Chaque bloc clair commence par
//! son numéro (8 octets) et un drapeau « dernier bloc » : une suppression, un
//! échange ou une troncature est donc détecté.

use std::env;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use fernet::Fernet;

use crate::core::files::{atomic_write_with, expand_user};
use crate::core::process::command;

const MAGIC: &[u8] = b"SUDVAULT1\n";
const CHUNK_SIZE: usize = 4 * 1024 * 1024;
/// Un jeton occupe environ 4/3 de son bloc ; au-delà, la longueur est altérée.
const MAX_TOKEN: usize = 64 * 1024 * 1024;
const BLOCK_HEADER: usize = 9;

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// Variable `SUDSUITE_KEY`, sinon `~/.sudsuite/sudsuite.key`.
pub fn key_path() -> PathBuf {
    match env::var("SUDSUITE_KEY") {
        Ok(path) if !path.is_empty() => expand_user(&path),
        _ => expand_user("~/.sudsuite/sudsuite.key"),
    }
}

/// Clé existante, ou `None` si le fichier est absent.
pub fn load_key(path: &Path) -> io::Result<Option<Fernet>> {
    let text = match fs::read_to_string(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        text => text?,
    };
    Fernet::new(text.trim())
        .map(Some)
        .ok_or_else(|| invalid(&format!("Clé invalide dans {}", path.display())))
}

/// Réserve le fichier à l'utilisateur courant.
fn restrict_permissions(path: &Path) {
    if cfg!(windows) {
        if let Ok(user) = env::var("USERNAME") {
            if !user.is_empty() {
                let _ = command("icacls")
                    .arg(path)
                    .args(["/inheritance:r", "/grant:r", &format!("{user}:F")])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
    }
}

pub fn create_key(path: &Path) -> io::Result<Fernet> {
    if path.symlink_metadata().is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("Une clé existe déjà : {}", path.display()),
        ));
    }
    let key = Fernet::generate_key();
    write_key(path, &key)?;
    Fernet::new(&key).ok_or_else(|| invalid("Clé générée invalide."))
}

/// Écrit une clé, lisible par l'utilisateur seul.
pub fn write_key(path: &Path, key: &str) -> io::Result<()> {
    atomic_write_with(path, |file| -> io::Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
        }
        file.write_all(key.as_bytes())
    })?;
    restrict_permissions(path);
    Ok(())
}

/// Lit jusqu'à `size` octets ; moins seulement à la fin du fichier.
fn read_chunk(reader: &mut impl Read, size: usize) -> io::Result<Vec<u8>> {
    let mut data = Vec::with_capacity(size);
    reader.by_ref().take(size as u64).read_to_end(&mut data)?;
    Ok(data)
}

fn read_exact(reader: &mut impl Read, size: usize) -> io::Result<Vec<u8>> {
    let data = read_chunk(reader, size)?;
    if data.len() == size {
        Ok(data)
    } else {
        Err(invalid("Fichier chiffré tronqué."))
    }
}

fn encrypt_stream(
    key: &Fernet,
    mut input: impl Read,
    output: &mut impl Write,
    chunk: usize,
) -> io::Result<()> {
    output.write_all(MAGIC)?;
    let mut current = read_chunk(&mut input, chunk)?;
    for index in 0_u64.. {
        let following = read_chunk(&mut input, chunk)?;
        let last = following.is_empty();
        let mut block = Vec::with_capacity(BLOCK_HEADER + current.len());
        block.extend(index.to_be_bytes());
        block.push(u8::from(last));
        block.append(&mut current);
        let token = key.encrypt(&block);
        output.write_all(&(token.len() as u32).to_be_bytes())?;
        output.write_all(token.as_bytes())?;
        if last {
            break;
        }
        current = following;
    }
    Ok(())
}

fn decrypt_stream(key: &Fernet, mut input: impl Read, output: &mut impl Write) -> io::Result<()> {
    if read_chunk(&mut input, MAGIC.len())? != MAGIC {
        return Err(invalid("Format de fichier chiffré non reconnu."));
    }
    for expected in 0_u64.. {
        let length = read_exact(&mut input, 4)?;
        let length = length
            .iter()
            .fold(0, |total, byte| (total << 8) | usize::from(*byte));
        if length > MAX_TOKEN {
            return Err(invalid("Clé incorrecte ou fichier altéré."));
        }
        let token = read_exact(&mut input, length)?;
        let plain = std::str::from_utf8(&token)
            .ok()
            .and_then(|token| key.decrypt(token).ok())
            .ok_or_else(|| invalid("Clé incorrecte ou fichier altéré."))?;
        let (index, last, data) = match plain.split_first_chunk::<8>() {
            Some((index, [last @ (0 | 1), data @ ..])) => (u64::from_be_bytes(*index), *last, data),
            _ => return Err(invalid("En-tête de bloc invalide.")),
        };
        if index != expected {
            return Err(invalid("Blocs chiffrés manquants ou réordonnés."));
        }
        output.write_all(data)?;
        if last == 1 {
            if !read_chunk(&mut input, 1)?.is_empty() {
                return Err(invalid("Données inattendues après le dernier bloc."));
            }
            break;
        }
    }
    Ok(())
}

/// Chiffre `source` d'un coup vers `target` ; renvoie la taille écrite.
pub fn encrypt_file(key: &Fernet, source: &Path, target: &Path) -> io::Result<u64> {
    let input = File::open(source)?;
    atomic_write_with(target, |output| {
        encrypt_stream(key, input, output, CHUNK_SIZE)
    })?;
    Ok(fs::metadata(target)?.len())
}

/// Déchiffre `source` ; en cas d'erreur, `target` reste inchangé.
pub fn decrypt_file(key: &Fernet, source: &Path, target: &Path) -> io::Result<u64> {
    let input = File::open(source)?;
    atomic_write_with(target, |output| decrypt_stream(key, input, output))?;
    Ok(fs::metadata(target)?.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Clé publique réservée aux tests.
    const TEST_KEY: &str = "c3Vkc3VpdGUtdGVzdHMtc2V1bGVtZW50LTAwMDAwMDA=";
    const PYTHON_FILE: &[u8] = include_bytes!("../../../tests/data/python.sud");
    const CLEAR_FILE: &[u8] = include_bytes!("../../../tests/data/clair.txt");

    fn key() -> Fernet {
        Fernet::new(TEST_KEY).unwrap()
    }

    fn decrypt(data: &[u8]) -> Result<Vec<u8>, String> {
        let mut output = Vec::new();
        decrypt_stream(&key(), data, &mut output)
            .map(|()| output)
            .map_err(|error| error.to_string())
    }

    fn frame(block: &[u8]) -> Vec<u8> {
        let token = key().encrypt(block);
        [&(token.len() as u32).to_be_bytes(), token.as_bytes()].concat()
    }

    #[test]
    fn fichier_chiffre_par_python_lisible() {
        assert_eq!(decrypt(PYTHON_FILE).unwrap(), CLEAR_FILE);
    }

    #[test]
    fn aller_retour_selon_la_taille() {
        for size in [0, 7, 100, 300, 301] {
            let data: Vec<u8> = (0..size).map(|value| value as u8).collect();
            let mut encrypted = Vec::new();
            encrypt_stream(&key(), &data[..], &mut encrypted, 100).unwrap();
            assert!(encrypted.starts_with(MAGIC));
            assert_eq!(decrypt(&encrypted).unwrap(), data, "{size}");
        }
    }

    #[test]
    fn alterations_detectees() {
        let block =
            |index: u64, last: u8| frame(&[&index.to_be_bytes()[..], &[last], b"x"].concat());
        let file = |blocks: &[Vec<u8>]| [MAGIC, &blocks.concat()].concat();
        assert_eq!(decrypt(&file(&[block(0, 0), block(1, 1)])).unwrap(), b"xx");
        for (data, message) in [
            (b"pas un fichier".to_vec(), "non reconnu"),
            (file(&[block(0, 0)]), "tronqué"),
            (file(&[block(0, 1), b"reste".to_vec()]), "inattendues"),
            (file(&[block(1, 1)]), "réordonnés"),
            (file(&[block(0, 0), block(0, 1)]), "réordonnés"),
            (file(&[frame(b"")]), "En-tête"),
            (file(&[block(0, 2)]), "En-tête"),
            (file(&[vec![255; 40]]), "altéré"),
            (PYTHON_FILE[..PYTHON_FILE.len() / 2].to_vec(), "tronqué"),
        ] {
            let error = decrypt(&data).unwrap_err();
            assert!(error.contains(message), "{message} : {error}");
        }
        let other = Fernet::new(&Fernet::generate_key()).unwrap();
        assert!(decrypt_stream(&other, PYTHON_FILE, &mut Vec::new()).is_err());
    }

    #[test]
    fn cle_creee_une_seule_fois_et_echec_sans_trace() {
        let folder = env::temp_dir().join(format!("sudsuite_cle_{}", std::process::id()));
        let path = folder.join("sous/test.key");
        assert!(load_key(&path).unwrap().is_none());
        let created = create_key(&path).unwrap();
        let loaded = load_key(&path).unwrap().unwrap();
        assert_eq!(loaded.decrypt(&created.encrypt(b"x")).unwrap(), b"x");
        assert!(create_key(&path).is_err());
        let (bad, target) = (folder.join("bad.sud"), folder.join("restauré"));
        fs::write(&bad, "invalide").unwrap();
        fs::write(&target, "précédent").unwrap();
        assert!(decrypt_file(&loaded, &bad, &target).is_err());
        assert!(load_key(&bad).is_err());
        assert_eq!(fs::read_to_string(&target).unwrap(), "précédent");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 3);
        fs::remove_dir_all(folder).unwrap();
    }
}
