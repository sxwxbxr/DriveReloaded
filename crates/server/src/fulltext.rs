//! Volltext: ein Hintergrund-Indexer hält die FTS5-Indizes aller Ablagen aktuell, dazu Suche im
//! Inhalt und Textabruf einzelner Dateien (für MCP und die Vorschau).

use std::io;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::Query;
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use drivereloaded_core::{fs, text};

use crate::drive::Drive;
use crate::{ApiResult, AppState, PathQuery, UserStore, blocking};

/// Auch ohne Anstoss: fängt ein, was über Samba oder direkt auf dem Pi geändert wurde.
const SWEEP: Duration = Duration::from_secs(10 * 60);
/// Nach einem Anstoss kurz warten, damit eine Upload-Serie nur einen Lauf auslöst.
const SETTLE: Duration = Duration::from_secs(5);

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/search/content", get(search_content))
        .route("/api/files/text", get(file_text))
}

/// Läuft für die ganze Lebenszeit des Servers.
pub async fn run(s: Arc<AppState>) {
    loop {
        let s2 = s.clone();
        if let Err(e) = blocking(move || index_all(&s2)).await {
            tracing::warn!("Volltextindex: {e}");
        }
        tokio::select! {
            _ = s.index_wake.notified() => tokio::time::sleep(SETTLE).await,
            _ = tokio::time::sleep(SWEEP) => {}
        }
    }
}

fn index_all(s: &AppState) -> io::Result<()> {
    let users = s.accounts.users()?.into_iter().map(|(id, _)| ("users", id));
    let libraries = s
        .accounts
        .all_libraries()?
        .into_iter()
        .map(|l| ("libraries", l.id));
    for (area, id) in users.chain(libraries) {
        let store = s.store_at(area, &id)?;
        // in Portionen, damit die Datenbanksperre nie lange gehalten wird
        while store.reindex_text(50)? > 0 {}
    }
    Ok(())
}

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
    limit: Option<usize>,
}

#[derive(Serialize)]
struct Hit {
    entry: fs::Entry,
    snippet: String,
}

async fn search_content(
    UserStore(store): UserStore,
    Query(q): Query<SearchQuery>,
) -> ApiResult<Json<Vec<Hit>>> {
    if q.q.trim().is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Suchbegriff fehlt").into());
    }
    let limit = q.limit.unwrap_or(50).min(200);
    let hits = blocking(move || store.search_text(&q.q, limit)).await?;
    Ok(Json(
        hits.into_iter()
            .map(|(entry, snippet)| Hit { entry, snippet })
            .collect(),
    ))
}

#[derive(Serialize)]
struct FileText {
    text: String,
    /// Bei `MAX_TEXT` abgeschnitten
    truncated: bool,
}

/// Liest live aus der Datei (nicht aus dem Index), also immer der aktuelle Stand.
async fn file_text(drive: Drive, Query(q): Query<PathQuery>) -> ApiResult<Json<FileText>> {
    let t = drive.at(&q.path)?;
    let e = t.store.entry(&t.rel)?;
    if e.is_dir {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Ordner haben keinen Text").into());
    }
    let abs = fs::resolve(&t.store.files, &t.rel)?;
    let text = blocking(move || text::extract(&abs, &e.name))
        .await?
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "kein Text lesbar: Dateityp nicht unterstützt oder Datei zu gross",
            )
        })?;
    Ok(Json(FileText {
        truncated: text.len() >= text::MAX_TEXT,
        text,
    }))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};

    use crate::tests::{call, login, state};

    #[tokio::test]
    async fn content_search_and_text_after_indexing() {
        let s = state("volltext");
        let (cookie, store) = login(&s, "seya");
        store
            .write("Ordner.md", b"Vertrag mit der Vermieterin", None)
            .unwrap();
        store.write("bild.png", b"Vertrag", None).unwrap();
        super::index_all(&s).unwrap();
        let get = |path: &str| {
            Request::get(path)
                .header("cookie", &cookie)
                .body(Body::empty())
                .unwrap()
        };
        let (st, hits) = call(&s, get("/api/search/content?q=vermiet")).await;
        assert_eq!(st, StatusCode::OK);
        let hits = hits.as_array().unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0]["entry"]["path"], "Ordner.md");
        assert!(
            hits[0]["snippet"]
                .as_str()
                .unwrap()
                .contains("«Vermieterin»")
        );

        let (st, t) = call(&s, get("/api/files/text?path=Ordner.md")).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(t["text"], "Vertrag mit der Vermieterin");
        let (st, _) = call(&s, get("/api/files/text?path=bild.png")).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        let (st, _) = call(&s, get("/api/search/content?q=%20")).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
    }
}
