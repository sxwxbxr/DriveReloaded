//! Favoriten: GET liefert die Einträge, PUT/DELETE setzen und entfernen einen Pfad.

use std::sync::Arc;

use axum::extract::Query;
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};

use drivereloaded_core::fs;

use crate::drive::Drive;
use crate::{ApiResult, AppState, PathQuery};

pub fn routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/favorites", get(list).put(add).delete(remove))
}

/// Was nicht mehr auffindbar ist (gelöscht, Freigabe entzogen, an der API vorbei verschoben), fehlt
/// in der Liste, bleibt aber gespeichert: aus dem Papierkorb geholt taucht es wieder auf.
async fn list(drive: Drive) -> ApiResult<Json<Vec<fs::Entry>>> {
    let paths = drive.favorites()?;
    Ok(Json(
        paths
            .iter()
            .filter_map(|p| {
                let t = drive.at(p).ok()?;
                let e = t.store.entry(&t.rel).ok()?;
                Some(t.entry(e))
            })
            .collect(),
    ))
}

async fn add(drive: Drive, Query(q): Query<PathQuery>) -> ApiResult<StatusCode> {
    // Nur Bestehendes, und unter dem Pfad, wie die API ihn selbst schreibt
    let t = drive.at(&q.path)?;
    let e = t.entry(t.store.entry(&t.rel)?);
    drive.set_favorite(&e.path, true)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove(drive: Drive, Query(q): Query<PathQuery>) -> ApiResult<StatusCode> {
    drive.set_favorite(q.path.trim_matches('/'), false)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use serde_json::json;

    use crate::tests::{call, login, state};

    #[tokio::test]
    async fn favorites_follow_moves_and_hide_what_is_gone() {
        let s = state("favoriten");
        let (cookie, store) = login(&s, "seya");
        store.create_folder("Fotos").unwrap();
        store.write("Fotos/a.jpg", b"x", None).unwrap();
        store.write("b.txt", b"y", None).unwrap();
        let req = |method: &str, path: &str| {
            Request::builder()
                .method(method)
                .uri(path)
                .header("cookie", &cookie)
                .header("content-type", "application/json")
                .body(Body::empty())
                .unwrap()
        };
        for p in ["Fotos/a.jpg", "b.txt"] {
            let (st, _) = call(&s, req("PUT", &format!("/api/favorites?path={p}"))).await;
            assert_eq!(st, StatusCode::NO_CONTENT);
        }
        let (st, _) = call(&s, req("PUT", "/api/favorites?path=fehlt.txt")).await;
        assert_eq!(st, StatusCode::NOT_FOUND);

        let mv = Request::post("/api/files/move")
            .header("cookie", &cookie)
            .header("content-type", "application/json")
            .body(Body::from(
                json!({ "from": "Fotos", "to": "Bilder" }).to_string(),
            ))
            .unwrap();
        assert_eq!(call(&s, mv).await.0, StatusCode::OK);
        store.trash("b.txt", None).unwrap();

        let (st, list) = call(&s, req("GET", "/api/favorites")).await;
        assert_eq!(st, StatusCode::OK);
        let paths: Vec<_> = list
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["path"].clone())
            .collect();
        assert_eq!(paths, [json!("Bilder/a.jpg")]);

        let (st, _) = call(&s, req("DELETE", "/api/favorites?path=Bilder/a.jpg")).await;
        assert_eq!(st, StatusCode::NO_CONTENT);
        let (_, list) = call(&s, req("GET", "/api/favorites")).await;
        assert_eq!(list, json!([]));
    }
}
