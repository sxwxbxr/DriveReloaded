//! Macht aus Dateiinhalt Text, den ein KI-Client lesen kann.
//!
//! Bisher nur Textdateien (UTF-8). PDF- und Office-Auszüge kommen als weitere
//! Funktion in diesem Modul dazu, ohne dass die Werkzeuge sich ändern.

use serde::Serialize;

/// Obergrenze pro Abschnitt, damit eine Antwort ins Kontextfenster eines KI-Clients passt.
pub const MAX_CHARS: usize = 50_000;

/// Grösste Datei, die als Text gelesen wird. Jeder Abschnitt lädt die ganze Datei,
/// deshalb begrenzt das Speicher und Datenmenge pro Aufruf.
// shortcut: ganze Datei pro Abschnitt; bei Bedarf auf Range-Abrufe über Byte-Offsets umstellen
pub const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct TextPage {
    pub text: String,
    /// Zeichenposition, ab der `text` beginnt.
    pub offset: usize,
    /// Gesamtzahl Zeichen der Datei.
    pub total_chars: usize,
    /// Startposition für den nächsten Abschnitt, falls die Datei weitergeht.
    pub next_offset: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TextError {
    #[error("die Datei ist mit {0} Bytes zu gross zum Lesen als Text (höchstens 8 MiB)")]
    TooLarge(u64),
    #[error("das ist ein Ordner, keine Datei")]
    Folder,
    #[error("die Datei ist keine Textdatei (Binärinhalt); Text daraus lesen geht noch nicht")]
    Binary,
}

/// Prüft vor dem Herunterladen, ob ein Eintrag als Text gelesen werden darf.
pub fn check_readable(is_dir: bool, size: u64) -> Result<(), TextError> {
    match (is_dir, size) {
        (true, _) => Err(TextError::Folder),
        (false, size) if size > MAX_FILE_BYTES => Err(TextError::TooLarge(size)),
        _ => Ok(()),
    }
}

/// Liefert einen Abschnitt des Texts ab `offset`, höchstens `max_chars` Zeichen.
pub fn page(bytes: &[u8], offset: usize, max_chars: usize) -> Result<TextPage, TextError> {
    let text = std::str::from_utf8(bytes).map_err(|_| TextError::Binary)?;
    if text.contains('\0') {
        return Err(TextError::Binary);
    }
    let total_chars = text.chars().count();
    let slice: String = text.chars().skip(offset).take(max_chars).collect();
    let end = offset + slice.chars().count();
    Ok(TextPage {
        text: slice,
        offset,
        total_chars,
        next_offset: (end < total_chars).then_some(end),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_through_text_by_characters() {
        let first = page("äbcdef".as_bytes(), 0, 4).unwrap();
        assert_eq!(
            (first.text.as_str(), first.next_offset, first.total_chars),
            ("äbcd", Some(4), 6)
        );
        let rest = page("äbcdef".as_bytes(), 4, 4).unwrap();
        assert_eq!((rest.text.as_str(), rest.next_offset), ("ef", None));
    }

    #[test]
    fn offset_past_end_is_empty() {
        let p = page(b"abc", 10, 5).unwrap();
        assert_eq!((p.text.as_str(), p.next_offset), ("", None));
    }

    #[test]
    fn checks_size_and_kind_before_download() {
        assert_eq!(check_readable(false, MAX_FILE_BYTES), Ok(()));
        assert_eq!(
            check_readable(false, MAX_FILE_BYTES + 1),
            Err(TextError::TooLarge(MAX_FILE_BYTES + 1))
        );
        assert_eq!(check_readable(true, 0), Err(TextError::Folder));
    }

    #[test]
    fn rejects_binary() {
        assert_eq!(page(&[0xff, 0xfe, 0x00], 0, 10), Err(TextError::Binary));
        assert_eq!(page(b"a\0b", 0, 10), Err(TextError::Binary));
    }
}
