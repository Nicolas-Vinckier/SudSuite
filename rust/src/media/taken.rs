//! Date de prise de vue, lue dans la photo ou la vidéo elle-même, sinon dans son nom.
//!
//! Seuls quelques octets sont lus : l'image n'est jamais décodée.

use std::fs::{self, File};
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveDateTime, NaiveTime};

const EXIF: &[u8; 6] = b"Exif\0\0";
const EXIF_FOLDER: u16 = 0x8769;
const ORIGINAL: u16 = 0x9003;
const DIGITIZED: u16 = 0x9004;
const CHANGED: u16 = 0x0132;
/// Secondes entre 1904, origine des dates MP4 et MOV, et 1970.
const FROM_1904: i64 = 2_082_844_800;
const HEIC_BRANDS: [&[u8; 4]; 7] = [
    b"heic", b"heix", b"heim", b"heis", b"hevc", b"mif1", b"msf1",
];
const BLOCK: usize = 64 * 1024;

/// Ce qui sépare la date de l'heure dans un nom ; « à » s'écrit de deux façons.
const GAPS: [&str; 10] = [
    " at ",
    "_at_",
    "-at-",
    " à ",
    " a\u{300} ",
    " ",
    "_",
    "-",
    ".",
    "T",
];

/// D'où vient la date d'un média.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Taken,
    Name,
    Modified,
}

pub struct Moment {
    /// Heure affichée par l'appareil, sans fuseau.
    pub date: NaiveDateTime,
    pub origin: Origin,
}

/// Médias sans date de prise de vue, selon la date qui la remplace.
#[derive(Default)]
pub struct Undated {
    named: usize,
    modified: usize,
}

impl Undated {
    pub fn add(&mut self, origin: Origin) {
        self.named += usize::from(origin == Origin::Name);
        self.modified += usize::from(origin == Origin::Modified);
    }

    pub fn report(&self) {
        let total = self.named + self.modified;
        if total == 0 {
            return;
        }
        say!("ℹ️  Sans date de prise de vue : {total}");
        if self.named > 0 {
            say!("    • {} : date lue dans leur nom", self.named);
        }
        if self.modified > 0 {
            say!("    • {} : date de modification", self.modified);
        }
    }
}

/// Date de prise de vue ; à défaut, celle du nom, puis celle de modification.
pub fn moment(path: &Path) -> io::Result<Moment> {
    if let Some(date) = taken(path) {
        let origin = Origin::Taken;
        return Ok(Moment { date, origin });
    }
    let modified = fs::metadata(path)?.modified()?;
    let modified = DateTime::<Local>::from(modified).naive_local();
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    Ok(match in_name(&name) {
        Some((day, time)) => Moment {
            // Sans heure dans le nom, celle du fichier sert si c'est le même jour.
            date: match time {
                Some(time) => day.and_time(time),
                None if modified.date() == day => modified,
                None => day.and_time(NaiveTime::MIN),
            },
            origin: Origin::Name,
        },
        None => Moment {
            date: modified,
            origin: Origin::Modified,
        },
    })
}

/// Lit `count` chiffres au début du texte ; renvoie aussi la suite.
fn digits(text: &str, count: usize) -> Option<(u32, &str)> {
    let start = text.get(..count)?;
    let valid = start.bytes().all(|byte| byte.is_ascii_digit());
    valid.then(|| Some((start.parse().ok()?, &text[count..])))?
}

/// Lit trois nombres collés, ou séparés deux fois par le même signe.
fn triple(text: &str, first: usize) -> Option<([u32; 3], &str)> {
    let (one, rest) = digits(text, first)?;
    let sign = rest.chars().next().filter(|sign| "-_.".contains(*sign));
    let skip = |text| match sign {
        Some(sign) => str::strip_prefix(text, sign),
        None => Some(text),
    };
    let (two, rest) = digits(skip(rest)?, 2)?;
    let (three, rest) = digits(skip(rest)?, 2)?;
    Some(([one, two, three], rest))
}

fn starts_with_digit(text: &str) -> bool {
    text.starts_with(|character: char| character.is_ascii_digit())
}

fn time_after(text: &str) -> Option<NaiveTime> {
    let gap = GAPS.iter().find_map(|gap| text.strip_prefix(gap));
    let ([hour, minute, second], rest) = triple(gap.unwrap_or(text), 2)?;
    // Des millièmes peuvent suivre.
    let rest = digits(rest, 3).map_or(rest, |(_, rest)| rest);
    if starts_with_digit(rest) {
        return None;
    }
    NaiveTime::from_hms_opt(hour, minute, second)
}

