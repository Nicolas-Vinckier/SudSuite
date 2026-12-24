//! Lecture et réécriture de l'archive d'un DOCX, relations comprises.

use std::collections::{HashMap, HashSet};
use std::io::{self, Cursor, Read, Write};

use roxmltree::Document;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::pictures::{Action, Change};

const CONTENT_TYPES: &str = "[Content_Types].xml";
const JPEG: &str = "image/jpeg";

struct Entry {
    name: String,
    data: Vec<u8>,
    options: SimpleFileOptions,
}

pub struct Package {
    entries: Vec<Entry>,
    /// Relations déjà cassées dans l'original, que Word ignore.
    broken: usize,
}

fn error(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn read_entries(data: &[u8]) -> io::Result<Vec<Entry>> {
    let invalid = |detail| error(format!("Archive DOCX invalide : {detail}"));
    let mut archive =
        ZipArchive::new(Cursor::new(data)).map_err(|error| invalid(error.to_string()))?;
    (0..archive.len())
        .map(|index| {
            let mut file = archive
                .by_index(index)
                .map_err(|error| invalid(error.to_string()))?;
            let name = file
                .name()
                .map_err(|error| invalid(error.to_string()))?
                .into_owned();
            let stored = file.compression() == CompressionMethod::Stored;
            let mut options = SimpleFileOptions::default().compression_method(if stored {
                CompressionMethod::Stored
            } else {
                CompressionMethod::Deflated
            });
            if !stored {
                options = options.compression_level(Some(9));
            }
            if let Some(date) = file.last_modified() {
                options = options.last_modified_time(date);
            }
            // La lecture complète vérifie aussi l'empreinte CRC.
            let mut data = Vec::new();
            file.read_to_end(&mut data)
                .map_err(|error| invalid(format!("{name} : {error}")))?;
            Ok(Entry {
                name,
                data,
                options,
            })
        })
        .collect()
}

fn parse<'a>(name: &str, data: &'a [u8]) -> io::Result<(&'a str, Document<'a>)> {
    let invalid = |detail: String| error(format!("XML invalide dans {name} : {detail}"));
    let text = std::str::from_utf8(data).map_err(|error| invalid(error.to_string()))?;
    let text = text.trim_start_matches('\u{feff}');
    let document = Document::parse(text).map_err(|error| invalid(error.to_string()))?;
    Ok((text, document))
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut result = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let code = text
            .get(index + 1..index + 3)
            .filter(|_| bytes[index] == b'%');
        if let Some(byte) = code.and_then(|code| u8::from_str_radix(code, 16).ok()) {
            result.push(byte);
            index += 3;
        } else {
            result.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&result).into_owned()
}

fn encode(name: &str) -> String {
    let mut result = String::new();
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            result.push(char::from(byte));
        } else {
            result += &format!("%{byte:02X}");
        }
    }
    result
}

/// Élément désigné par une relation, en minuscules ; `None` hors du document.
fn resolve(rels: &str, target: &str) -> Option<String> {
    let path = target.split(['?', '#']).next().unwrap_or_default();
    if path.is_empty() || path.contains(':') || path.starts_with("//") {
        return None;
    }
    let path = decode(path).replace('\\', "/");
    // `word/_rels/document.xml.rels` décrit les liens depuis `word/`.
    let base = rels.rsplit_once("_rels/").map_or("", |(base, _)| base);
    let full = path
        .strip_prefix('/')
        .map_or_else(|| format!("{base}{path}"), str::to_string);
    let mut parts = Vec::new();
    for part in full.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/").to_lowercase())
}

