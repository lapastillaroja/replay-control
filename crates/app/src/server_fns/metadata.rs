use super::*;
#[cfg(feature = "ssr")]
use replay_control_core::auth::AuthRole;
#[cfg(feature = "ssr")]
use replay_control_core_server::auth::{PasswordSubject, verify_os_password};
#[cfg(feature = "ssr")]
use replay_control_core_server::external_metadata::{clear_launchbox, launchbox_game_count};
#[cfg(feature = "ssr")]
use replay_control_core_server::library_db::LibraryDb;
#[cfg(feature = "ssr")]
use replay_control_core_server::replay_service::packaged_standalone;
#[cfg(feature = "ssr")]
use replay_control_core_server::settings::write_setup_dismissed;
#[cfg(feature = "ssr")]
use replay_control_core_server::thumbnail_manifest;

/// Status of the first-run setup checklist.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetupStatus {
    /// Whether the setup card should be shown.
    pub show_setup: bool,
    /// LaunchBox metadata has been imported.
    pub has_metadata: bool,
    /// Thumbnail index has entries.
    pub has_thumbnail_index: bool,
    /// Running on RePlayOS.
    pub is_replayos: bool,
    /// A standalone package has a browser-selected library root.
    #[serde(default)]
    pub has_storage_step: bool,
    /// Current browser has admin access.
    #[serde(default)]
    pub admin_access: bool,
    /// RePlayOS Net Control integration is connected and ready.
    pub replay_api_active: bool,
    /// The device still accepts the factory default root password.
    pub default_root_password_active: bool,
}

/// Check whether the first-run setup card should be displayed.
/// Fast path: if the user has dismissed it (and not forced), returns
/// immediately with `show_setup: false` (no DB I/O).
/// Pass `force: true` (via `/?setup` query param) to always show the card —
/// the real `has_metadata` / `has_thumbnail_index` values are still queried
/// so the UI can label buttons "Update" instead of "Start".
// TODO: this spans auth role, Net Control, root password, and metadata/thumbnail
// state — it isn't metadata-specific. Consider moving it (and `SetupStatus`) to
// its own setup module, e.g. server_fns/setup.rs.
#[server(prefix = "/sfn")]
pub async fn get_setup_status(force: bool) -> Result<SetupStatus, ServerFnError> {
    let state = super::app_state()?;
    let is_replayos = state.host.is_replayos();
    let has_storage_step = packaged_standalone(state.host);
    let admin_access = super::auth::current_auth_role(&state).await? == AuthRole::Admin;

    // Invited (non-admin) users on the device only browse and play games; the
    // setup checklist is admin-only work and would just confuse them, so never
    // show it to them — not even with ?setup. This also keeps the metadata scan
    // and the password KDF off the non-admin request path.
    if is_replayos && !admin_access {
        return Ok(SetupStatus {
            show_setup: false,
            has_metadata: true,
            has_thumbnail_index: true,
            is_replayos,
            has_storage_step,
            admin_access: false,
            replay_api_active: true,
            default_root_password_active: false,
        });
    }

    if !force {
        let dismissed = state
            .prefs
            .read()
            .expect("prefs lock poisoned")
            .setup_dismissed;
        if dismissed {
            return Ok(SetupStatus {
                show_setup: false,
                has_metadata: true,
                has_thumbnail_index: true,
                is_replayos,
                has_storage_step,
                admin_access,
                replay_api_active: true,
                default_root_password_active: false,
            });
        }
    }

    let (has_metadata, has_thumbnail_index) = setup_metadata_status(&state).await;
    let replay_api_active = match state.replay_api.as_ref() {
        Some(api) if api.status().is_active() => true,
        Some(api) if api.client().has_token() => api.probe().await.is_active(),
        _ => false,
    };
    let default_root_password_active =
        is_replayos && verify_os_password(PasswordSubject::Root, "replayos").unwrap_or(false);

    let show_setup = force
        || !has_metadata
        || !has_thumbnail_index
        || (is_replayos && (!replay_api_active || default_root_password_active));

    Ok(SetupStatus {
        show_setup,
        has_metadata,
        has_thumbnail_index,
        is_replayos,
        has_storage_step,
        admin_access,
        replay_api_active,
        default_root_password_active,
    })
}

