//! Macht aus Dateiinhalt Text, den ein KI-Client lesen kann.
//!
//! Textdateien (UTF-8) teilt es selbst in Abschnitte; Text aus PDF und Office zieht der Server
//! heraus (`/files/text`), danach gilt dieselbe Abschnittslogik.

use serde::Serialize;

/// Obergrenze pro Abschnitt, damit eine Antwort ins Kontextfenster eines KI-Clients passt.
pub const MAX_CHARS: usize = 50_000;

/// Grösste Datei, die selbst heruntergeladen wird; grössere liest der Server als Text aus.
// shortcut: jeder Abschnitt lädt bzw. liest die ganze Datei neu; bei Bedarf zwischenspeichern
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
    /// Der Server hat den Text nach 2 MB abgeschnitten; der Rest der Datei fehlt.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TextError {
    #[error("das ist ein Ordner, keine Datei")]
    Folder,
    #[error("die Datei ist keine Textdatei (Binärinhalt)")]
    Binary,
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
        truncated: false,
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
    fn rejects_binary() {
        assert_eq!(page(&[0xff, 0xfe, 0x00], 0, 10), Err(TextError::Binary));
        assert_eq!(page(b"a\0b", 0, 10), Err(TextError::Binary));
    }
}
