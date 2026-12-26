//! Lecture et encodage par FFmpeg, installé à part.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use super::super::file_size;
use crate::core::files::{move_file, TemporaryFolder};
use crate::core::format::format_duration;
use crate::core::interrupt;
use crate::core::process;

const PROBE_TIMEOUT: Duration = Duration::from_secs(60);
/// Le H.264 courant exige des côtés pairs.
const EVEN: &str = "scale=trunc(iw/2)*2:trunc(ih/2)*2";

/// Perte acceptée pour alléger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    High,
    Medium,
    Low,
}

impl Quality {
    /// Facteur de qualité H.264 : plus bas, plus fidèle.
    fn crf(self) -> &'static str {
        match self {
            Quality::High => "23",
            Quality::Medium => "26",
            Quality::Low => "30",
        }
    }

    fn sound(self) -> &'static str {
        match self {
            Quality::High => "160k",
            Quality::Medium => "128k",
            Quality::Low => "96k",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// MP4 plus léger ; `side` limite le petit côté de l'image.
    Light {
        quality: Quality,
        side: Option<u32>,
    },
    LightSound(Quality),
    Mp4,
    Mkv,
    Webm,
    Mp3,
    M4a,
    Wav,
    Flac,
}

/// Contenu d'un fichier, d'après ffprobe.
#[derive(Debug, Default)]
struct Media {
    seconds: Option<f64>,
    /// Codec et format des pixels de la vidéo.
    video: Option<(String, String)>,
    /// Codec et nombre de canaux de chaque piste de son.
    sounds: Vec<(String, u64)>,
    /// Piste de la pochette d'un album.
    cover: Option<u64>,
}

impl Media {
    fn parse(data: &[u8]) -> Option<Self> {
        let data: Value = serde_json::from_slice(data).ok()?;
        let mut media = Media {
            seconds: data["format"]["duration"]
                .as_str()
                .and_then(|seconds| seconds.parse().ok()),
            ..Media::default()
        };
        for stream in data["streams"].as_array()? {
            let text = |key: &str| stream[key].as_str().unwrap_or_default().to_string();
            match &*text("codec_type") {
                "video" if stream["disposition"]["attached_pic"] == 1 => {
                    media.cover = media.cover.or(stream["index"].as_u64());
                }
                "video" if media.video.is_none() => {
                    media.video = Some((text("codec_name"), text("pix_fmt")));
                }
                "audio" => {
                    let channels = stream["channels"].as_u64().unwrap_or(2);
                    media.sounds.push((text("codec_name"), channels));
                }
                _ => {}
            }
        }
        Some(media)
    }

    /// Vrai si toutes les pistes de son sont dans un de ces formats.
    fn sounds_in(&self, codecs: &[&str]) -> bool {
        self.sounds
            .iter()
            .all(|(codec, _)| codecs.contains(&&**codec))
    }
}