#[cfg(feature = "ssr")]
async fn setup_metadata_status(state: &crate::api::AppState) -> (bool, bool) {
    let has_metadata = state
        .external_metadata_reader
        .read(|conn| launchbox_game_count(conn).unwrap_or(0) > 0)
        .await
        .unwrap_or(false);

    let has_thumbnail_index = state
        .external_metadata_reader
        .read(thumbnail_manifest::all_repos_imported)
        .await
        .unwrap_or(false);

    (has_metadata, has_thumbnail_index)
}

/// Start missing setup metadata sources from one UI action. LaunchBox metadata
/// runs before the libretro thumbnail manifest because enrichment can use it
/// immediately.
#[server(prefix = "/sfn")]
pub async fn start_setup_metadata_downloads() -> Result<(), ServerFnError> {
    let state = super::app_state()?;
    super::require_storage_mutation_allowed(&state, "set up metadata").await?;

    let (has_metadata, has_thumbnail_index) = setup_metadata_status(&state).await;
    if has_metadata && has_thumbnail_index {
        return Ok(());
    }
    crate::api::background::spawn_setup_metadata_downloads(
        state,
        !has_metadata,
        !has_thumbnail_index,
    );
    Ok(())
}

/// Dismiss the first-run setup checklist. Persists to settings.cfg and
/// updates the in-memory cached prefs so subsequent SSR renders skip the DB check.
#[server(prefix = "/sfn")]
pub async fn dismiss_setup() -> Result<(), ServerFnError> {
    let state = super::app_state()?;
    write_setup_dismissed(&state.settings, true).map_err(|e| ServerFnError::new(e.to_string()))?;
    state
        .prefs
        .write()
        .expect("prefs lock poisoned")
        .setup_dismissed = true;
    Ok(())
}

// Re-export progress types from the activity module (SSR) or types module (WASM).
#[cfg(feature = "ssr")]
pub use crate::api::activity::{
    Activity, IdentityPhase, IdentityProgress, MaintenanceKind, RebuildPhase, RebuildProgress,
    RefreshMetadataPhase, RefreshMetadataProgress, StartupPhase, ThumbnailPhase, ThumbnailProgress,
};
#[cfg(not(feature = "ssr"))]
pub use crate::types::{
    Activity, IdentityPhase, IdentityProgress, MaintenanceKind, RebuildPhase, RebuildProgress,
    RefreshMetadataPhase, RefreshMetadataProgress, StartupPhase, ThumbnailPhase, ThumbnailProgress,
};

pub use replay_control_core::library_db::{
    CountBucket, DownloadedThumbnailStats, DriverStatusCounts, ImportProgress, ImportState,
    ImportStats, LibrarySummary, MetadataStats, SystemCoverage, SystemStatsRefreshState,
};

/// Aggregated `/settings/game-library` payload. Server-side this is built from
/// DB-backed stats plus off-pool helpers; clients render six panels from one
/// resource. See `api/library/metadata_snapshot.rs`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MetadataPageSnapshot {
    pub stats: MetadataStats,
    pub data_source: super::DataSourceSummary,
    pub image_stats: DownloadedThumbnailStats,
    pub builtin_stats: BuiltinDbStats,
}

/// Fast library-only payload for the top of `/settings/game-library`.
/// Reads only `game_library_system_stats`, so it can render while slower
/// media/data-source stats continue loading.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MetadataLibraryOverview {
    pub library_summary: LibrarySummary,
    pub coverage: Vec<SystemCoverage>,
    /// Storage type tag (e.g. `"sd"`, `"usb"`, `"nvme"`, `"nfs"`).
    pub storage_kind: String,
}

#[server(prefix = "/sfn")]
pub async fn get_metadata_library_overview() -> Result<MetadataLibraryOverview, ServerFnError> {
    let state = super::app_state()?;
    let storage_kind = format!("{:?}", state.storage().kind).to_lowercase();
    let overview = match state
        .library_reader
        .try_read(LibraryDb::library_overview_from_system_stats)
        .await
    {
        Ok(Ok((library_summary, coverage))) => MetadataLibraryOverview {
            library_summary,
            coverage,
            storage_kind,
        },
        Ok(Err(e)) => {
            tracing::warn!("metadata library overview query failed: {e}");
            MetadataLibraryOverview {
                storage_kind,
                ..Default::default()
            }
        }
        Err(e) => {
            tracing::warn!("metadata library overview read failed: {e}");
            MetadataLibraryOverview {
                storage_kind,
                ..Default::default()
            }
        }
    };
    Ok(overview)
}

