use super::*;
#[cfg(feature = "ssr")]
use replay_control_core::systems::system_thumbnail_repos;
#[cfg(feature = "ssr")]
use replay_control_core_server::{
    arcade_db,
    enrichment::format_box_art_url,
    external_metadata, thumbnail_manifest,
    thumbnails::{self, ThumbnailKind},
};

/// A box art variant returned to the UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoxArtVariant {
    pub filename: String,
    pub region_label: String,
    pub is_downloaded: bool,
    pub image_url: Option<String>,
    pub is_active: bool,
}

/// Get all available box art variants for a ROM.
#[server(prefix = "/sfn")]
pub async fn get_boxart_variants(
    system: String,
    rom_filename: String,
) -> Result<Vec<BoxArtVariant>, ServerFnError> {
    let state = super::app_state()?;
    let storage = state.storage();

    let arcade_display = arcade_db::display_name_if_arcade(&system, &rom_filename).await;

    // Resolve the current active box art URL first.
    let active_url = crate::server_fns::resolve_box_art_url(
        &state,
        &system,
        &rom_filename,
        None,
        arcade_display.as_deref(),
    )
    .await;

    // Gracefully return empty when the DB is temporarily unavailable
    // (e.g., during a metadata import or thumbnail update operation).
    let storage_root = storage.root.clone();
    let Some(core_variants) = state
        .external_metadata_reader
        .read({
            move |em_conn| {
                thumbnail_manifest::find_boxart_variants(
                    em_conn,
                    &system,
                    &rom_filename,
                    arcade_display.as_deref(),
                    &storage_root,
                    active_url.as_deref(),
                )
            }
        })
        .await
    else {
        return Ok(Vec::new());
    };

    let variants = core_variants
        .into_iter()
        .map(|v| BoxArtVariant {
            filename: v.filename,
            region_label: v.region_label,
            is_downloaded: v.is_downloaded,
            image_url: Some(v.image_url),
            is_active: v.is_active,
        })
        .collect();

    Ok(variants)
}

/// Set a box art override: downloads the variant if needed, persists the choice.
/// Returns the new image URL.
#[server(prefix = "/sfn")]
pub async fn set_boxart_override(
    system: String,
    rom_filename: String,
    variant_filename: String,
) -> Result<String, ServerFnError> {
    let state = super::app_state()?;
    let generation = state.storage_generation();
    super::require_storage_mutation_allowed(&state, "set box art").await?;
    let storage = state.storage();

    // Look up the variant in the thumbnail index to get repo/branch info.
    let manifest_match = {
        let repo_names = system_thumbnail_repos(&system)
            .ok_or_else(|| ServerFnError::new(format!("No thumbnail repo for {system}")))?;

        let variant_fn = variant_filename.clone();
        state
            .external_metadata_reader
            .read(move |em_conn| {
                for display_name in repo_names {
                    let url_name = thumbnails::repo_url_name(display_name);
                    let source_name = thumbnails::libretro_source_name(display_name);

                    let branch = external_metadata::get_data_source(em_conn, &source_name)
                        .ok()
                        .flatten()
                        .and_then(|s| s.branch)
                        .unwrap_or_else(|| "master".to_string());

                    let entries = external_metadata::query_thumbnail_manifest(
                        em_conn,
                        &source_name,
                        ThumbnailKind::Boxart.repo_dir(),
                    )
                    .unwrap_or_default();

                    if let Some(entry) = entries.iter().find(|e| e.filename == variant_fn) {
                        return Some(thumbnail_manifest::ManifestMatch {
                            filename: variant_fn,
                            is_symlink: entry.symlink_target.is_some(),
                            repo_url_name: url_name,
                            branch,
                        });
                    }
                }
                None
            })
            .await
            .flatten()
            .ok_or_else(|| {
                ServerFnError::new(format!(
                    "Variant '{}' not found in thumbnail index",
                    variant_filename
                ))
            })?
    };

    // Check if already downloaded; if not, download it.
    let media_dir = storage
        .rc_dir()
        .join("media")
        .join(&system)
        .join(ThumbnailKind::Boxart.media_dir());
    let local_path = media_dir.join(format!("{variant_filename}.png"));
    let is_valid = thumbnails::is_valid_image(local_path).await;

    if !is_valid {
        let bytes = thumbnail_manifest::download_thumbnail(
            &manifest_match,
            ThumbnailKind::Boxart.repo_dir(),
        )
        .await
        .map_err(|e| ServerFnError::new(format!("Download failed: {e}")))?;

        thumbnail_manifest::save_thumbnail(
            &storage.root,
            &system,
            ThumbnailKind::Boxart,
            &manifest_match.filename,
            bytes,
        )
        .await
        .map_err(|e| ServerFnError::new(format!("Save failed: {e}")))?;
    }

    let _commit = state
        .user_data_commit(generation)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;
    let boxart_dir = ThumbnailKind::Boxart.media_dir();
    let override_path = format!("{boxart_dir}/{variant_filename}.png");
    let image_url = format_box_art_url(&system, &override_path);
    state
        .user_data_writer
        .try_write(move |conn| {
            UserDataDb::set_override(conn, &system, &rom_filename, &override_path)
        })
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?
        .map_err(|e| ServerFnError::new(e.to_string()))?;

    state
        .refresh_active_covers()
        .await
        .map_err(ServerFnError::new)?;
    Ok(image_url)
}

/// Clear a box art override, reverting to the auto-matched default.
#[server(prefix = "/sfn")]
pub async fn reset_boxart_override(
    system: String,
    rom_filename: String,
) -> Result<(), ServerFnError> {
    let state = super::app_state()?;
    let _commit = super::user_data_mutation(&state, "reset box art").await?;

    state
        .user_data_writer
        .try_write(move |conn| UserDataDb::remove_override(conn, &system, &rom_filename))
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?
        .map_err(|e| ServerFnError::new(e.to_string()))?;

    state
        .refresh_active_covers()
        .await
        .map_err(ServerFnError::new)
}
