use super::upload::{multipart_limit, read_field_capped};
use axum::extract::Multipart;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use replay_control_core_server::favorites;
use replay_control_core_server::library::favorite_archive;
use serde::Deserialize;

use super::AppState;
use crate::i18n::{Key, resolve_locale_from_accept_language, t};

async fn list_favorites(
    State(state): State<AppState>,
) -> Result<Json<Vec<favorites::Favorite>>, StatusCode> {
    favorites::list_favorites(&state.storage())
        .await
        .map(Json)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

async fn list_system_favorites(
    State(state): State<AppState>,
    Path(system): Path<String>,
) -> Result<Json<Vec<favorites::Favorite>>, StatusCode> {
    favorites::list_favorites_for_system(&state.storage(), &system)
        .await
        .map(Json)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

async fn add_favorite(
    State(state): State<AppState>,
    Json(payload): Json<AddFavoriteRequest>,
) -> Result<(StatusCode, Json<favorites::Favorite>), StatusCode> {
    state
        .require_storage_ready_or_conflict("add favorites")
        .await?;
    let fav = favorites::add_favorite(
        &state.storage(),
        &payload.system,
        &payload.rom_path,
        payload.grouped,
    )
    .await
    .map_err(|_| StatusCode::CONFLICT)?;
    invalidate_favorites(&state).await;
    Ok((StatusCode::CREATED, Json(fav)))
}

async fn remove_favorite(
    State(state): State<AppState>,
    Json(payload): Json<RemoveFavoriteRequest>,
) -> Result<StatusCode, StatusCode> {
    state
        .require_storage_ready_or_conflict("remove favorites")
        .await?;
    // Match the server-fn semantics: with no subfolder given, the same `.fav`
    // may exist in multiple locations after reorganization, so remove it
    // everywhere rather than only from the root.
    match payload.subfolder.as_deref() {
        Some(sub) if !sub.is_empty() => {
            favorites::remove_favorite(&state.storage(), &payload.filename, Some(sub))
                .map_err(|_| StatusCode::NOT_FOUND)?;
        }
        _ => {
            favorites::remove_favorite_everywhere(&state.storage(), &payload.filename)
                .map_err(|_| StatusCode::NOT_FOUND)?;
        }
    }
    invalidate_favorites(&state).await;
    Ok(StatusCode::NO_CONTENT)
}

async fn group_favorites(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    state
        .require_storage_ready_or_conflict("group favorites")
        .await?;
    let count = favorites::group_by_system(&state.storage())
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    invalidate_favorites(&state).await;
    Ok(Json(serde_json::json!({ "moved": count })))
}

async fn flatten_all_favorites(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    state
        .require_storage_ready_or_conflict("flatten favorites")
        .await?;
    let count = favorites::flatten_favorites(&state.storage())
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    invalidate_favorites(&state).await;
    Ok(Json(serde_json::json!({ "moved": count })))
}

/// Drop the cached favorites list and per-user caches after a favorites
/// mutation, matching what the `/sfn` favorites handlers do — otherwise an
/// API-driven change serves stale favorites/recommendations until TTL.
async fn invalidate_favorites(state: &AppState) {
    state.library.invalidate_favorites().await;
    state.invalidate_user_caches().await;
}

async fn check_favorite(
    State(state): State<AppState>,
    Path((system, rom_filename)): Path<(String, String)>,
) -> Json<serde_json::Value> {
    let is_fav = favorites::is_favorite(&state.storage(), &system, &rom_filename).await;
    Json(serde_json::json!({ "is_favorite": is_fav }))
}

#[derive(Deserialize)]
struct AddFavoriteRequest {
    system: String,
    rom_path: String,
    #[serde(default)]
    grouped: bool,
}

#[derive(Deserialize)]
struct RemoveFavoriteRequest {
    filename: String,
    subfolder: Option<String>,
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/favorites", get(list_favorites))
        .route("/favorites", post(add_favorite))
        .route("/favorites", delete(remove_favorite))
        .route("/favorites/group", put(group_favorites))
        .route("/favorites/export.zip", get(export_zip))
        .route(
            "/favorites/import",
            post(import_zip).layer(multipart_limit(favorite_archive::MAX_ZIP)),
        )
        .route("/favorites/flatten", put(flatten_all_favorites))
        .route("/favorites/{system}", get(list_system_favorites))
        .route(
            "/favorites/check/{system}/{rom_filename}",
            get(check_favorite),
        )
}

async fn export_zip(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<([(&'static str, &'static str); 3], Vec<u8>), (StatusCode, &'static str)> {
    if !state.insiders.status().is_insider() {
        return Err((StatusCode::FORBIDDEN, "Forbidden"));
    }
    let storage = state.storage();
    let locale = state
        .prefs
        .read()
        .expect("prefs lock poisoned")
        .locale
        .unwrap_or_else(|| resolve_locale_from_accept_language(&headers));
    let failure = (
        StatusCode::INTERNAL_SERVER_ERROR,
        t(locale, Key::FavExportFailed),
    );
    let data = tokio::task::spawn_blocking(move || favorite_archive::export(&storage))
        .await
        .map_err(|_| failure)?
        .map_err(|error| {
            tracing::warn!("Favourites export failed: {error}");
            failure
        })?;
    Ok((
        [
            ("content-type", "application/zip"),
            (
                "content-disposition",
                "attachment; filename=replay-favourites.zip",
            ),
            ("cache-control", "private, no-store"),
        ],
        data,
    ))
}

async fn import_zip(
    State(state): State<AppState>,
    mut fields: Multipart,
) -> Result<Json<[usize; 4]>, StatusCode> {
    if !state.insiders.status().is_insider() {
        return Err(StatusCode::FORBIDDEN);
    }
    state
        .require_storage_ready_or_conflict("import favourites")
        .await?;
    let storage = state.storage();
    let generation = state.storage_generation();
    let bad = StatusCode::BAD_REQUEST;
    let library = fields.next_field().await.map_err(|_| bad)?.ok_or(bad)?;
    if library.name() != Some("library")
        || read_field_capped(library, 1024).await? != storage.library_key().as_bytes()
    {
        return Err(StatusCode::CONFLICT);
    }
    let field = fields.next_field().await.map_err(|_| bad)?.ok_or(bad)?;
    let commit = match field.name() {
        Some("preview") => false,
        Some("import") => true,
        _ => return Err(bad),
    };
    let data = read_field_capped(field, favorite_archive::MAX_ZIP).await?;
    state
        .ensure_storage_generation(generation)
        .map_err(|_| StatusCode::CONFLICT)?;
    let result =
        tokio::task::spawn_blocking(move || favorite_archive::import(&storage, data, commit))
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if commit {
        invalidate_favorites(&state).await;
    }
    let summary = result.map_err(|_| bad)?;
    Ok(Json([
        summary.ready,
        summary.duplicate,
        summary.missing,
        summary.conflict,
    ]))
}