/// Full metadata page data-source payload. Library summary/coverage use
/// `get_metadata_library_overview` so they do not wait for this slower
/// snapshot.
#[server(prefix = "/sfn")]
pub async fn get_metadata_page_snapshot() -> Result<MetadataPageSnapshot, ServerFnError> {
    let state = super::app_state()?;
    Ok(crate::api::library::metadata_snapshot::compute(&state).await)
}

/// Stats for the bundled catalog (arcade, game, and series reference data).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BuiltinDbStats {
    pub arcade_entries: usize,
    pub arcade_mame_version: String,
    pub game_rom_entries: usize,
    pub game_system_count: usize,
    pub wikidata_series_entries: usize,
    pub wikidata_series_count: usize,
    pub manual_resource_entries: usize,
    pub mister_manual_resource_entries: usize,
    pub retrokit_manual_resource_entries: usize,
    pub shmups_wiki_resource_entries: usize,
    pub shmups_wiki_strategy_guide_entries: usize,
    pub shmups_wiki_video_index_entries: usize,
}

/// Clear imported provider metadata and reset the XML hash stamp so the next
/// boot re-parses LaunchBox metadata from disk.
#[server(prefix = "/sfn")]
pub async fn clear_metadata() -> Result<(), ServerFnError> {
    let state = super::app_state()?;
    super::require_storage_mutation_allowed(&state, "clear metadata").await?;

    let _guard = state
        .try_start_activity(crate::api::Activity::Maintenance {
            kind: crate::api::MaintenanceKind::ClearMetadata,
        })
        .map_err(|e| ServerFnError::new(e.to_string()))?;

    state
        .external_metadata_writer
        .try_write(|conn| clear_launchbox(conn))
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?
        .map_err(|e| ServerFnError::new(e.to_string()))?;

    Ok(())
}

/// Clear LaunchBox metadata and re-trigger the boot-time refresh path.
/// The XML hash stamp is wiped so the next pipeline tick re-parses.
#[server(prefix = "/sfn")]
pub async fn regenerate_metadata() -> Result<(), ServerFnError> {
    let state = super::app_state()?;
    super::require_storage_mutation_allowed(&state, "regenerate metadata").await?;
    state
        .external_metadata_writer
        .try_write(|conn| clear_launchbox(conn))
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?
        .map_err(|e| ServerFnError::new(e.to_string()))?;
    crate::api::background::spawn_external_metadata_refresh(state.clone());
    Ok(())
}

/// Download LaunchBox metadata from the internet, extract, then trigger
/// the standard refresh path.
#[server(prefix = "/sfn")]
pub async fn download_metadata() -> Result<(), ServerFnError> {
    let state = super::app_state()?;
    super::require_storage_mutation_allowed(&state, "download metadata").await?;
    crate::api::background::spawn_external_metadata_download_and_refresh(state.clone());
    Ok(())
}

/// Rescan the game library: walk ROM directories and reconcile each visible
/// system to current disk state, applying additions, updates, and removals
/// without clearing the whole library first.
///
/// Per-system semantics:
/// - **Local storage** (SD/USB/NVMe): a missing top-level system folder is
///   treated as a user-initiated deletion and reconciled to empty (stored
///   rows are dropped, meta updates to `rom_count=0`).
/// - **NFS storage**: a missing top-level system folder is ambiguous (could
///   be a transient mount blip or a real remote-side delete) and returns
///   `Err`; stored rows are preserved.
/// - Any FS read error mid-walk returns `Err` and preserves stored state on
///   every storage kind.
#[server(prefix = "/sfn")]
pub async fn rescan_game_library() -> Result<(), ServerFnError> {
    use crate::api::activity::RebuildProgress;

    let state = super::app_state()?;
    super::require_storage_mutation_allowed(&state, "rescan the game library").await?;

    let guard = state
        .try_start_activity(crate::api::Activity::Rebuild {
            progress: RebuildProgress::initial(true),
        })
        .map_err(|e| ServerFnError::new(e.to_string()))?;

    state.library.invalidate_in_memory_views().await;
    state.invalidate_user_caches().await;

    crate::api::background::spawn_populate(&state, guard, true);
    Ok(())
}

