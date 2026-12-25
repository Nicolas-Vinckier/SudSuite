//! Date de classement d'un média, tirée de son nom ou de ses métadonnées.

use std::fs;
use std::io;
use std::path::Path;

use chrono::{DateTime, Datelike, Local, NaiveDate};

use crate::media::taken::{moment, Origin};

const MONTHS: [&str; 12] = [
    "Janvier",
    "Février",
    "Mars",
    "Avril",
    "Mai",
    "Juin",
    "Juillet",
    "Août",
    "Septembre",
    "Octobre",
    "Novembre",
    "Décembre",
];
const PREFIXES: [&str; 4] = ["IMG_", "VID_", "AMBI_", "PANO_"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameFormat {
    YearMonthDay,
    DayMonthYear,
    MonthDayYear,
}

impl NameFormat {
    pub const ALL: [NameFormat; 3] = [
        NameFormat::YearMonthDay,
        NameFormat::DayMonthYear,
        NameFormat::MonthDayYear,
    ];

    pub fn name(self) -> &'static str {
        match self {
            NameFormat::YearMonthDay => "AAAAMMDD",
            NameFormat::DayMonthYear => "DDMMAAAA",
            NameFormat::MonthDayYear => "MMDDAAAA",
        }
    }

    /// Lit huit chiffres ; `None` si la date n'existe pas.
    fn parse(self, digits: &str) -> Option<NaiveDate> {
        let part = |start: usize, end: usize| digits[start..end].parse::<u32>().ok();
        let (year, month, day) = match self {
            NameFormat::YearMonthDay => (part(0, 4)?, part(4, 6)?, part(6, 8)?),
            NameFormat::DayMonthYear => (part(4, 8)?, part(2, 4)?, part(0, 2)?),
            NameFormat::MonthDayYear => (part(4, 8)?, part(0, 2)?, part(2, 4)?),
        };
        (1900..=2100)
            .contains(&year)
            .then(|| NaiveDate::from_ymd_opt(year as i32, month, day))?
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Prise de vue ; à défaut, date du nom, puis modification.
    Taken,
    Modified,
    Created,
    Name,
}

impl Mode {
    pub const ALL: [Mode; 4] = [Mode::Taken, Mode::Modified, Mode::Created, Mode::Name];

    pub fn name(self) -> &'static str {
        match self {
            Mode::Taken => "prise de vue",
            Mode::Modified => "modification",
            Mode::Created => "creation",
            Mode::Name => "nom",
        }
    }
}

/// Suites d'exactement huit chiffres, avec le texte qui les précède.
fn digit_groups(name: &str) -> Vec<(&str, &str)> {
    let mut groups = Vec::new();
    let mut start = None;
    let end = [(name.len(), ' ')];
    for (index, character) in name.char_indices().chain(end) {
        match (character.is_ascii_digit(), start) {
            (true, None) => start = Some(index),
            (false, Some(first)) => {
                if index - first == 8 {
                    groups.push((&name[..first], &name[first..index]));
                }
                start = None;
            }
            _ => {}
        }
    }
    groups
}

fn date_from_name(name: &str, format: NameFormat) -> Option<NaiveDate> {
    let groups = digit_groups(name);
    let expected = groups.first().and_then(|(_, digits)| format.parse(digits));
    // Les appareils photo écrivent toujours l'année en premier.
    expected.or_else(|| {
        groups
            .iter()
            .find(|(before, _)| PREFIXES.iter().any(|prefix| before.ends_with(prefix)))
            .and_then(|(_, digits)| NameFormat::YearMonthDay.parse(digits))
    })
}

/// Format le plus fréquent parmi ces noms, ou `None` si aucun ne contient de date.
pub fn detect_format<'a>(names: impl Iterator<Item = &'a str>) -> Option<NameFormat> {
    let mut scores = [0_usize; 3];
    for name in names {
        if let Some((_, digits)) = digit_groups(name).first() {
            for (score, format) in scores.iter_mut().zip(NameFormat::ALL) {
                *score += usize::from(format.parse(digits).is_some());
            }
        }
    }
    let best = *scores.iter().max()?;
    let index = scores.iter().position(|score| *score == best)?;
    (best > 0).then_some(NameFormat::ALL[index])
}

#[derive(Debug, PartialEq, Eq)]
pub struct Place {
    pub year: String,
    pub month: &'static str,
    /// D'où vient la date, si la prise de vue était demandée.
    pub origin: Option<Origin>,
}

/// Année et mois de classement ; `None` si le nom ne contient pas de date.
pub fn date_of(
    path: &Path,
    name: &str,
    mode: Mode,
    format: Option<NameFormat>,
) -> io::Result<Option<Place>> {
    let mut origin = None;
    let date = match mode {
        Mode::Name => date_from_name(name, format.unwrap_or(NameFormat::YearMonthDay)),
        Mode::Taken => {
            let moment = moment(path)?;
            origin = Some(moment.origin);
            Some(moment.date.date())
        }
        Mode::Modified | Mode::Created => {
            let metadata = fs::metadata(path)?;
            let time = match mode {
                Mode::Created => metadata.created()?,
                _ => metadata.modified()?,
            };
            Some(DateTime::<Local>::from(time).date_naive())
        }
    };
    Ok(date.map(|date| Place {
        year: date.year().to_string(),
        month: MONTHS[date.month0() as usize],
        origin,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use NameFormat::*;

    fn sorted(name: &str, format: NameFormat) -> Option<(String, &'static str)> {
        let place = date_of(Path::new(""), name, Mode::Name, Some(format)).unwrap()?;
        Some((place.year, place.month))
    }

    #[test]
    fn dates_lues_dans_les_noms() {
        let february = Some(("2024".to_string(), "Février"));
        for (format, name) in [
            (YearMonthDay, "photo_20240229.PNG"),
            (DayMonthYear, "photo_29022024.PNG"),
            (MonthDayYear, "02292024.png"),
            (YearMonthDay, "été20240229é.png"),
            // Le préfixe d'un appareil photo prime sur un format inadapté.
            (DayMonthYear, "PANO_20240229.png"),
            (YearMonthDay, "99999999_IMG_20240229.png"),
        ] {
            assert_eq!(sorted(name, format), february, "{name}");
        }
        for (format, name) in [
            (YearMonthDay, "IMG_20230229.png"),
            (YearMonthDay, "IMG_20241301.png"),
            (YearMonthDay, "IMG_202401010.png"),
            (YearMonthDay, "18991231.png"),
            (DayMonthYear, "31042024.png"),
            (MonthDayYear, "02302024.png"),
            (YearMonthDay, "sans date.png"),
        ] {
            assert_eq!(sorted(name, format), None, "{name}");
        }
    }

    #[test]
    fn detection_du_format() {
        let detect = |names: &[&str]| detect_format(names.iter().copied());
        assert_eq!(detect(&["a_20240229.png"]), Some(YearMonthDay));
        assert_eq!(detect(&["29022024"]), Some(DayMonthYear));
        assert_eq!(detect(&["02292024"]), Some(MonthDayYear));
        // 01022024 est ambigu : les autres noms tranchent.
        assert_eq!(detect(&["01022024"]), Some(DayMonthYear));
        assert_eq!(detect(&["01022024", "12312023"]), Some(MonthDayYear));
        assert_eq!(detect(&["IMG_20230229", "x", "202401010"]), None);
        assert_eq!(detect(&[]), None);
    }
}
