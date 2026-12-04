//! Text aus Dateien für den Volltextindex: PDF, Word/Excel/PowerPoint (OOXML), OpenDocument und
//! reine Textdateien. Alles mit Grenzen, damit eine riesige oder kaputte Datei den Pi nicht blockiert.

use std::io::{self, Read};
use std::path::Path;

use quick_xml::Reader;
use quick_xml::events::Event;

/// Grössere Dateien werden nicht gelesen (ein 2-GB-Video ist ohnehin kein Text).
const MAX_FILE: u64 = 64 << 20;
/// So viel Text kommt höchstens in den Index.
pub const MAX_TEXT: usize = 2 << 20;

const PLAIN: &[&str] = &[
    "txt", "md", "markdown", "csv", "tsv", "json", "log", "xml", "html", "htm", "yaml", "yml",
    "toml", "ini", "cfg", "conf", "tex", "rs", "py", "js", "ts", "tsx", "jsx", "c", "h", "cpp",
    "hpp", "cs", "java", "kt", "go", "rb", "php", "sh", "ps1", "bat", "sql", "css", "scss", "vue",
    "svelte", "srt", "vtt",
];

fn ext(name: &str) -> String {
    Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// Lohnt es sich, diese Datei zu lesen? (Nur nach Name, ohne sie zu öffnen.)
pub fn supported(name: &str) -> bool {
    let e = ext(name);
    PLAIN.contains(&e.as_str())
        || matches!(
            e.as_str(),
            "pdf" | "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp"
        )
}

/// Text der Datei, `None` wenn der Typ nicht unterstützt oder die Datei zu gross ist.
/// Kaputte Dateien sind ein Fehler, den der Aufrufer protokolliert und überspringt.
pub fn extract(path: &Path, name: &str) -> io::Result<Option<String>> {
    if !supported(name) || std::fs::metadata(path)?.len() > MAX_FILE {
        return Ok(None);
    }
    let text = match ext(name).as_str() {
        "pdf" => pdf(path)?,
        "docx" => office(path, |n| n == "word/document.xml")?,
        "pptx" => office(path, |n| {
            n.starts_with("ppt/slides/slide") && n.ends_with(".xml")
        })?,
        "xlsx" => office(path, |n| {
            n == "xl/sharedStrings.xml" || (n.starts_with("xl/worksheets/") && n.ends_with(".xml"))
        })?,
        "odt" | "ods" | "odp" => office(path, |n| n == "content.xml")?,
        _ => {
            let mut buf = Vec::new();
            std::fs::File::open(path)?
                .take(MAX_TEXT as u64)
                .read_to_end(&mut buf)?;
            String::from_utf8_lossy(&buf).into_owned()
        }
    };
    Ok(Some(cap(text)))
}

fn cap(mut s: String) -> String {
    if s.len() > MAX_TEXT {
        let mut end = MAX_TEXT;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
    }
    s
}

fn pdf(path: &Path) -> io::Result<String> {
    let bytes = std::fs::read(path)?;
    // pdf-extract gerät bei manchen PDFs in einen panic; der darf den Indexer nicht mitreissen
    // shortcut: gegen eine Endlosschleife im Parser hilft das nicht (Indexer bzw. ein blocking-Thread hängt),
    // bei Bedarf Extraktion in einen Unterprozess mit Zeitlimit auslagern
    std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(&bytes))
        .map_err(|_| io::Error::other("PDF nicht lesbar (Absturz im Parser)"))?
        .map_err(io::Error::other)
}

/// Alle Textknoten der passenden XML-Teile, Zeilenumbruch nach Absatz, Tabellenzeile, Zelle.
fn office(path: &Path, wanted: impl Fn(&str) -> bool) -> io::Result<String> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path)?).map_err(io::Error::other)?;
    let mut names: Vec<String> = zip
        .file_names()
        .filter_map(Result::ok)
        .filter(|n| wanted(n))
        .map(|n| n.into_owned())
        .collect();
    // slide10 nach slide9
    names.sort_by_key(|n| (n.len(), n.clone()));
    let mut out = String::new();
    // Zip-Bombe: höchstens so viel entpacken, über alle Teile zusammen
    let mut left: u64 = 256 << 20;
    for n in names {
        let mut xml = String::new();
        left -= zip
            .by_name(&n)
            .map_err(io::Error::other)?
            .take(left)
            .read_to_string(&mut xml)? as u64;
        xml_text(&xml, &mut out)?;
        if out.len() > MAX_TEXT || left == 0 {
            break;
        }
    }
    Ok(out)
}

fn xml_text(xml: &str, out: &mut String) -> io::Result<()> {
    let mut r = Reader::from_str(xml);
    loop {
        match r.read_event().map_err(io::Error::other)? {
            Event::Text(t) => {
                out.push_str(&t.xml_content(quick_xml::XmlVersion::Implicit1_0));
            }
            Event::GeneralRef(e) => {
                // &amp; usw. kommen in quick-xml 0.38+ als eigenes Ereignis
                if let Ok(Some(c)) = e.resolve_char_ref() {
                    out.push(c);
                } else {
                    match &*e {
                        "amp" => out.push('&'),
                        "lt" => out.push('<'),
                        "gt" => out.push('>'),
                        "quot" => out.push('"'),
                        "apos" => out.push('\''),
                        _ => {}
                    }
                }
            }
            Event::End(e) => {
                if matches!(e.local_name().into_inner(), "p" | "si" | "row" | "tr" | "h") {
                    out.push('\n');
                } else if matches!(e.local_name().into_inner(), "c" | "tc" | "table-cell") {
                    out.push('\t');
                }
            }
            Event::Empty(e) if matches!(e.local_name().into_inner(), "ta" | "br") => out.push(' '),
            Event::Eof => return Ok(()),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("dr-text-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn docx(path: &Path, body: &str) {
        let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("word/document.xml", o).unwrap();
        z.write_all(body.as_bytes()).unwrap();
        z.finish().unwrap();
    }

    #[test]
    fn reads_word_paragraphs_entities_and_plain_text() {
        let d = dir("docx");
        let p = d.join("brief.docx");
        docx(
            &p,
            r#"<w:document xmlns:w="w"><w:body><w:p><w:r><w:t>Miete &amp; Nebenkosten</w:t></w:r></w:p><w:p><w:r><w:t>Zürich</w:t></w:r></w:p></w:body></w:document>"#,
        );
        assert_eq!(
            extract(&p, "Brief.DOCX").unwrap().unwrap(),
            "Miete & Nebenkosten\nZürich\n"
        );
        std::fs::write(d.join("a.md"), "# Titel").unwrap();
        assert_eq!(
            extract(&d.join("a.md"), "a.md").unwrap().unwrap(),
            "# Titel"
        );
        std::fs::write(d.join("b.jpg"), "x").unwrap();
        assert_eq!(extract(&d.join("b.jpg"), "b.jpg").unwrap(), None);
        // kaputtes Office-Dokument: Fehler statt Absturz
        std::fs::write(d.join("kaputt.xlsx"), "kein zip").unwrap();
        assert!(extract(&d.join("kaputt.xlsx"), "kaputt.xlsx").is_err());
    }
}