/// Date d'un nom comme `IMG_20240229_123456` ou `2024-02-29 à 12.34.56`.
///
/// L'année vient toujours en premier : `01022024` serait ambigu.
fn in_name(name: &str) -> Option<(NaiveDate, Option<NaiveTime>)> {
    let mut inside = false;
    name.char_indices().find_map(|(index, character)| {
        let start = character.is_ascii_digit() && !inside;
        inside = character.is_ascii_digit();
        if !start {
            return None;
        }
        let ([year, month, day], rest) = triple(&name[index..], 4)?;
        let known = (1900..=2100).contains(&year);
        let date = known.then(|| NaiveDate::from_ymd_opt(year as i32, month, day))??;
        let time = time_after(rest);
        // Un nombre plus long n'est pas une date.
        (time.is_some() || !starts_with_digit(rest)).then_some((date, time))
    })
}

/// `None` si la date manque, n'existe pas, ou si le fichier est abîmé.
fn taken(path: &Path) -> Option<NaiveDateTime> {
    search(&mut BufReader::new(File::open(path).ok()?))
}

/// Le contenu décide du format : une extension peut être fausse.
fn search<R: Read + Seek>(file: &mut R) -> Option<NaiveDateTime> {
    let start: [u8; 12] = read(file, 0)?;
    match &start {
        [0xff, 0xd8, ..] => in_jpeg(file),
        [0x89, b'P', b'N', b'G', ..] => in_png(file),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P'] => in_webp(file),
        [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] => in_exif(file, 0),
        [_, _, _, _, b'f', b't', b'y', b'p', brand @ ..] if HEIC_BRANDS.contains(&brand) => {
            in_heic(file)
        }
        [_, _, _, _, kind @ .., _, _, _, _]
            if [b"ftyp", b"moov", b"mdat", b"wide", b"free", b"skip"].contains(&kind) =>
        {
            in_video(file)
        }
        _ => None,
    }
}

fn read<const SIZE: usize, R: Read + Seek>(file: &mut R, place: u64) -> Option<[u8; SIZE]> {
    let mut data = [0; SIZE];
    file.seek(SeekFrom::Start(place)).ok()?;
    file.read_exact(&mut data).ok()?;
    Some(data)
}

fn in_jpeg<R: Read + Seek>(file: &mut R) -> Option<NaiveDateTime> {
    let mut place = 2;
    loop {
        let [mark, kind, high, low] = read(file, place)?;
        // Les pixels commencent : il n'y a plus de réglages après.
        if mark != 0xff || matches!(kind, 0xd9 | 0xda) {
            return None;
        }
        // Un segment peut être précédé d'octets de remplissage.
        if kind == 0xff {
            place += 1;
            continue;
        }
        if kind == 0xe1 && read(file, place + 4).as_ref() == Some(EXIF) {
            return in_exif(file, place + 10);
        }
        place += 2 + u64::from(u16::from_be_bytes([high, low]));
    }
}

fn in_png<R: Read + Seek>(file: &mut R) -> Option<NaiveDateTime> {
    let mut place = 8;
    loop {
        let size = u32::from_be_bytes(read(file, place)?);
        match &read(file, place + 4)? {
            b"eXIf" => return in_exif(file, place + 8),
            b"IEND" => return None,
            _ => place += 12 + u64::from(size),
        }
    }
}

fn in_webp<R: Read + Seek>(file: &mut R) -> Option<NaiveDateTime> {
    let mut place = 12;
    loop {
        let name: [u8; 4] = read(file, place)?;
        let size = u64::from(u32::from_le_bytes(read(file, place + 4)?));
        place += 8;
        if &name == b"EXIF" {
            // Certains logiciels gardent l'en-tête des JPEG.
            let prefixed = read(file, place).as_ref() == Some(EXIF);
            return in_exif(file, place + if prefixed { 6 } else { 0 });
        }
        place += size + size % 2;
    }
}