impl Target {
    pub fn name(self) -> &'static str {
        match self {
            Target::Light { .. } | Target::Mp4 => "MP4",
            Target::LightSound(_) | Target::M4a => "M4A",
            Target::Mkv => "MKV",
            Target::Webm => "WebM",
            Target::Mp3 => "MP3",
            Target::Wav => "WAV",
            Target::Flac => "FLAC",
        }
    }

    pub fn extension(self) -> String {
        self.name().to_lowercase()
    }

    fn is_video(self) -> bool {
        matches!(
            self,
            Target::Light { .. } | Target::Mp4 | Target::Mkv | Target::Webm
        )
    }

    /// Vrai si la vidéo peut être recopiée telle quelle.
    fn keeps_video(self, (codec, pixels): &(String, String)) -> bool {
        match self {
            // Un MP4 doit s'ouvrir partout : ni HEVC, ni couleurs sur 10 bits.
            Target::Mp4 => codec == "h264" && matches!(&**pixels, "yuv420p" | "yuvj420p"),
            Target::Mkv => ["h264", "hevc", "vp8", "vp9", "av1"].contains(&&**codec),
            Target::Webm => ["vp8", "vp9", "av1"].contains(&&**codec),
            _ => false,
        }
    }

    /// Vrai si le son peut être recopié tel quel.
    fn keeps_sound(self, media: &Media) -> bool {
        media.sounds_in(match self {
            Target::Mp4 => &["aac", "mp3"],
            Target::Mkv => &["aac", "mp3", "opus", "vorbis", "flac", "ac3", "eac3"],
            Target::Webm => &["opus", "vorbis"],
            Target::Mp3 => &["mp3"],
            Target::M4a => &["aac", "alac"],
            Target::Flac => &["flac"],
            Target::Light { .. } | Target::LightSound(_) | Target::Wav => &[],
        })
    }

    /// Options d'encodage ; `copy` garde les pistes qui conviennent déjà.
    fn options(self, media: &Media, copy: bool) -> io::Result<Vec<String>> {
        let mut options: Vec<String> = Vec::new();
        let mut add = |text: &str| options.extend(text.split(' ').map(String::from));
        if self.is_video() {
            let Some(video) = &media.video else {
                return Err(io::Error::other(
                    "Pas d'image dans ce fichier : choisissez un format de son",
                ));
            };
            // Sous-titres et pistes de données ne passent pas d'un format à l'autre.
            add("-map 0:V:0 -map 0:a?");
            match self {
                _ if copy && self.keeps_video(video) => add("-c:v copy"),
                Target::Webm => {
                    add("-c:v libvpx-vp9 -crf 32 -b:v 0 -deadline good -cpu-used 4 -row-mt 1");
                    add("-pix_fmt yuv420p");
                }
                Target::Light { quality, side } => {
                    let scale = side.map_or(EVEN.into(), |side| {
                        let short = |length| format!("trunc(min({length},{side})/2)*2");
                        format!(
                            "scale=w='if(gt(iw,ih),-2,{})':h='if(gt(iw,ih),{},-2)'",
                            short("iw"),
                            short("ih")
                        )
                    });
                    add(&format!("-vf {scale} -c:v libx264 -crf {}", quality.crf()));
                    add("-pix_fmt yuv420p");
                }
                _ => add(&format!("-vf {EVEN} -c:v libx264 -crf 20 -pix_fmt yuv420p")),
            }
        } else {
            if media.sounds.is_empty() {
                return Err(io::Error::other("Pas de son dans ce fichier"));
            }
            add("-map 0:a:0");
            let cover = media.cover.filter(|_| self != Target::Wav);
            if let Some(index) = cover {
                add(&format!(
                    "-map 0:{index} -c:v copy -disposition:v attached_pic"
                ));
            }
        }
        let surround = media.sounds.iter().any(|(_, channels)| *channels > 2);
        match self {
            _ if copy && self.keeps_sound(media) => add("-c:a copy"),
            Target::Light { quality, .. } | Target::LightSound(quality) => {
                add(&format!("-c:a aac -b:a {}", quality.sound()));
                if surround {
                    add("-ac 2");
                }
            }
            Target::Mp4 | Target::Mkv | Target::M4a => add("-c:a aac -b:a 192k"),
            Target::Webm => {
                add("-c:a libopus -b:a 128k");
                // Opus refuse certaines dispositions de haut-parleurs.
                if surround {
                    add("-ac 2");
                }
            }
            Target::Mp3 => add("-c:a libmp3lame -q:a 2"),
            Target::Wav => add("-c:a pcm_s16le"),
            Target::Flac => {
                add("-c:a flac");
                // Un son déjà compressé n'a rien à gagner à plus de 16 bits.
                let exact = |codec: &str| codec.starts_with("pcm") || codec == "alac";
                if !media.sounds.iter().all(|(codec, _)| exact(codec)) {
                    add("-sample_fmt s16");
                }
            }
        }
        match self {
            Target::Light { .. } | Target::LightSound(_) | Target::Mp4 | Target::M4a => {
                add("-movflags +faststart");
            }
            // Windows ne lit pas les titres écrits dans une version plus récente.
            Target::Mp3 => add("-id3v2_version 3"),
            _ => {}
        }
        Ok(options)
    }
}

pub struct Engine {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
}

