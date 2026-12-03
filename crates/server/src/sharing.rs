//! Bibliotheken und Freigaben aus Sicht des Nutzers. Rechte stehen in `accounts`, die Dateien in den Ablagen.

use std::sync::Arc;

use axum::extract::State;
use axum::routing::get;
use axum::{Extension, Json, Router};

use drivereloaded_core::accounts::Auth;
use drivereloaded_core::accounts::sharing::Library;

use crate::{ApiResult, AppState, Shared};

pub fn routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/libraries", get(libraries))
}

async fn libraries(
    State(s): Shared,
    Extension(auth): Extension<Auth>,
) -> ApiResult<Json<Vec<Library>>> {
    Ok(Json(s.accounts.libraries(&auth.user.id)?))
}