/// Cherche le bloc EXIF, en général placé tout au début.
fn in_heic<R: Read + Seek>(file: &mut R) -> Option<NaiveDateTime> {
    const MARKS: [&[u8; 10]; 2] = [b"Exif\0\0II*\0", b"Exif\0\0MM\0*"];
    file.seek(SeekFrom::Start(0)).ok()?;
    let (mut data, mut place) = (Vec::new(), 0);
    loop {
        let count = file
            .by_ref()
            .take(BLOCK as u64)
            .read_to_end(&mut data)
            .ok()?;
        let found = data
            .windows(10)
            .position(|part| MARKS.iter().any(|mark| part == *mark));
        if let Some(index) = found {
            return in_exif(file, place + index as u64 + 6);
        }
        if count == 0 {
            return None;
        }
        // Le repère peut être à cheval sur deux lectures.
        let seen = data.len().saturating_sub(9);
        data.drain(..seen);
        place += seen as u64;
    }
}

/// Lit la date d'un bloc EXIF, rangé comme un fichier TIFF.
fn in_exif<R: Read + Seek>(file: &mut R, start: u64) -> Option<NaiveDateTime> {
    let header: [u8; 4] = read(file, start)?;
    let little = &header == b"II*\0";
    if !little && &header != b"MM\0*" {
        return None;
    }
    let short = |data: [u8; 2]| match little {
        true => u16::from_le_bytes(data),
        false => u16::from_be_bytes(data),
    };
    let long = |data: [u8; 4]| match little {
        true => u32::from_le_bytes(data),
        false => u32::from_be_bytes(data),
    };
    let main = long(read(file, start + 4)?);
    let mut find = |folder: u32, wanted: u16| {
        let place = start + u64::from(folder);
        let count = u64::from(short(read(file, place)?));
        (0..count).find_map(|index| {
            let entry = place + 2 + 12 * index;
            (short(read(file, entry)?) == wanted).then(|| read(file, entry + 8).map(long))?
        })
    };
    let exif = find(main, EXIF_FOLDER);
    let places = [
        exif.and_then(|exif| find(exif, ORIGINAL)),
        exif.and_then(|exif| find(exif, DIGITIZED)),
        find(main, CHANGED),
    ];
    places.into_iter().flatten().find_map(|place| {
        let text: [u8; 19] = read(file, start + u64::from(place))?;
        let text = std::str::from_utf8(&text).ok()?;
        // Un appareil jamais réglé écrit « 0000:00:00 00:00:00 ».
        let date = NaiveDateTime::parse_from_str(text, "%Y:%m:%d %H:%M:%S").ok()?;
        (1900..=2100).contains(&date.year()).then_some(date)
    })
}

/// Cherche un bloc MP4 parmi ceux qui se suivent ; renvoie la place de son contenu.
fn find_box<R: Read + Seek>(file: &mut R, mut place: u64, wanted: &[u8; 4]) -> Option<u64> {
    loop {
        let short = u64::from(u32::from_be_bytes(read(file, place)?));
        let kind: [u8; 4] = read(file, place + 4)?;
        let (size, header) = match short {
            1 => (u64::from_be_bytes(read(file, place + 8)?), 16),
            size => (size, 8),
        };
        if &kind == wanted {
            return Some(place + header);
        }
        // Zéro : le bloc va jusqu'à la fin du fichier.
        if size < header {
            return None;
        }
        place = place.checked_add(size)?;
    }
}

