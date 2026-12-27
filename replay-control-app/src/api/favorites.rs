use std::collections::HashMap;

use axum::extract::{DefaultBodyLimit, Multipart, Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use replay_control_core::favorites::{
    FavoriteImportCandidate, FavoriteImportSkip, FavoriteImportSummary,
    parse_favorite_marker_filename, validate_favorite_marker_content,
};
use replay_control_core_server::favorites::{
    Favorite, add_favorite as store_add_favorite, flatten_favorites as store_flatten_favorites,
    group_by_system as store_group_by_system, import_favorites as store_import_favorites,
    is_favorite as store_is_favorite, list_favorites as store_list_favorites,
    list_favorites_for_system as store_list_favorites_for_system,
    remove_favorite as store_remove_favorite,
    remove_favorite_everywhere as store_remove_favorite_everywhere,
};
use replay_control_core_server::library_db::LibraryDb;
use serde::Deserialize;

use super::AppState;

/// Per-marker upload cap: a `.fav` holds one ROM path, so anything larger is
/// not a valid bookmark.
const MAX_FAVORITE_MARKER_BYTES: u64 = 16 * 1024;
/// Upper bound on markers accepted in a single import request.
const MAX_FAVORITE_IMPORT_FILES: usize = 10_000;
/// Upper bound on marker content bytes retained in memory for one request.
const MAX_FAVORITE_IMPORT_TOTAL_BYTES: u64 = 8 * 1024 * 1024;
/// Raw multipart body limit (includes multipart framing around the markers).
const MAX_FAVORITE_IMPORT_REQUEST_BYTES: usize = 16 * 1024 * 1024;

async fn list_favorites(State(state): State<AppState>) -> Result<Json<Vec<Favorite>>, StatusCode> {
    store_list_favorites(&state.storage())
        .await
        .map(Json)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

async fn list_system_favorites(
    State(state): State<AppState>,
    Path(system): Path<String>,
) -> Result<Json<Vec<Favorite>>, StatusCode> {
    store_list_favorites_for_system(&state.storage(), &system)
        .await
        .map(Json)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

async fn add_favorite(
    State(state): State<AppState>,
    Json(payload): Json<AddFavoriteRequest>,
) -> Result<(StatusCode, Json<Favorite>), StatusCode> {
    state
        .require_storage_ready_or_conflict("add favorites")
        .await?;
    let fav = store_add_favorite(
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

struct UploadedFavoriteMarker {
    filename: String,
    bytes: Vec<u8>,
}

/// Strip any directory prefix a browser or client included in the multipart
/// filename (`C:\fakepath\...`, folder uploads) so only a single basename is
/// ever considered.
fn uploaded_filename_basename(raw: &str) -> String {
    raw.rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_string()
}

/// Read all uploaded file parts as bounded `.fav` markers. Non-file form
/// fields are ignored; at least one file part is required by the caller.
async fn read_uploaded_markers(
    multipart: &mut Multipart,
) -> Result<Vec<UploadedFavoriteMarker>, StatusCode> {
    let mut uploads = Vec::new();
    let mut total_bytes: u64 = 0;

    loop {
        let field = match multipart.next_field().await {
            Ok(Some(field)) => field,
            Ok(None) => break,
            Err(_) => return Err(StatusCode::BAD_REQUEST),
        };
        let Some(raw_filename) = field.file_name().map(String::from) else {
            continue;
        };
        if uploads.len() >= MAX_FAVORITE_IMPORT_FILES {
            return Err(StatusCode::PAYLOAD_TOO_LARGE);
        }
        let remaining = MAX_FAVORITE_IMPORT_TOTAL_BYTES.saturating_sub(total_bytes);
        let cap = MAX_FAVORITE_MARKER_BYTES.min(remaining);
        let bytes = super::upload::read_field_capped(field, cap).await?;
        total_bytes += bytes.len() as u64;
        uploads.push(UploadedFavoriteMarker {
            filename: uploaded_filename_basename(&raw_filename),
            bytes,
        });
    }

    Ok(uploads)
}

async fn import_favorites_markers(
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> Result<Json<FavoriteImportSummary>, StatusCode> {
    state
        .require_storage_ready_or_conflict("import favorites")
        .await?;

    let uploads = read_uploaded_markers(&mut multipart).await?;
    if uploads.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }

    let mut summary = FavoriteImportSummary::default();
    let mut candidates = Vec::new();
    for upload in uploads {
        let Some(parsed) = parse_favorite_marker_filename(&upload.filename) else {
            summary.skipped.push(FavoriteImportSkip::InvalidFilename {
                filename: upload.filename,
            });
            continue;
        };
        if !validate_favorite_marker_content(&upload.bytes) {
            summary.skipped.push(FavoriteImportSkip::InvalidContent {
                filename: upload.filename,
            });
            continue;
        }
        candidates.push(FavoriteImportCandidate {
            marker_filename: format!("{}@{}.fav", parsed.system, parsed.rom_filename),
            system: parsed.system,
            rom_filename: parsed.rom_filename,
        });
    }

    if !candidates.is_empty() {
        let keys: Vec<(String, String)> = candidates
            .iter()
            .map(|candidate| (candidate.system.clone(), candidate.rom_filename.clone()))
            .collect();
        // Validate against the local library index, and reuse its canonical
        // ROM path as the marker content so imported favorites launch with the
        // same path shape as favorites created from the UI.
        let lookup = state
            .library_reader
            .read(move |conn| LibraryDb::lookup_game_entries(conn, &keys))
            .await;
        let entries = match lookup {
            Some(Ok(entries)) => entries,
            Some(Err(e)) => {
                tracing::error!("favorite import: library lookup failed: {e}");
                return Err(StatusCode::INTERNAL_SERVER_ERROR);
            }
            None => {
                tracing::error!("favorite import: library read pool unavailable");
                return Err(StatusCode::INTERNAL_SERVER_ERROR);
            }
        };
        let rom_paths: HashMap<(String, String), String> = entries
            .into_iter()
            .filter(|(_, entry)| !entry.rom_path.trim().is_empty())
            .map(|(key, entry)| (key, entry.rom_path))
            .collect();

        let imported = store_import_favorites(&state.storage(), candidates, rom_paths)
            .await
            .map_err(|e| {
                tracing::error!("favorite import failed: {e}");
                StatusCode::INTERNAL_SERVER_ERROR
            })?;
        summary.added = imported.added;
        summary.skipped.extend(imported.skipped);
    }

    if summary.added > 0 {
        invalidate_favorites(&state).await;
    }
    tracing::info!(
        "Imported favorites: {} added, {} skipped",
        summary.added,
        summary.skipped.len()
    );
    Ok(Json(summary))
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
            store_remove_favorite(&state.storage(), &payload.filename, Some(sub))
                .map_err(|_| StatusCode::NOT_FOUND)?;
        }
        _ => {
            store_remove_favorite_everywhere(&state.storage(), &payload.filename)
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
    let count =
        store_group_by_system(&state.storage()).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    invalidate_favorites(&state).await;
    Ok(Json(serde_json::json!({ "moved": count })))
}

async fn flatten_all_favorites(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    state
        .require_storage_ready_or_conflict("flatten favorites")
        .await?;
    let count =
        store_flatten_favorites(&state.storage()).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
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
    let is_fav = store_is_favorite(&state.storage(), &system, &rom_filename).await;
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

#[cfg(test)]
mod tests {
    use super::uploaded_filename_basename;

    #[test]
    fn uploaded_filename_basename_strips_directory_prefixes() {
        assert_eq!(
            uploaded_filename_basename("nintendo_nes@TestGame.nes.fav"),
            "nintendo_nes@TestGame.nes.fav"
        );
        assert_eq!(
            uploaded_filename_basename("C:\\fakepath\\nintendo_nes@TestGame.nes.fav"),
            "nintendo_nes@TestGame.nes.fav"
        );
        assert_eq!(
            uploaded_filename_basename("favorites/classics/nintendo_nes@TestGame.nes.fav"),
            "nintendo_nes@TestGame.nes.fav"
        );
        assert_eq!(uploaded_filename_basename("../../evil.fav"), "evil.fav");
    }
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/favorites/import",
            post(import_favorites_markers)
                .layer(DefaultBodyLimit::max(MAX_FAVORITE_IMPORT_REQUEST_BYTES)),
        )
        .route("/favorites", get(list_favorites))
        .route("/favorites", post(add_favorite))
        .route("/favorites", delete(remove_favorite))
        .route("/favorites/group", put(group_favorites))
        .route("/favorites/flatten", put(flatten_all_favorites))
        .route("/favorites/:system", get(list_system_favorites))
        .route(
            "/favorites/check/:system/:rom_filename",
            get(check_favorite),
        )
}
