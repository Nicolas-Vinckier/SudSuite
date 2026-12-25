//! Formatage commun des tailles.

/// Formate un nombre d'octets avec les unités françaises (O, Ko, Mo, Go, To).
pub fn format_size(bytes: u64) -> String {
    let mut value = bytes as f64;
    for unit in ["O", "Ko", "Mo", "Go"] {
        if value < 1024.0 {
            return format!("{value:.2} {unit}");
        }
        value /= 1024.0;
    }
    format!("{value:.2} To")
}

/// Taille courte pour les interfaces : `4,60 Mo`, `61,2 Mo`, `212 Mo`.
pub fn format_size_short(bytes: u64) -> String {
    let mut value = bytes as f64;
    let mut unit = "o";
    for larger in ["Ko", "Mo", "Go", "To"] {
        // 999,5 s'afficherait « 1000 » : l'unité suivante est plus lisible.
        if value < 999.5 {
            break;
        }
        value /= 1024.0;
        unit = larger;
    }
    let decimals = match value {
        _ if unit == "o" => 0,
        ..9.995 => 2,
        ..99.95 => 1,
        _ => 0,
    };
    format!("{value:.decimals$} {unit}").replace('.', ",")
}

/// Formate une durée écoulée en `12.3s` ou `2m05s`.
pub fn format_elapsed(seconds: f64) -> String {
    if seconds < 60.0 {
        return format!("{seconds:.1}s");
    }
    let seconds = seconds as u64;
    format!("{}m{:02}s", seconds / 60, seconds % 60)
}

/// Durée arrondie pour les interfaces : `14 s` ou `2 min 05 s`.
pub fn format_duration(seconds: f64) -> String {
    let seconds = seconds.ceil() as u64;
    if seconds < 60 {
        return format!("{seconds} s");
    }
    format!("{} min {:02} s", seconds / 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tailles_comme_en_python() {
        assert_eq!(format_size(0), "0.00 O");
        assert_eq!(format_size(1023), "1023.00 O");
        assert_eq!(format_size(1536), "1.50 Ko");
        assert_eq!(format_size(5 * 1024 * 1024), "5.00 Mo");
        assert_eq!(format_size(2048 * 1024_u64.pow(4)), "2048.00 To");
        for (bytes, text) in [
            (0, "0 o"),
            (999, "999 o"),
            (1000, "0,98 Ko"),
            (4_823_450, "4,60 Mo"),
            (64_172_851, "61,2 Mo"),
            (222_298_112, "212 Mo"),
            (1_048_400_000, "0,98 Go"),
        ] {
            assert_eq!(format_size_short(bytes), text);
        }
        assert_eq!(format_elapsed(12.34), "12.3s");
        assert_eq!(format_duration(0.2), "1 s");
        assert_eq!(format_duration(124.1), "2 min 05 s");
        assert_eq!(format_elapsed(125.9), "2m05s");
    }
}