/// Une vidéo note l'heure universelle : elle est ramenée à l'heure du PC.
fn in_video<R: Read + Seek>(file: &mut R) -> Option<NaiveDateTime> {
    let content = find_box(file, 0, b"moov")?;
    let content = find_box(file, content, b"mvhd")?;
    let [version] = read(file, content)?;
    let seconds = match version {
        1 => i64::try_from(u64::from_be_bytes(read(file, content + 4)?)).ok()?,
        _ => i64::from(u32::from_be_bytes(read(file, content + 4)?)),
    };
    let seconds = seconds - FROM_1904;
    let date = DateTime::from_timestamp(seconds, 0).filter(|_| seconds > 0)?;
    let date = date.with_timezone(&Local).naive_local();
    (date.year() <= 2100).then_some(date)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use chrono::{NaiveDate, TimeZone};

    use super::*;

    const DATE: &str = "2019:07:14 15:30:05";

    /// Bloc EXIF avec les dates données : prise de vue, numérisation, changement.
    fn exif(little: bool, dates: [Option<&str>; 3]) -> Vec<u8> {
        let short = |value: u16| match little {
            true => value.to_le_bytes(),
            false => value.to_be_bytes(),
        };
        let long = |value: u32| match little {
            true => value.to_le_bytes(),
            false => value.to_be_bytes(),
        };
        let mut data = if little { *b"II*\0" } else { *b"MM\0*" }.to_vec();
        data.extend(long(8));
        // Deux dossiers de deux entrées, puis les textes.
        for (folder, tags) in [(8, [CHANGED, EXIF_FOLDER]), (38, [ORIGINAL, DIGITIZED])] {
            assert_eq!(data.len(), folder);
            data.extend(short(2));
            for tag in tags {
                let (index, kind) = match tag {
                    ORIGINAL => (0, 2),
                    DIGITIZED => (1, 2),
                    CHANGED => (2, 2),
                    _ => (3, 4),
                };
                let missing = index < 3 && dates[index].is_none();
                data.extend(short(if missing { 1 } else { tag }));
                data.extend(short(kind));
                data.extend(long(if kind == 2 { 20 } else { 1 }));
                data.extend(long(if kind == 2 {
                    68 + 20 * index as u32
                } else {
                    38
                }));
            }
            data.extend(long(0));
        }
        for date in dates {
            data.extend(date.unwrap_or("xxxxxxxxxxxxxxxxxxx").as_bytes());
            data.push(0);
        }
        data
    }

    fn found(data: Vec<u8>) -> Option<String> {
        let date = search(&mut Cursor::new(data))?;
        Some(date.format("%Y:%m:%d %H:%M:%S").to_string())
    }

    fn jpeg(exif: &[u8]) -> Vec<u8> {
        let size = (exif.len() as u16 + 8).to_be_bytes();
        // Un segment ordinaire et un autre usage de APP1 passent avant.
        [
            &b"\xff\xd8\xff\xe0\0\x04ab\xff\xe1\0\x08http:/\xff\xff\xe1"[..],
            &size,
            EXIF,
            exif,
            b"\xff\xda\0\x02",
        ]
        .concat()
    }

    fn block(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
        let size = (content.len() as u32 + 8).to_be_bytes();
        [&size, &kind[..], content].concat()
    }

    #[test]
    fn date_lue_dans_chaque_format() {
        for little in [true, false] {
            let exif = exif(little, [Some(DATE), None, None]);
            let size = exif.len() as u32;
            let png = [
                b"\x89PNG\r\n\x1a\n",
                &1_u32.to_be_bytes()[..],
                b"tEXtx0000",
                &size.to_be_bytes(),
                b"eXIf",
                &exif,
            ]
            .concat();
            let webp = |prefix: &[u8]| {
                let size = (size + prefix.len() as u32).to_le_bytes();
                // Un morceau de taille impaire est complété d'un octet.
                [
                    &b"RIFF\0\0\0\0WEBPVP8 \x01\0\0\0x\0EXIF"[..],
                    &size,
                    prefix,
                    &exif,
                ]
                .concat()
            };
            // Repère à cheval sur deux lectures.
            let filler = vec![0; BLOCK - 12 - 4];
            let heic = [b"\0\0\0\x0cftypheic", &filler[..], EXIF, &exif].concat();
            for (name, data) in [
                ("jpeg", jpeg(&exif)),
                ("png", png),
                ("webp", webp(b"")),
                ("webp préfixé", webp(EXIF)),
                ("heic", heic),
                ("tiff", exif.clone()),
            ] {
                assert_eq!(found(data).as_deref(), Some(DATE), "{name}");
            }
        }
    }

    #[test]
    fn dates_de_repli_et_dates_impossibles() {
        let other = "2020:01:02 03:04:05";
        let never = "0000:00:00 00:00:00";
        for (dates, expected) in [
            ([Some(DATE), Some(other), Some(other)], Some(DATE)),
            ([None, Some(DATE), Some(other)], Some(DATE)),
            ([None, None, Some(DATE)], Some(DATE)),
            ([Some(never), None, Some(DATE)], Some(DATE)),
            ([Some(never), None, None], None),
            ([Some("2019:02:30 10:00:00"), None, None], None),
            ([Some("                   "), None, None], None),
            ([None, None, None], None),
        ] {
            assert_eq!(found(jpeg(&exif(true, dates))).as_deref(), expected);
        }
    }

    #[test]
    fn date_des_videos() {
        let date = NaiveDate::from_ymd_opt(2021, 3, 4).unwrap();
        let date = date.and_hms_opt(5, 6, 7).unwrap();
        let seconds = Local.from_local_datetime(&date).unwrap().timestamp() + FROM_1904;
        let video = |header: Vec<u8>| {
            let movie = block(
                b"moov",
                &[block(b"free", b""), block(b"mvhd", &header)].concat(),
            );
            // Le film passe avant, avec une taille sur 64 bits.
            let film = [&b"\0\0\0\x01mdat\0\0\0\0\0\0\0\x13abc"[..]].concat();
            [block(b"ftyp", b"isom"), film, movie].concat()
        };
        let short = [&[0; 4][..], &(seconds as u32).to_be_bytes()].concat();
        let long = [&[1, 0, 0, 0][..], &seconds.to_be_bytes()].concat();
        for header in [short, long] {
            let data = video(header);
            assert_eq!(search(&mut Cursor::new(data)), Some(date));
        }
        assert_eq!(found(video(vec![0; 8])), None);
        let far = [&[1, 0, 0, 0][..], &[0xff; 8]].concat();
        assert_eq!(found(video(far)), None);
    }

    #[test]
    fn dates_lues_dans_les_noms() {
        for (name, expected) in [
            (
                "Capture d'écran 2026-08-10 133337_min",
                "2026-08-10 13:33:37",
            ),
            ("IMG_20260810_133337", "2026-08-10 13:33:37"),
            ("PXL_20260810_133337123", "2026-08-10 13:33:37"),
            ("Screenshot_20260810-133337_Chrome", "2026-08-10 13:33:37"),
            (
                "WhatsApp Image 2026-08-10 at 13.33.37",
                "2026-08-10 13:33:37",
            ),
            ("Capture 2026-08-10 à 13.33.37", "2026-08-10 13:33:37"),
            (
                "Capture 2026-08-10 a\u{300} 13.33.37",
                "2026-08-10 13:33:37",
            ),
            ("20260810133337", "2026-08-10 13:33:37"),
            ("12_2026.08.10", "2026-08-10"),
            ("IMG-20260810-WA0012", "2026-08-10"),
            ("20260810_1", "2026-08-10"),
            ("20260810_996099", "2026-08-10"),
            ("99999999_20260810", "2026-08-10"),
        ] {
            let (day, time) = in_name(name).expect(name);
            let shown = time.map_or(day.to_string(), |time| format!("{day} {time}"));
            assert_eq!(shown, expected, "{name}");
        }
        for name in [
            "",
            "été",
            "DSC_0042",
            "20260230",
            "202608101",
            "10082026",
            "2026-0810",
            "2026-08",
            "120260810",
            "18991231",
            "20260810996099",
        ] {
            assert_eq!(in_name(name), None, "{name}");
        }
    }

    #[test]
    fn ordre_des_sources() {
        let folder = std::env::temp_dir().join(format!("sudsuite_dates_{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let day = |text: &str| NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").unwrap();
        let modified = day("2024-02-29 12:34:56");
        let photo = jpeg(&exif(true, [Some(DATE), None, None]));
        for (name, data, date, origin) in [
            (
                "20260810.jpg",
                &photo[..],
                "2019-07-14 15:30:05",
                Origin::Taken,
            ),
            (
                "20260810_133337.jpg",
                b"",
                "2026-08-10 13:33:37",
                Origin::Name,
            ),
            ("20260810.png", b"", "2026-08-10 00:00:00", Origin::Name),
            ("20240229.png", b"", "2024-02-29 12:34:56", Origin::Name),
            ("photo.png", b"", "2024-02-29 12:34:56", Origin::Modified),
        ] {
            let path = folder.join(name);
            fs::write(&path, data).unwrap();
            let file = File::options().write(true).open(&path).unwrap();
            let time = Local.from_local_datetime(&modified).unwrap();
            file.set_modified(time.into()).unwrap();
            let found = moment(&path).unwrap();
            assert_eq!((found.date, found.origin), (day(date), origin), "{name}");
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn fichiers_abimes_sans_erreur() {
        let mut data = jpeg(&exif(false, [Some(DATE), None, None]));
        for size in 0..data.len() {
            let _ = found(data[..size].to_vec());
        }
        for index in 0..data.len() {
            let before = std::mem::replace(&mut data[index], 0xff);
            let _ = found(data.clone());
            data[index] = before;
        }
        for data in [&b""[..], b"texte sans aucune date", b"\0\0\0\0moov\0\0\0\0"] {
            assert_eq!(found(data.to_vec()), None);
        }
    }
}
