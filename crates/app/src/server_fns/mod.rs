use replay_control_core::arcade_board::ArcadeBoard;
use replay_control_core::runtime_env::HostKind;
#[cfg(feature = "ssr")]
use replay_control_core_server::boxart::resolve_effective_box_art_url;
#[cfg(feature = "ssr")]
use replay_control_core_server::library_db::{GameEntry, LibraryDb, LibraryResourceLink};
#[cfg(feature = "ssr")]
use replay_control_core_server::storage::StorageLocation;
#[cfg(feature = "ssr")]
use replay_control_core_server::thumbnails::{
    ThumbnailKind, community, is_valid_image, resolve_image_on_disk,
};
#[cfg(feature = "ssr")]
use replay_control_core_server::user_data_db::UserDataDb;

mod auth;
mod boxart;
mod collection;
mod playlists;
pub use playlists::*;
mod favorites;
mod images;
mod insiders;
mod manuals;
mod metadata;
pub(crate) mod recommendations;
mod related;
mod replay_api;
mod resources;
mod roms;
mod save_states;
mod search;
mod settings;
mod system;
mod thumbnails;
mod videos;

pub use auth::*;
pub use boxart::*;
pub use collection::*;
pub use favorites::*;
pub use images::*;
pub use insiders::*;
pub use manuals::*;
pub use metadata::*;
pub use recommendations::*;
pub use related::*;
pub use replay_api::*;
pub use resources::*;
pub use roms::*;
pub use save_states::*;
pub use search::*;
pub use settings::*;
pub use system::*;
pub use thumbnails::*;
pub use videos::*;

use leptos::prelude::*;
use serde::{Deserialize, Serialize};
use server_fn::ServerFnError;

pub use replay_control_core::favorites::OrganizeCriteria;

pub const PAGE_SIZE: usize = 100;

/// Fetch the per-request [`crate::api::AppState`] provided by the server-fn
/// handler.
///
/// Call this ONCE at the top of a `#[server]` fn body and thread `&AppState`
/// into everything below. Never call it from helpers or after an `.await`:
/// the reactive owner can be disposed mid-request (client disconnect), in
/// which case this returns an error instead of panicking the way
/// `expect_context` would.
#[cfg(feature = "ssr")]
pub(crate) fn app_state() -> Result<crate::api::AppState, ServerFnError> {
    use_context::<crate::api::AppState>()
        .ok_or_else(|| ServerFnError::new("request state unavailable"))
}

/// Extract region preference strings from AppState for SQL queries.
#[cfg(feature = "ssr")]
pub(crate) fn region_strings(state: &crate::api::AppState) -> (String, String) {
    let pref = state.region_preference();
    let sec = state.region_preference_secondary();
    (
        pref.as_str().to_string(),
        sec.map(|r| r.as_str()).unwrap_or("").to_string(),
    )
}

#[cfg(feature = "ssr")]
pub(crate) async fn require_storage_mutation_allowed(
    state: &crate::api::AppState,
    action: &str,
) -> Result<(), ServerFnError> {
    state
        .require_configured_storage_ready_for_mutation(action)
        .await
        .map_err(ServerFnError::new)
}

#[cfg(feature = "ssr")]
async fn user_data_mutation<'a>(
    state: &'a crate::api::AppState,
    action: &str,
) -> Result<tokio::sync::MutexGuard<'a, ()>, ServerFnError> {
    let generation = state.storage_generation();
    require_storage_mutation_allowed(state, action).await?;
    state
        .user_data_commit(generation)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))
}

#[cfg(feature = "ssr")]
pub(crate) async fn library_for_mutation(
    state: &crate::api::AppState,
    action: &str,
    expected: &str,
) -> Result<StorageLocation, ServerFnError> {
    require_storage_mutation_allowed(state, action).await?;
    let storage = state.storage();
    if storage.library_key() != expected {
        return Err(ServerFnError::new(
            "Library changed. Reload the page and try again.",
        ));
    }
    Ok(storage)
}

/// Lightweight entry for ROM list views (game browser, search results).
///
/// Unlike `GameInfo` (which carries full metadata for the detail page),
/// this contains only the fields needed to render a ROM row in a list.
/// `display_name` is always resolved (never None) so the UI never needs
/// to fall back to the filename.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RomListEntry {
    pub system: String,
    pub rom_filename: String,
    pub rom_path: String,
    /// Always resolved — either from arcade_db, game_db, or filename derivation.
    pub display_name: String,
    pub size_bytes: u64,
    pub is_m3u: bool,
    #[serde(default)]
    pub is_favorite: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub box_art_url: Option<String>,
    /// Arcade driver emulation status (Working/Imperfect/Preliminary/Unknown).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver_status: Option<String>,
    /// Curated arcade hardware board (e.g. `CPS-2 (Capcom)`), for arcade games
    /// with a mapped board. None for console games and unmapped arcade ROMs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board: Option<ArcadeBoard>,
    /// Game rating (0.0-5.0 scale), from library DB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<f32>,
    /// Maximum number of players, from game_db or arcade_db.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub players: Option<u8>,
    /// Genre string for display (e.g., "Platform", "Beat 'em Up").
    #[serde(default)]
    pub genre: String,
}

