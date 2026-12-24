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

/// Formate une durée écoulée en `12.3s` ou `2m05s`.
pub fn format_elapsed(seconds: f64) -> String {
    if seconds < 60.0 {
        return format!("{seconds:.1}s");
    }
    let seconds = seconds as u64;
    format!("{}m{:02}s", seconds / 60, seconds % 60)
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
        assert_eq!(format_elapsed(12.34), "12.3s");
        assert_eq!(format_elapsed(125.9), "2m05s");
    }
}