/// Liens internes d'un fichier de relations : position de l'attribut et cible.
fn targets<'a>(
    name: &'a str,
    document: &'a Document,
) -> impl Iterator<Item = (std::ops::Range<usize>, &'a str, String)> + 'a {
    document
        .descendants()
        .filter(|node| node.tag_name().name() == "Relationship")
        .filter(|node| {
            !node
                .attribute("TargetMode")
                .is_some_and(|mode| mode.eq_ignore_ascii_case("external"))
        })
        .filter_map(move |node| {
            let attribute = node.attribute_node("Target")?;
            let part = resolve(name, attribute.value())?;
            Some((attribute.range_value(), attribute.value(), part))
        })
}

fn is_rels(name: &str) -> bool {
    name.to_lowercase().ends_with(".rels")
}

/// Vérifie la structure et compte les relations internes cassées.
fn verify(entries: &[Entry]) -> io::Result<usize> {
    for required in [CONTENT_TYPES, "word/document.xml"] {
        let entry = entries
            .iter()
            .find(|entry| entry.name.eq_ignore_ascii_case(required));
        let entry = entry.ok_or_else(|| error(format!("DOCX invalide, il manque {required}")))?;
        parse(&entry.name, &entry.data)?;
    }
    let names: HashSet<String> = entries
        .iter()
        .map(|entry| entry.name.to_lowercase())
        .collect();
    let mut broken = 0;
    for entry in entries.iter().filter(|entry| is_rels(&entry.name)) {
        let (_, document) = parse(&entry.name, &entry.data)?;
        broken += targets(&entry.name, &document)
            .filter(|(_, _, part)| !names.contains(part))
            .count();
    }
    Ok(broken)
}

/// Remplace des portions du texte sans toucher au reste.
fn replace(text: &str, mut edits: Vec<(std::ops::Range<usize>, String)>) -> Vec<u8> {
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut text = text.to_string();
    for (range, value) in edits {
        text.replace_range(range, &value);
    }
    text.into_bytes()
}

fn update_relations(entry: &mut Entry, renamed: &HashMap<String, String>) -> io::Result<()> {
    let (text, document) = parse(&entry.name, &entry.data)?;
    let edits: Vec<_> = targets(&entry.name, &document)
        .filter_map(|(range, target, part)| {
            let file = renamed.get(&part)?.rsplit('/').next()?;
            // Seul le nom du fichier change ; le dossier reste écrit pareil.
            let path = target.split(['?', '#']).next()?;
            let folder = path.rfind(['/', '\\']).map_or("", |end| &path[..=end]);
            let rest = &target[path.len()..];
            let value = format!("{folder}{}{rest}", encode(file));
            Some((
                range,
                value
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('"', "&quot;"),
            ))
        })
        .collect();
    if !edits.is_empty() {
        entry.data = replace(text, edits);
    }
    Ok(())
}

fn update_content_types(entry: &mut Entry, renamed: &HashMap<String, String>) -> io::Result<()> {
    let (text, document) = parse(&entry.name, &entry.data)?;
    let mut edits = Vec::new();
    let mut known = false;
    let elements = || {
        document
            .root_element()
            .children()
            .filter(|node| node.is_element())
    };
    for node in elements() {
        match node.tag_name().name() {
            "Default" => {
                known |= node
                    .attribute("Extension")
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("jpg"));
            }
            "Override" => {
                let part = node.attribute_node("PartName");
                let kind = node.attribute_node("ContentType");
                if let (Some(part), Some(kind)) = (part, kind) {
                    let name = part.value().trim_start_matches('/').to_lowercase();
                    if let Some(new) = renamed.get(&name) {
                        edits.push((part.range_value(), format!("/{new}")));
                        edits.push((kind.range_value(), JPEG.to_string()));
                    }
                }
            }
            _ => {}
        }
    }
    if !known {
        let first = elements()
            .next()
            .ok_or_else(|| error("types de contenu vides"))?;
        let start = first.range().start;
        let tag = text[start + 1..]
            .split([' ', '/', '>', '\n', '\r', '\t'])
            .next();
        let prefix = tag
            .and_then(|tag| tag.split_once(':'))
            .map_or("", |(prefix, _)| prefix);
        let separator = if prefix.is_empty() { "" } else { ":" };
        edits.push((
            start..start,
            format!(r#"<{prefix}{separator}Default Extension="jpg" ContentType="{JPEG}"/>"#),
        ));
    }
    entry.data = replace(text, edits);
    Ok(())
}

impl Package {
    pub fn open(data: &[u8]) -> io::Result<Self> {
        let entries = read_entries(data)?;
        let broken = verify(&entries)?;
        Ok(Package { entries, broken })
    }

    pub fn media(&self) -> Vec<(String, Vec<u8>)> {
        self.entries
            .iter()
            .filter(|entry| {
                entry.name.to_lowercase().starts_with("word/media/") && !entry.name.ends_with('/')
            })
            .map(|entry| (entry.name.clone(), entry.data.clone()))
            .collect()
    }

    /// Applique les changements et renvoie la nouvelle archive, déjà vérifiée.
    pub fn rewrite(&mut self, changes: &[Change]) -> io::Result<Vec<u8>> {
        if self
            .entries
            .iter()
            .any(|entry| entry.name.starts_with("_xmlsignatures/"))
        {
            return Err(error(
                "Document signé : le modifier annulerait sa signature.",
            ));
        }
        let mut names: HashSet<String> = self
            .entries
            .iter()
            .map(|entry| entry.name.to_lowercase())
            .collect();
        let mut renamed = HashMap::new();
        for change in changes {
            let Some(entry) = self
                .entries
                .iter_mut()
                .find(|entry| entry.name == change.name)
            else {
                continue;
            };
            entry.data.clone_from(&change.data);
            if change.action == Action::PngToJpeg {
                let stem = change
                    .name
                    .rsplit_once('.')
                    .map_or(&*change.name, |(stem, _)| stem);
                let mut name = format!("{stem}.jpg");
                let mut index = 2;
                while !names.insert(name.to_lowercase()) {
                    name = format!("{stem}_optimized_{index}.jpg");
                    index += 1;
                }
                renamed.insert(change.name.to_lowercase(), name.clone());
                entry.name = name;
            }
        }
        if !renamed.is_empty() {
            for entry in &mut self.entries {
                if is_rels(&entry.name) {
                    update_relations(entry, &renamed)?;
                } else if entry.name.eq_ignore_ascii_case(CONTENT_TYPES) {
                    update_content_types(entry, &renamed)?;
                }
            }
        }

        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for entry in &self.entries {
            if entry.name.ends_with('/') {
                writer.add_directory(entry.name.as_str(), entry.options)?;
            } else {
                writer.start_file(entry.name.as_str(), entry.options)?;
                writer.write_all(&entry.data)?;
            }
        }
        let data = writer.finish()?.into_inner();
        if verify(&read_entries(&data)?)? > self.broken {
            return Err(error(
                "Une image du document optimisé n'est plus reliée au texte.",
            ));
        }
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cibles_des_relations() {
        let rels = "word/_rels/document.xml.rels";
        let resolve = |target| resolve(rels, target);
        assert_eq!(
            resolve("media/Image1.png").unwrap(),
            "word/media/image1.png"
        );
        assert_eq!(
            resolve("/word/media/a%20b.png").unwrap(),
            "word/media/a b.png"
        );
        assert_eq!(
            resolve("../customXml/item1.xml").unwrap(),
            "customxml/item1.xml"
        );
        for outside in ["../../x", "http://a/b.png", "#signet", "mailto:a@b.fr"] {
            assert_eq!(resolve(outside), None, "{outside}");
        }
    }
}
