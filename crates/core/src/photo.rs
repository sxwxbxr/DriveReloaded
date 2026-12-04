//! Aufnahmetag für die Fotoansicht: EXIF DateTimeOriginal, sonst der Tag der letzten Änderung.

use std::path::Path;

pub fn is_photo(name: &str) -> bool {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    matches!(
        ext.as_deref(),
        Some("jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "heif")
    )
}

/// `YYYY-MM-DD` aus EXIF DateTimeOriginal (`YYYY:MM:DD HH:MM:SS`), `None` ohne brauchbares Datum.
pub fn taken_on(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let exif = exif::Reader::new()
        .read_from_container(&mut std::io::BufReader::new(file))
        .ok()?;
    let field = exif.get_field(exif::Tag::DateTimeOriginal, exif::In::PRIMARY)?;
    let exif::Value::Ascii(ref v) = field.value else {
        return None;
    };
    let raw = v.first()?;
    // Kameras ohne Uhr schreiben "0000:00:00 00:00:00"
    let (y, m, d) = (raw.get(0..4)?, raw.get(5..7)?, raw.get(8..10)?);
    let ok = |s: &[u8], lo: u32, hi: u32| {
        s.iter().all(u8::is_ascii_digit)
            && std::str::from_utf8(s)
                .ok()
                .and_then(|s| s.parse::<u32>().ok())
                .is_some_and(|n| (lo..=hi).contains(&n))
    };
    (ok(y, 1800, 9999) && ok(m, 1, 12) && ok(d, 1, 31)).then(|| {
        format!(
            "{}-{}-{}",
            String::from_utf8_lossy(y),
            String::from_utf8_lossy(m),
            String::from_utf8_lossy(d)
        )
    })
}

/// Kalendertag (UTC) zu Sekunden seit 1970, nach Howard Hinnants `civil_from_days`.
pub fn day(secs: u64) -> String {
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_and_extensions() {
        assert_eq!(day(0), "1970-01-01");
        assert_eq!(day(951_782_400), "2000-02-29");
        assert_eq!(day(1_796_371_200), "2026-12-04");
        assert!(
            is_photo("IMG_1.HEIC") && is_photo("a.jpeg") && !is_photo("a.pdf") && !is_photo("jpg")
        );
    }
}