/// Convert a slice of `GameEntry` rows into enriched `RomListEntry` values.
///
/// The only enrichment left is the favorites overlay (one membership check
/// against the cached favorites); box art and all other metadata fields
/// (genre, rating, players, driver_status) are already populated on
/// `GameEntry` from the `game_library` table.
#[cfg(feature = "ssr")]
pub(crate) async fn enrich_game_entries(
    state: &crate::api::AppState,
    entries: Vec<GameEntry>,
) -> Vec<RomListEntry> {
    let storage = state.storage();
    let keys: Vec<(String, String)> = entries
        .iter()
        .map(|e| (e.system.clone(), e.rom_filename.clone()))
        .collect();
    let favorited = state.library.favorited_entries(&storage, &keys).await;

    entries
        .into_iter()
        .zip(keys)
        .map(|(entry, key)| RomListEntry {
            is_favorite: favorited.contains(&key),
            display_name: entry
                .display_name
                .unwrap_or_else(|| entry.rom_filename.clone()),
            system: entry.system,
            rom_filename: entry.rom_filename,
            rom_path: entry.rom_path,
            size_bytes: entry.size_bytes,
            is_m3u: entry.is_m3u,
            box_art_url: entry.box_art_url,
            driver_status: entry.driver_status,
            board: entry.board,
            rating: entry.rating,
            players: entry.players,
            genre: entry.genre_group,
        })
        .collect()
}

/// Unified game metadata returned by server functions.
/// Populated from arcade_db or game_db depending on the system,
/// but consumers never need to know which source was used.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameInfo {
    // --- Identity (always present) ---
    pub system: String,
    pub system_display: String,
    pub rom_filename: String,
    pub rom_path: String,
    pub display_name: String,

    // --- Common metadata (from either DB) ---
    pub year: String,
    /// Full release date (ISO 8601 partial/full: `"YYYY"`, `"YYYY-MM"`, or `"YYYY-MM-DD"`).
    /// None if unknown. Populated from the region-resolved `release_date` column.
    pub release_date: Option<String>,
    /// Precision of `release_date`.
    pub release_precision: Option<replay_control_core::DatePrecision>,
    /// Which region the resolver picked for this date (UI hint; e.g., `"usa" | "japan"`).
    pub release_region_used: Option<String>,
    pub genre: String,
    pub developer: String,
    pub players: u8,
    /// Whether this game supports cooperative play.
    pub cooperative: bool,

    // --- Arcade-specific (None for non-arcade) ---
    pub rotation: Option<String>,
    pub driver_status: Option<String>,
    pub is_clone: Option<bool>,
    pub parent_rom: Option<String>,
    pub arcade_category: Option<String>,
    /// True when arcade category data marks this entry as mature/adult.
    #[serde(default)]
    pub is_mature: bool,
    /// Curated hardware-board label (e.g. "CPS-2 (Capcom)"). None for
    /// non-arcade systems and for arcade ROMs whose driver sourcefile isn't
    /// mapped in `arcade_board`.
    pub arcade_board: Option<String>,
    /// `ArcadeBoard::as_tag()` slug for the board above, used to link the
    /// detail-page board value to `/search?board=<tag>`. Present whenever
    /// `arcade_board` is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arcade_board_tag: Option<String>,

    // --- Console-specific (None for arcade) ---
    pub region: Option<String>,

    /// RetroAchievements game id, or empty when the game has no
    /// RetroAchievements set. Drives the "RetroAchievements" detail pill.
    #[serde(default)]
    pub ra_id: String,

    /// Number of achievements in the RetroAchievements set for this game (0
    /// when there's no set). Shown next to the RetroAchievements pill.
    #[serde(default)]
    pub ra_count: u32,

    // --- External metadata (from local external metadata DB, None if not yet fetched) ---
    pub description: Option<String>,
    pub rating: Option<f32>,
    pub publisher: Option<String>,

    // --- Image URLs (relative paths under /media/) ---
    pub box_art_url: Option<String>,
    pub screenshot_url: Option<String>,
    pub title_url: Option<String>,
}