impl Engine {
    pub fn find() -> Option<Self> {
        let find = |name| process::find_program(&[name], &["ffmpeg\\bin"]);
        Some(Engine {
            ffmpeg: find("ffmpeg")?,
            ffprobe: find("ffprobe")?,
        })
    }

    fn probe(&self, path: &Path) -> io::Result<Media> {
        let output = process::run(
            process::command(&self.ffprobe)
                .args(["-v", "error", "-protocol_whitelist", "file"])
                .args(["-show_streams", "-show_format", "-of", "json"])
                .arg(path),
            PROBE_TIMEOUT,
        )?;
        let media = output
            .status
            .success()
            .then(|| Media::parse(&output.stdout));
        media
            .flatten()
            .ok_or_else(|| io::Error::other("Fichier illisible ou abîmé"))
    }

    /// Vrai si un fichier qui a déjà cette extension n'a rien à convertir : un
    /// MP4 peut contenir une vidéo que peu d'appareils savent lire.
    pub fn is_ready(&self, path: &Path, target: Target) -> io::Result<bool> {
        if !target.is_video() {
            return Ok(true);
        }
        let media = self.probe(path)?;
        let video = media.video.as_ref();
        Ok(video.is_none_or(|video| target.keeps_video(video)) && target.keeps_sound(&media))
    }

    /// Écrit `source` dans `output` ; `tell` reçoit la part déjà faite.
    fn encode(
        &self,
        source: &Path,
        media: &Media,
        output: &Path,
        options: &[String],
        tell: &(dyn Fn(f64) + Sync),
    ) -> io::Result<()> {
        let mut command = process::command(&self.ffmpeg);
        // Une fausse vidéo ne peut ainsi rien aller chercher sur Internet.
        command
            .args(["-hide_banner", "-nostdin", "-v", "error", "-nostats"])
            .args(["-progress", "pipe:1", "-protocol_whitelist", "file", "-i"])
            .arg(source)
            .args(options)
            .arg(output);
        let result = process::follow(&mut command, |line| {
            let done = line.strip_prefix("out_time_us=");
            let done = done.and_then(|time| time.parse::<f64>().ok());
            if let (Some(done), Some(seconds)) = (done, media.seconds) {
                tell((done / 1e6 / seconds.max(0.001)).clamp(0.0, 1.0));
            }
        });
        // Ctrl+C atteint aussi FFmpeg, qui peut s'arrêter le premier.
        if interrupt::requested() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Opération interrompue.",
            ));
        }
        let result = result?;
        if !result.status.success() {
            let detail = String::from_utf8_lossy(&result.stderr);
            let detail = detail.lines().find(|line| !line.trim().is_empty());
            let detail = detail.map_or_else(|| result.status.to_string(), String::from);
            return Err(io::Error::other(format!("Échec de FFmpeg : {detail}")));
        }
        Ok(())
    }

    /// Un fichier coupé est lu sans erreur, mais donne une vidéo trop courte.
    fn check(&self, media: &Media, output: &Path, target: Target) -> io::Result<()> {
        let made = self.probe(output)?;
        if let (true, Some(seconds)) = (target.is_video(), media.seconds) {
            let made = made.seconds.unwrap_or(0.0);
            if made < 0.95 * seconds - 1.0 {
                return Err(io::Error::other(format!(
                    "Fichier incomplet ou abîmé : {} lisibles sur {}",
                    format_duration(made),
                    format_duration(seconds)
                )));
            }
        }
        Ok(())
    }

    /// Convertit `source` et renvoie le poids obtenu. `accept` décide, d'après
    /// ce poids, si le résultat est gardé ; sinon rien n'est écrit.
    pub fn convert(
        &self,
        source: &Path,
        output: &Path,
        target: Target,
        accept: impl Fn(u64) -> bool,
        tell: &(dyn Fn(f64) + Sync),
    ) -> io::Result<Option<u64>> {
        let media = self.probe(source)?;
        let folder = output.parent().unwrap_or(output);
        let temporary = TemporaryFolder::new(folder)?;
        let made = temporary.path().join(format!("0.{}", target.extension()));
        let attempt = |copy| {
            let options = target.options(&media, copy)?;
            let mut all: Vec<String> = vec!["-y".into()];
            // Demandé ainsi, FFmpeg garde aussi la date de prise de vue.
            all.extend(["-map_metadata".into(), "0".into()]);
            all.extend(options);
            self.encode(source, &media, &made, &all, tell)?;
            self.check(&media, &made, target)
        };
        attempt(true).or_else(|error| {
            // Certaines pistes ne supportent pas la recopie : elles sont réencodées.
            let copied = target
                .options(&media, true)
                .is_ok_and(|options| options.iter().any(|option| option == "copy"));
            if copied && error.kind() != io::ErrorKind::Interrupted {
                attempt(false)
            } else {
                Err(error)
            }
        })?;
        let size = file_size(&made)?;
        if !accept(size) {
            return Ok(None);
        }
        move_file(&made, output)?;
        Ok(Some(size))
    }
}

