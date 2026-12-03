//! Namen für Konfliktkopien, etwa `Bericht (Konflikt Laptop 2026-12-03).docx`.

use std::time::{SystemTime, UNIX_EPOCH};

use crate::path::{InvalidPath, SyncPath};

/// Erster freier Name für die Konfliktkopie von `path`. `is_taken` prüft,
/// ob ein Name schon vergeben ist.
pub fn conflict_copy_path(
    path: &SyncPath,
    device: &str,
    date: &str,
    is_taken: impl Fn(&SyncPath) -> bool,
) -> Result<SyncPath, InvalidPath> {
    let (stem, extension) = split_extension(path.file_name());
    let device = sanitize(device);
    for attempt in 1.. {
        let counter = if attempt == 1 {
            String::new()
        } else {
            format!(" {attempt}")
        };
        let candidate = path.with_file_name(&format!(
            "{stem} (Konflikt {device} {date}{counter}){extension}"
        ))?;
        if !is_taken(&candidate) {
            return Ok(candidate);
        }
    }
    unreachable!("die Schleife endet erst mit einem freien Namen")
}

/// Datum im Format JJJJ-MM-TT (UTC).
pub fn utc_date(time: SystemTime) -> String {
    let days = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() / 86_400);
    let (year, month, day) = civil_from_days(days as i64);
    format!("{year:04}-{month:02}-{day:02}")
}

fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    }
}

fn sanitize(device: &str) -> String {
    let cleaned: String = device
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | '\0') {
                '-'
            } else {
                c
            }
        })
        .collect();
    if cleaned.trim().is_empty() {
        "Gerät".into()
    } else {
        cleaned
    }
}

/// Tage seit 1970-01-01 in ein Kalenderdatum (Algorithmus von Howard Hinnant).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn path(raw: &str) -> SyncPath {
        SyncPath::new(raw).unwrap()
    }

    #[test]
    fn keeps_folder_and_extension() {
        let copy = conflict_copy_path(&path("Ordner/Bericht.docx"), "Laptop", "2026-12-03", |_| {
            false
        })
        .unwrap();
        assert_eq!(
            copy.as_str(),
            "Ordner/Bericht (Konflikt Laptop 2026-12-03).docx"
        );
    }

    #[test]
    fn handles_names_without_extension_and_dotfiles() {
        assert_eq!(
            conflict_copy_path(&path("Makefile"), "PC", "2026-01-01", |_| false)
                .unwrap()
                .as_str(),
            "Makefile (Konflikt PC 2026-01-01)"
        );
        assert_eq!(
            conflict_copy_path(&path(".env"), "PC", "2026-01-01", |_| false)
                .unwrap()
                .as_str(),
            ".env (Konflikt PC 2026-01-01)"
        );
    }

    #[test]
    fn counts_up_when_name_is_taken() {
        let taken = path("a (Konflikt PC 2026-01-01).txt");
        let copy = conflict_copy_path(&path("a.txt"), "PC", "2026-01-01", |p| *p == taken).unwrap();
        assert_eq!(copy.as_str(), "a (Konflikt PC 2026-01-01 2).txt");
    }

    #[test]
    fn device_name_cannot_create_folders() {
        let copy = conflict_copy_path(&path("a.txt"), "PC/../x", "2026-01-01", |_| false).unwrap();
        assert_eq!(copy.as_str(), "a (Konflikt PC-..-x 2026-01-01).txt");
    }

    #[test]
    fn formats_utc_dates() {
        assert_eq!(utc_date(UNIX_EPOCH), "1970-01-01");
        assert_eq!(
            utc_date(UNIX_EPOCH + Duration::from_secs(1_796_256_000)),
            "2026-12-03"
        );
        assert_eq!(
            utc_date(UNIX_EPOCH + Duration::from_secs(951_782_400)),
            "2000-02-29"
        );
    }
}