/// System info returned by get_info server function.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemInfo {
    pub storage_kind: String,
    pub storage_root: String,
    pub disk_total_bytes: u64,
    pub disk_used_bytes: u64,
    pub disk_available_bytes: u64,
    pub total_systems: usize,
    pub systems_with_games: usize,
    pub total_games: usize,
    pub total_favorites: usize,
    pub ethernet_ip: Option<String>,
    pub wifi_ip: Option<String>,
    /// Device hardware basics, read from the OS. Populated only on the device
    /// (`None` in standalone mode); rendered in the Settings "System" section.
    pub model: Option<String>,
    pub cpu_temperature_c: Option<f64>,
    pub available_ram_mb: Option<u64>,
    /// Whether the app is running on the RePlayOS device or in standalone mode.
    /// Drives gating of device-only settings (Wi-Fi, NFS, reboot, …).
    pub host: HostKind,
}

/// Live-updating system stats for the settings page.
///
/// Skips library DB queries and library counts — only the fields that change at
/// the OS level (disk, network, CPU temp, RAM). Used by `get_live_stats()`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemLiveStats {
    pub storage_kind: String,
    pub storage_root: String,
    pub disk_total_bytes: u64,
    pub disk_used_bytes: u64,
    pub disk_available_bytes: u64,
    pub ethernet_ip: Option<String>,
    pub wifi_ip: Option<String>,
    /// Hardware MAC of the wired / wireless interface, read from sysfs. Present
    /// whenever the adapter exists (independent of link state); `None` only when
    /// there is no such interface. Static — does not change at runtime.
    pub ethernet_mac: Option<String>,
    pub wifi_mac: Option<String>,
    pub model: Option<String>,
    pub cpu_temperature_c: Option<f64>,
    pub available_ram_mb: Option<u64>,
    pub uptime_seconds: u64,
}

// Re-export types for use in components.
pub use replay_control_core::favorites::Favorite;
pub use replay_control_core::game_ref::GameRef;
pub use replay_control_core::recents::RecentEntry;
pub use replay_control_core::roms::{RomEntry, SystemSummary};

/// Strip the Leptos "error running server function: " prefix from server errors.
pub fn format_error(e: server_fn::ServerFnError) -> String {
    let msg = e.to_string();
    msg.strip_prefix("error running server function: ")
        .unwrap_or(&msg)
        .to_string()
}

/// Map an internal error to a user-facing [`ServerFnError`], logging the full
/// detail server-side while returning only `context` to the client.
///
/// The core `Error` / `io::Error` `Display` embeds absolute device paths (e.g.
/// `IO error at /var/lib/replay-control/...`, `ROM not found: /media/...`), so
/// passing `e.to_string()` straight into a `ServerFnError` leaks the
/// filesystem layout into a UI toast. Use this instead of
/// `ServerFnError::new(e.to_string())` for any error that can carry a path.
#[cfg(feature = "ssr")]
pub(crate) fn to_user_error(context: &str, e: impl std::fmt::Display) -> ServerFnError {
    tracing::error!("{context}: {e}");
    ServerFnError::new(context.to_string())
}

