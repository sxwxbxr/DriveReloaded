//! Ordner als ZIP herunterladen: wird beim Senden erzeugt, nie ganz im Speicher oder auf der Platte.
//! Ohne Kompression (Fotos und Videos sind schon komprimiert, der Pi spart Rechenzeit), ZIP64 für Grosses.

use std::io::{self, Write};
use std::sync::Arc;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::Query;
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use tokio::sync::mpsc;
use zip::write::SimpleFileOptions;

use drivereloaded_core::fs;

use crate::drive::Drive;
use crate::{ApiResult, AppState, PathQuery, percent_encode};

pub fn routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/files/zip", get(folder_zip))
}

/// Schreibt in den Antwortkörper; wartet, wenn der Client langsamer liest (Kanal mit 8 Plätzen).
struct ToBody(mpsc::Sender<io::Result<Bytes>>);

impl Write for ToBody {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0
            .blocking_send(Ok(Bytes::copy_from_slice(buf)))
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "Client hat abgebrochen"))?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn zip_time(m: &std::fs::Metadata) -> zip::DateTime {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|d| time::OffsetDateTime::from_unix_timestamp(d.as_secs() as i64).ok())
        .and_then(|t| {
            zip::DateTime::try_from(time::PrimitiveDateTime::new(t.date(), t.time())).ok()
        })
        .unwrap_or_default()
}

async fn folder_zip(drive: Drive, Query(q): Query<PathQuery>) -> ApiResult<Response> {
    let t = drive.at(&q.path)?;
    let entry = t.entry(t.store.entry(&t.rel)?);
    if !entry.is_dir {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "nur Ordner als ZIP").into());
    }
    let root = fs::resolve(&t.store.files, &t.rel)?;
    let name = if entry.name.is_empty() {
        "Ablage".to_owned()
    } else {
        entry.name.clone()
    };
    let (tx, mut rx) = mpsc::channel(8);
    let err = tx.clone();
    tokio::task::spawn_blocking(move || {
        let result = (|| -> io::Result<()> {
            let mut zip =
                zip::ZipWriter::new_stream(io::BufWriter::with_capacity(256 * 1024, ToBody(tx)));
            // nicht lesbare Unterordner überspringen statt das ganze Archiv zu verlieren
            for (rel, _, is_dir) in fs::walk(&root, false)? {
                let path = root.join(&rel);
                let Ok(meta) = std::fs::metadata(&path) else {
                    continue;
                };
                let opts = SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored)
                    .last_modified_time(zip_time(&meta))
                    .large_file(meta.len() >= u32::MAX as u64);
                if is_dir {
                    zip.add_directory(&rel, opts).map_err(io::Error::other)?;
                } else {
                    let Ok(mut f) = std::fs::File::open(&path) else {
                        continue;
                    };
                    zip.start_file(&rel, opts).map_err(io::Error::other)?;
                    io::copy(&mut f, &mut zip)?;
                }
            }
            zip.finish().map_err(io::Error::other)?.into_inner().flush()
        })();
        // Fehler mitten im Senden: Körper bricht ab, der Browser meldet den Download als fehlgeschlagen
        if let Err(e) = result {
            tracing::warn!(
                "ZIP von {name_log} abgebrochen: {e}",
                name_log = root.display()
            );
            let _ = err.blocking_send(Err(e));
        }
    });
    let stream = futures_util::stream::poll_fn(move |cx| rx.poll_recv(cx));
    let mut res = Body::from_stream(stream).into_response();
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/zip"),
    );
    if let Ok(v) = HeaderValue::from_str(&format!(
        "attachment; filename*=UTF-8''{}.zip",
        percent_encode(&name)
    )) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(res)
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use tower::ServiceExt;

    use crate::tests::{login, state};

    #[tokio::test]
    async fn folder_comes_as_zip_with_subfolders() {
        let s = state("zip");
        let (cookie, store) = login(&s, "seya");
        store.create_folder("Ferien").unwrap();
        store.create_folder("Ferien/Tag 1").unwrap();
        store.write("Ferien/a.txt", b"hallo", None).unwrap();
        store.write("Ferien/Tag 1/b.txt", b"welt", None).unwrap();
        store.write("draussen.txt", b"nein", None).unwrap();
        let get = |path: &str| {
            let req = Request::get(path)
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap();
            crate::router(s.clone()).oneshot(req)
        };
        let res = get("/api/files/zip?path=Ferien").await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            res.headers()[header::CONTENT_DISPOSITION],
            "attachment; filename*=UTF-8''Ferien.zip"
        );
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
            .await
            .unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut names: Vec<String> = zip.file_names().map(|n| n.unwrap().into_owned()).collect();
        names.sort();
        assert_eq!(names, ["Tag 1/", "Tag 1/b.txt", "a.txt"]);
        let mut text = String::new();
        zip.by_name("Tag 1/b.txt")
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        assert_eq!(text, "welt");

        // eine Datei ist kein Ordner
        let res = get("/api/files/zip?path=draussen.txt").await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    }
}