/// Rebuild the game library: strict-reconciles every visible system from disk
/// and enriches each successful scan without pre-clearing the durable library rows.
#[server(prefix = "/sfn")]
pub async fn rebuild_game_library() -> Result<(), ServerFnError> {
    use crate::api::activity::RebuildProgress;

    let state = super::app_state()?;
    super::require_storage_mutation_allowed(&state, "rebuild the game library").await?;

    let guard = state
        .try_start_activity(crate::api::Activity::Rebuild {
            progress: RebuildProgress::initial(false),
        })
        .map_err(|e| ServerFnError::new(e.to_string()))?;

    // Clear in-memory/user caches only. **Do not pre-clear durable rows** — under the
    // strict reconcile rule, each per-system scan replaces stored rows only on
    // success and preserves stored rows on FS error. Pre-clearing destroys the
    // fallback rows, reopening the "rebuild during NFS hiccup wipes
    // your library" vector.
    state.library.invalidate_in_memory_views().await;
    state.invalidate_user_caches().await;

    crate::api::background::spawn_populate(&state, guard, false);
    Ok(())
}

// ── Corruption status & recovery ──────────────────────────────────

/// Corruption status for both databases.
///
/// Pushed to clients via `ConfigEvent::CorruptionChanged` on `/sse/config`
/// (see `api::ConfigEvent`); also included in the stream's `init` payload.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CorruptionStatus {
    pub library_corrupt: bool,
    pub user_data_corrupt: bool,
    pub user_data_backup_exists: bool,
}

/// Rebuild a corrupt library database: close, delete, reopen, trigger pipeline.
/// The library DB is rebuildable — no data loss.
#[server(prefix = "/sfn")]
pub async fn rebuild_corrupt_library() -> Result<(), ServerFnError> {
    let state = super::app_state()?;
    let _commit = super::user_data_mutation(&state, "rebuild the corrupt library").await?;
    if !state.library_reader.is_corrupt() {
        return Err(ServerFnError::new("Library database is not corrupt"));
    }

    let db_path = state.library_reader.db_path();
    tracing::info!("Rebuilding corrupt library DB at {}", db_path.display());

    // Drain in-flight ops, unlink files, and reopen with a fresh empty
    // schema — single atomic lifecycle transition. The previous
    // close/unlink/reopen choreography raced in-flight reads.
    if !state.library_writer.reset_to_empty().await {
        return Err(ServerFnError::new(
            "Failed to reopen library DB after rebuild",
        ));
    }
    // library.db was already recreated by reset_to_empty; only drop in-memory views.
    state.library.invalidate_in_memory_views().await;
    state
        .refresh_active_covers()
        .await
        .map_err(ServerFnError::new)?;
    // Trigger background re-import if XML exists.
    crate::api::background::spawn_external_metadata_refresh(state.clone());
    Ok(())
}

/// Repair a corrupt user_data database: close, delete, reopen with fresh schema.
/// Warning: box art overrides and saved videos will be lost.
#[server(prefix = "/sfn")]
pub async fn repair_corrupt_user_data() -> Result<(), ServerFnError> {
    let state = super::app_state()?;
    let _commit = super::user_data_mutation(&state, "repair user data").await?;
    if !state.user_data_reader.is_corrupt() {
        return Err(ServerFnError::new("User data database is not corrupt"));
    }

    let db_path = state.user_data_reader.db_path();
    tracing::info!("Repairing corrupt user data DB at {}", db_path.display());

    if !state.user_data_writer.reset_to_empty().await {
        return Err(ServerFnError::new(
            "Failed to reopen user data DB after repair",
        ));
    }
    state
        .refresh_active_covers()
        .await
        .map_err(ServerFnError::new)
}

/// Restore user_data.db from the startup backup.
/// Falls back to repair (fresh DB) if the backup is also corrupt.
#[server(prefix = "/sfn")]
pub async fn restore_user_data_backup() -> Result<(), ServerFnError> {
    let state = super::app_state()?;
    let _commit = super::user_data_mutation(&state, "restore user data").await?;
    if !state.user_data_reader.is_corrupt() {
        return Err(ServerFnError::new("User data database is not corrupt"));
    }

    let db_path = state.user_data_reader.db_path();
    let backup_path = db_path.with_extension("db.bak");
    if !backup_path.exists() {
        return Err(ServerFnError::new("No backup file found"));
    }

    tracing::info!(
        "Restoring user data DB from backup at {}",
        backup_path.display()
    );

    // Drain → copy backup over current DB → reopen.
    if !state.user_data_writer.replace_with_file(&backup_path).await {
        // Restored copy is also corrupt — fall back to fresh DB.
        tracing::warn!("Restored user_data.db backup is also corrupt, creating fresh DB");
        if !state.user_data_writer.reset_to_empty().await {
            return Err(ServerFnError::new(
                "Failed to reopen user data DB after restore",
            ));
        }
    }
    state
        .refresh_active_covers()
        .await
        .map_err(ServerFnError::new)
}