/// Stable, content-derived id for a saved URL (`urlhash:<sha256-hex>`).
/// Shared by the manuals and resources server functions.
#[cfg(feature = "ssr")]
pub(crate) fn stable_url_id(url: &str) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, url.as_bytes());
    let mut out = String::from("urlhash:");
    for byte in digest.as_ref() {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Current wall-clock time as whole seconds since the Unix epoch.
#[cfg(feature = "ssr")]
pub(crate) fn unix_now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Build full game metadata for the detail page from a `GameEntry` (DB source of truth).
///
/// Unlike the old `resolve_game_info()` which re-derived metadata from baked-in
/// databases, this reads directly from the enriched `GameEntry` stored in
/// `game_library`. Arcade-only fields (rotation, parent_rom, arcade_category)
/// are supplemented from `arcade_db` (cheap static lookups).
#[cfg(feature = "ssr")]
/// Returns the assembled [`GameInfo`] plus the arcade display name it already
/// resolved from the catalog (`None` for non-arcade or unmatched ROMs), so
/// callers that also need it (the box-art variant count) don't repeat the
/// same catalog lookup.
pub(crate) async fn build_game_detail(
    state: &crate::api::AppState,
    entry: &GameEntry,
) -> (GameInfo, Option<String>, Vec<LibraryResourceLink>) {
    use replay_control_core::systems;
    use replay_control_core_server::{arcade_db, game_db};

    let system_display = systems::system_display_name(&entry.system);
    let is_arcade = systems::is_arcade_system(&entry.system);

    // RetroAchievements count for the resolved ra_id (read-time catalog lookup,
    // keyed by the ra_id already stored on the library row). 0 when no set.
    let ra_count = game_db::lookup_ra_count_by_ra_id(&entry.ra_id).await;

    // Arcade-only fields from static arcade_db lookup.
    let (rotation, parent_rom, arcade_category, arcade_display, arcade_board, arcade_board_tag) =
        if is_arcade {
            let stem = replay_control_core::title_utils::filename_stem(&entry.rom_filename);
            match arcade_db::lookup_arcade_game(&entry.system, stem).await {
                Some(info) => {
                    let rotation = match info.rotation {
                        arcade_db::Rotation::Horizontal => "Horizontal",
                        arcade_db::Rotation::Vertical => "Vertical",
                        arcade_db::Rotation::Unknown => "Unknown",
                    };
                    let parent = if info.is_clone {
                        Some(info.parent.to_string())
                    } else {
                        None
                    };
                    let category = if info.category.is_empty() {
                        None
                    } else {
                        Some(info.category.to_string())
                    };
                    let board = info.board.map(|b| b.display_label());
                    let board_tag = info.board.map(|b| b.as_tag().to_string());
                    (
                        Some(rotation.to_string()),
                        parent,
                        category,
                        Some(info.display_name),
                        board,
                        board_tag,
                    )
                }
                None => (None, None, None, None, None, None),
            }
        } else {
            (None, None, None, None, None, None)
        };

    let mut info = GameInfo {
        system: entry.system.clone(),
        system_display,
        rom_filename: entry.rom_filename.clone(),
        rom_path: entry.rom_path.clone(),
        display_name: entry
            .display_name
            .clone()
            .unwrap_or_else(|| entry.rom_filename.clone()),
        year: entry
            .release_year()
            .map(|y| y.to_string())
            .unwrap_or_default(),
        release_date: entry.release_date.clone(),
        release_precision: entry.release_precision,
        release_region_used: entry.release_region_used.clone(),
        genre: entry
            .genre
            .clone()
            .unwrap_or_else(|| entry.genre_group.clone()),
        developer: entry.developer.clone(),
        players: entry.players.unwrap_or(0),
        cooperative: entry.cooperative,
        rotation,
        driver_status: entry.driver_status.clone(),
        is_clone: if is_arcade {
            Some(entry.is_clone)
        } else {
            None
        },
        parent_rom,
        arcade_category,
        is_mature: entry.is_mature,
        arcade_board,
        arcade_board_tag,
        region: if entry.region.is_empty() {
            None
        } else {
            Some(entry.region.clone())
        },
        ra_id: entry.ra_id.clone(),
        ra_count,
        description: None,
        rating: entry.rating,
        publisher: None,
        box_art_url: entry.box_art_url.clone(),
        screenshot_url: None,
        title_url: None,
    };

    // Enrich with detail-only fields not stored in GameEntry.
    let links = enrich_detail_fields(state, &mut info, arcade_display.as_deref()).await;

    (info, arcade_display, links)
}

/// Enrich a `GameInfo` with detail-page-only fields not stored in `GameEntry`.
///
/// Fetches from `game_metadata` table: description, publisher, screenshot/title paths.
/// Handles box art override from `user_data_db` and filesystem fallback for
/// screenshots/title screens.
#[cfg(feature = "ssr")]
async fn enrich_detail_fields(
    state: &crate::api::AppState,
    info: &mut GameInfo,
    arcade_display: Option<&str>,
) -> Vec<LibraryResourceLink> {
    info.box_art_url = resolve_box_art_url(
        state,
        &info.system,
        &info.rom_filename,
        info.box_art_url.as_deref(),
        arcade_display,
    )
    .await;

    let system = info.system.clone();
    let rom = info.rom_filename.clone();
    let (meta, resources) = state
        .library_reader
        .read(move |conn| {
            (
                LibraryDb::lookup_description(conn, &system, &rom)
                    .ok()
                    .flatten(),
                LibraryDb::game_resources_for_rom(conn, &system, &rom).unwrap_or_default(),
            )
        })
        .await
        .unwrap_or_default();
    if let Some(meta) = meta {
        info.description = meta.description;
        info.publisher = meta.publisher;
    }
    let base = state.storage().rc_dir().join("media").join(&info.system);
    let mut links = Vec::new();
    for row in resources {
        if let Some((kind, image)) = community::image_for(&row) {
            let target = match kind {
                ThumbnailKind::Title => &mut info.title_url,
                ThumbnailKind::Snap => &mut info.screenshot_url,
                ThumbnailKind::Boxart => continue,
            };
            let relative = image.relative_path(kind);
            if is_valid_image(base.join(&relative)).await {
                *target = Some(format!("/media/{}/{relative}", info.system));
            }
        } else {
            links.push(row.into());
        }
    }
    for (kind, target) in [
        (ThumbnailKind::Title, &mut info.title_url),
        (ThumbnailKind::Snap, &mut info.screenshot_url),
    ] {
        if target.is_none() {
            *target = resolve_image_on_disk(
                &state.thumbnail_directories,
                arcade_display.map(str::to_owned),
                base.clone(),
                kind.media_dir(),
                info.rom_filename.clone(),
            )
            .await
            .map(|path| format!("/media/{}/{path}", info.system));
        }
    }
    links
}

/// Batch-fetch library rows for `(system, rom_filename)` keys in one reader
/// trip. The shared front half of every "overlay library data onto a marker
/// list" path (recents, favorites, core API entries); consumers pick the
/// fields they need from the returned map.
#[cfg(feature = "ssr")]
pub(crate) async fn lookup_entries_by_keys(
    state: &crate::api::AppState,
    keys: Vec<(String, String)>,
) -> std::collections::HashMap<(String, String), GameEntry> {
    state
        .library_reader
        .read(move |conn| LibraryDb::lookup_game_entries(conn, &keys).unwrap_or_default())
        .await
        .unwrap_or_default()
}

/// `base_title` plus its alias titles (cross-name sharing for manuals, videos,
/// and resource links). One library read. `get_rom_detail` resolves this once
/// and threads it into every bundled section read — the standalone section
/// endpoints resolve it themselves.
#[cfg(feature = "ssr")]
pub(crate) async fn resolve_shared_titles(
    state: &crate::api::AppState,
    system: &str,
    base_title: &str,
) -> Vec<String> {
    let mut all_titles = vec![base_title.to_string()];
    if let Some(aliases) = state
        .library_reader
        .read({
            let system = system.to_string();
            let base_title = base_title.to_string();
            move |conn| LibraryDb::alias_base_titles(conn, &system, &base_title)
        })
        .await
    {
        all_titles.extend(aliases);
    }
    all_titles
}

/// One-kind `library_game_resource` read for a ROM, as wire-shaped links.
/// Used by the standalone section endpoints; the detail-page bundle instead
/// partitions the full-row load it already has. Fallible so each endpoint
/// keeps its own error semantics (provider videos propagate pool/SQL errors;
/// manual suggestions degrade to empty).
#[cfg(feature = "ssr")]
pub(crate) async fn game_resource_rows(
    state: &crate::api::AppState,
    system: &str,
    rom_filename: &str,
    kind: &'static str,
) -> Result<Vec<LibraryResourceLink>, ServerFnError> {
    state
        .library_reader
        .read({
            let system = system.to_string();
            let rom_filename = rom_filename.to_string();
            move |conn| LibraryDb::game_resources(conn, &system, &rom_filename, kind)
        })
        .await
        .ok_or_else(|| ServerFnError::new("Cannot open library DB"))?
        .map_err(|e| ServerFnError::new(e.to_string()))
        .map(|rows| rows.into_iter().map(LibraryResourceLink::from).collect())
}

/// Box-art override from `user_data.db` — user-selected art beats everything.
/// Shared by every box-art resolution path (detail page, now-playing, boxart
/// picker) so the pool-read boilerplate lives in exactly one place.
#[cfg(feature = "ssr")]
pub(crate) async fn read_boxart_override(
    state: &crate::api::AppState,
    system: &str,
    rom_filename: &str,
) -> Option<String> {
    state
        .user_data_reader
        .read({
            let system = system.to_string();
            let rom_filename = rom_filename.to_string();
            move |conn| {
                UserDataDb::get_override(conn, &system, &rom_filename)
                    .ok()
                    .flatten()
            }
        })
        .await
        .flatten()
}

/// Resolve a ROM's box-art URL with the standard precedence: user override,
/// then the library-enriched `existing_url`, then filesystem fallback.
#[cfg(feature = "ssr")]
pub(crate) async fn resolve_box_art_url(
    state: &crate::api::AppState,
    system: &str,
    rom_filename: &str,
    existing_url: Option<&str>,
    arcade_display: Option<&str>,
) -> Option<String> {
    let override_path = read_boxart_override(state, system, rom_filename).await;
    resolve_effective_box_art_url(
        &state.thumbnail_directories,
        &state.storage().rc_dir(),
        system,
        rom_filename,
        existing_url,
        arcade_display,
        override_path.as_deref(),
    )
    .await
}
