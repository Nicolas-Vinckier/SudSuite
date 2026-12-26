//! Tests des outils vidéo et audio ; sans FFmpeg, seul son absence est vérifiée.

mod common;

use std::path::Path;
use std::process::Command;

use common::{run, run_with, Folder};

/// Lance FFmpeg ou ffprobe ; `None` s'il n'est pas installé.
fn tool(name: &str, arguments: &str, path: &Path) -> Option<String> {
    let output = Command::new(name)
        .args(["-v", "error"])
        .args(arguments.split(' '))
        .arg(path)
        .output()
        .ok()?;
    assert!(output.status.success(), "{output:?}");
    Some(String::from_utf8(output.stdout).unwrap())
}

/// Codecs, largeur et hauteur des pistes.
fn streams(path: &Path) -> String {
    let arguments = "-show_entries stream=codec_name,width,height -of csv=p=0";
    let text = tool("ffprobe", arguments, path).unwrap();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn film(folder: &Folder, name: &str, codecs: &str) -> Option<String> {
    let path = folder.file(name, b"");
    let arguments = format!(
        "-y -f lavfi -i testsrc2=size=322x240:rate=10:duration=2 \
         -f lavfi -i sine=duration=2 {codecs}"
    );
    tool("ffmpeg", &arguments, &path).map(|_| path.display().to_string())
}

#[test]
fn ffmpeg_absent() {
    let folder = Folder::new("sans_ffmpeg");
    let path = folder.file("a.mp4", b"").display().to_string();
    let (code, text) = run_with(&["media", "video", &path], "", &[("PATH", "")]);
    // Un FFmpeg rangé dans Program Files reste trouvé.
    if text.contains("introuvable") {
        assert_eq!(code, Some(2));
        assert!(text.contains("winget install"), "{text}");
    }
}

#[test]
fn allegement_conversion_et_extraction() {
    let folder = Folder::new("video");
    let codecs = "-c:v libx264 -crf 5 -pix_fmt yuv420p -c:a aac -b:a 256k \
                  -metadata creation_time=2024-05-06T07:08:09Z";
    let Some(source) = film(&folder, "Été 1.mkv", codecs) else {
        return;
    };
    let shown = |name: &str| folder.path.join(name);

    let (code, text) = run(&["media", "video", &source], "3\n4\no\n");
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("Gain d'espace"), "{text}");
    // Une vidéo plus petite que la limite n'est pas agrandie.
    let light = shown("compressed/Été 1.mp4");
    assert_eq!(streams(&light), "h264,322,240 aac");

    // La date de prise de vue reste, pour trier ses vidéos ensuite.
    let arguments = "-show_entries format_tags=creation_time -of csv=p=0";
    let date = tool("ffprobe", arguments, &light).unwrap();
    assert!(date.starts_with("2024-05-06T07:08:09"), "{date}");

    // Déjà au bon codec : les pistes sont recopiées.
    let (code, text) = run(&["media", "transcode", &source], "1\no\n");
    assert_eq!(code, Some(0), "{text}");
    assert_eq!(streams(&shown("converted/Été 1.mp4")), "h264,322,240 aac");
    let (_, text) = run(&["media", "transcode", &source], "1\no\n");
    assert!(text.contains("Fichiers ignorés : 1"), "{text}");

    // Un MP4 que peu d'appareils savent lire est converti, pas ignoré.
    let rare = film(
        &folder,
        "rare/a.mp4",
        "-c:v libx265 -x265-params log-level=none",
    )
    .unwrap();
    let (code, text) = run(&["media", "transcode", &rare], "1\no\n");
    assert_eq!(code, Some(0), "{text}");
    assert!(streams(&shown("rare/converted/a.mp4")).starts_with("h264"));

    let (code, text) = run(&["media", "sound", &source], "1\no\n");
    assert_eq!(code, Some(0), "{text}");
    let song = shown("audio/Été 1.mp3");
    assert_eq!(streams(&song), "mp3");

    // Un son n'a pas d'image, et un fichier quelconque n'est pas une vidéo.
    let song = song.display().to_string();
    let (code, text) = run(&["media", "transcode", &song], "1\no\n");
    assert_eq!(code, Some(1));
    assert!(text.contains("Pas d'image"), "{text}");
    let fake = folder.file("faux/a.mp4", b"texte").display().to_string();
    let (code, text) = run(&["media", "sound", &fake], "1\no\n");
    assert_eq!(code, Some(1));
    assert!(text.contains("illisible"), "{text}");
    assert_eq!(
        std::fs::read_dir(shown("faux/audio")).unwrap().count(),
        0,
        "aucun reste"
    );
}