/// Vrai si FFmpeg est utilisable sur ce PC.
pub fn is_available() -> bool {
    Engine::find().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn media(video: Option<(&str, &str)>, sounds: &[(&str, u64)]) -> Media {
        Media {
            seconds: Some(10.0),
            video: video.map(|(codec, pixels)| (codec.into(), pixels.into())),
            sounds: sounds
                .iter()
                .map(|(codec, channels)| (codec.to_string(), *channels))
                .collect(),
            cover: None,
        }
    }

    fn options(target: Target, media: &Media) -> String {
        target.options(media, true).unwrap().join(" ")
    }

    #[test]
    fn lecture_du_contenu() {
        let data = br#"{"streams": [
            {"index": 0, "codec_type": "video", "codec_name": "mjpeg",
             "disposition": {"attached_pic": 1}},
            {"index": 1, "codec_type": "video", "codec_name": "hevc",
             "pix_fmt": "yuv420p10le", "disposition": {"attached_pic": 0}},
            {"index": 2, "codec_type": "audio", "codec_name": "ac3", "channels": 6},
            {"index": 3, "codec_type": "data"}
        ], "format": {"duration": "12.500000"}}"#;
        let media = Media::parse(data).unwrap();
        assert_eq!(media.seconds, Some(12.5));
        assert_eq!(media.video, Some(("hevc".into(), "yuv420p10le".into())));
        assert_eq!(media.sounds, [("ac3".to_string(), 6)]);
        assert_eq!(media.cover, Some(0));
        assert!(Media::parse(b"{}").is_none());
    }

    #[test]
    fn pistes_recopiees_si_elles_conviennent() {
        let phone = media(Some(("h264", "yuv420p")), &[("aac", 2)]);
        let text = options(Target::Mp4, &phone);
        assert!(text.contains("-c:v copy -c:a copy"), "{text}");
        assert!(options(Target::M4a, &phone).contains("-c:a copy"));
        assert!(options(Target::Mp3, &phone).contains("libmp3lame"));
        assert!(options(Target::Webm, &phone).contains("libvpx-vp9"));
        // Lisible partout : le HEVC et le 10 bits sont convertis.
        for video in [("hevc", "yuv420p"), ("h264", "yuv420p10le")] {
            let text = options(Target::Mp4, &media(Some(video), &[("aac", 2)]));
            assert!(text.contains("libx264") && text.contains("-c:a copy"));
        }
        let again = Target::Mp4.options(&phone, false).unwrap();
        assert!(!again.contains(&"copy".to_string()));
    }

    #[test]
    fn allegement_et_pistes_absentes() {
        let light = Target::Light {
            quality: Quality::Low,
            side: Some(720),
        };
        let film = media(Some(("h264", "yuv420p")), &[("ac3", 6)]);
        let text = options(light, &film);
        for part in ["-crf 30", "min(ih,720)", "-b:a 96k", "-ac 2"] {
            assert!(text.contains(part), "{part} : {text}");
        }
        let silent = media(Some(("h264", "yuv420p")), &[]);
        assert!(Target::Mp3.options(&silent, true).is_err());
        assert!(Target::Mp4.options(&silent, true).is_ok());
        let song = media(None, &[("mp3", 2)]);
        assert!(Target::Mkv.options(&song, true).is_err());
        assert!(options(Target::Flac, &song).contains("s16"));
    }
}
