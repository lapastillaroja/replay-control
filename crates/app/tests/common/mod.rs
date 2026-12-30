#![cfg(feature = "ssr")]
#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use replay_control_app::api::AppState;
use replay_control_core::arcade_board::ArcadeBoard;
use replay_control_core::runtime_env::HostKind;
use replay_control_core::systems::visible_systems;
use replay_control_core_server::library_db::{GameEntry, LibraryDb};

static TEST_COUNTER: AtomicU32 = AtomicU32::new(0);

/// RAII test environment: creates a temp ROM layout + `AppState`, removes
/// the tmpdir on drop.
pub struct TestEnv {
    pub tmp: PathBuf,
    pub state: AppState,
}

impl TestEnv {
    /// Production populates L2 from the background pipeline before the
    /// first HTTP request lands. Integration tests skip the pipeline,
    /// so we mirror its effect here. Without it, the read-only GET
    /// handlers would return empty lists for every fixture system.
    pub async fn new() -> Self {
        let tmp = create_test_storage();
        let state = test_app_state(&tmp);
        populate_test_library(&state).await;
        Self { tmp, state }
    }
}

async fn populate_test_library(state: &replay_control_app::api::AppState) {
    let storage = state.storage();
    let region_pref = state.region_preference();
    let region_secondary = state.region_preference_secondary();
    let pool = state.library_writer.clone();

    for system in visible_systems() {
        let system_dir = storage.roms_dir().join(system.folder_name);
        if !system_dir.exists() {
            continue;
        }
        let _ = state
            .library
            .scan_and_reconcile_system(
                &storage,
                system.folder_name,
                region_pref,
                region_secondary,
                &pool,
            )
            .await;
    }
}

/// Build a minimal NES `GameEntry` for seeding, with the content-relevant fields
/// (genre/base_title/is_mature/genre_group) set and everything else defaulted.
pub fn nes_entry(filename: &str, base_title: &str, genre: &str, is_mature: bool) -> GameEntry {
    GameEntry {
        system: "nintendo_nes".to_string(),
        rom_filename: filename.to_string(),
        rom_path: format!("roms/nintendo_nes/{filename}"),
        display_name: Some(base_title.to_string()),
        genre: Some(genre.to_string()),
        genre_group: genre.to_string(),
        base_title: base_title.to_string(),
        region: "usa".to_string(),
        is_mature,
        ..Default::default()
    }
}

pub fn arcade_entry(
    filename: &str,
    title: &str,
    developer: &str,
    board: Option<ArcadeBoard>,
) -> GameEntry {
    GameEntry {
        system: "arcade_fbneo".to_string(),
        rom_filename: filename.to_string(),
        rom_path: format!("roms/arcade_fbneo/{filename}"),
        display_name: Some(title.to_string()),
        base_title: title.to_string(),
        genre: Some("Fighting".to_string()),
        genre_group: "Fighting".to_string(),
        developer: developer.to_string(),
        board,
        ..Default::default()
    }
}

/// Seed a whole system's library rows directly (bypassing the scan) so tests can
/// create entries with specific content flags. `save_system_entries` is a
/// full-system sync (it drops rows not in this batch), so pass ALL entries for
/// the system at once. Visible to the read pool immediately — both pools share
/// the per-storage `library.db`.
pub async fn seed_system(state: &AppState, system: &str, entries: Vec<GameEntry>) {
    let system = system.to_string();
    state
        .library_writer
        .try_write(move |conn| LibraryDb::save_system_entries(conn, &system, &entries, None))
        .await
        .expect("library write pool")
        .expect("save_system_entries");
}

impl Drop for TestEnv {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.tmp);
    }
}

fn create_test_storage() -> PathBuf {
    let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!("replay-integ-{}-{id}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);

    // Create directory structure
    for dir in &[
        "roms/_favorites",
        "roms/_recent",
        "roms/nintendo_nes",
        "roms/sega_smd",
        ".replay-control/media",
        "config",
    ] {
        std::fs::create_dir_all(tmp.join(dir)).unwrap();
    }

    // Create fake ROM files
    std::fs::write(tmp.join("roms/nintendo_nes/TestGame.nes"), b"fake").unwrap();
    std::fs::write(tmp.join("roms/nintendo_nes/AnotherGame (USA).nes"), b"fake").unwrap();
    std::fs::write(
        tmp.join("roms/sega_smd/Sonic The Hedgehog (USA).md"),
        b"fake",
    )
    .unwrap();

    // Minimal config
    std::fs::write(tmp.join("config/replay.cfg"), "storage_mode=sd\n").unwrap();

    tmp
}

fn test_app_state(tmp: &std::path::Path) -> AppState {
    AppState::new(
        HostKind::Standalone,
        Some(tmp.to_string_lossy().into_owned()),
        None,
        None,
    )
    .unwrap()
}

/// Build the full application router (API + server functions + SSR fallback).
/// Requires that server functions have been registered and the Leptos executor
/// has been initialized.
pub fn test_router(state: AppState) -> axum::Router {
    let leptos_options = leptos::config::LeptosOptions::builder()
        .output_name("replay_control_app")
        .site_root("target/site")
        .site_pkg_dir("pkg")
        .build();
    replay_control_app::api::build_router(state, leptos_options)
}

/// Build the full application router plus the production no-storage guard.
pub fn test_guarded_router(state: AppState) -> axum::Router {
    let app = test_router(state.clone());
    replay_control_app::api::with_storage_guard(app, state)
}

/// Build an API-only router (no SSR fallback, no server function handler).
/// Useful for tests that only exercise REST API routes.
pub fn test_api_router(state: AppState) -> axum::Router {
    axum::Router::new()
        .nest(
            "/api",
            axum::Router::new()
                .merge(replay_control_app::api::system_info::routes())
                .merge(replay_control_app::api::roms::routes())
                .merge(replay_control_app::api::favorites::routes())
                .merge(replay_control_app::api::recents::routes()),
        )
        .with_state(state)
}

/// Register all server functions needed for testing.
/// Must be called once per test process (safe to call multiple times).
pub fn register_server_fns() {
    use replay_control_app::server_fns;

    server_fn::axum::register_explicit::<server_fns::GetInfo>();
    server_fn::axum::register_explicit::<server_fns::GetLiveStats>();
    server_fn::axum::register_explicit::<server_fns::GetAuthStatus>();
    server_fn::axum::register_explicit::<server_fns::GetRcInsiders>();
    server_fn::axum::register_explicit::<server_fns::SelectInterface>();
    server_fn::axum::register_explicit::<server_fns::ChangeRcInsiderCode>();
    server_fn::axum::register_explicit::<server_fns::LoginWithReplayCode>();
    server_fn::axum::register_explicit::<server_fns::LoginAdmin>();
    server_fn::axum::register_explicit::<server_fns::CompleteFirstSetup>();
    server_fn::axum::register_explicit::<server_fns::DowngradeAdminToUser>();
    server_fn::axum::register_explicit::<server_fns::Logout>();
    server_fn::axum::register_explicit::<server_fns::LogoutAllBrowsers>();
    server_fn::axum::register_explicit::<server_fns::GetHostKind>();
    server_fn::axum::register_explicit::<server_fns::GetSystems>();
    server_fn::axum::register_explicit::<server_fns::GetFavorites>();
    server_fn::axum::register_explicit::<server_fns::GetRecents>();
    server_fn::axum::register_explicit::<server_fns::DeleteRecent>();
    server_fn::axum::register_explicit::<server_fns::AddFavorite>();
    server_fn::axum::register_explicit::<server_fns::RemoveFavorite>();
    server_fn::axum::register_explicit::<server_fns::GroupFavorites>();
    server_fn::axum::register_explicit::<server_fns::FlattenFavorites>();
    server_fn::axum::register_explicit::<server_fns::GetRomsPage>();
    server_fn::axum::register_explicit::<server_fns::GetSystemFavorites>();
    server_fn::axum::register_explicit::<server_fns::DeleteRom>();
    server_fn::axum::register_explicit::<server_fns::GetRomDetail>();
    server_fn::axum::register_explicit::<server_fns::DeleteUserCapture>();
    server_fn::axum::register_explicit::<server_fns::GetUserCaptures>();
    server_fn::axum::register_explicit::<server_fns::RenameRom>();
    server_fn::axum::register_explicit::<server_fns::GetRomFileGroup>();
    server_fn::axum::register_explicit::<server_fns::LaunchGame>();
    server_fn::axum::register_explicit::<server_fns::ResumeGame>();
    server_fn::axum::register_explicit::<server_fns::RefreshStorage>();
    server_fn::axum::register_explicit::<server_fns::GetWifiConfig>();
    server_fn::axum::register_explicit::<server_fns::SaveWifiConfig>();
    server_fn::axum::register_explicit::<server_fns::GetNfsConfig>();
    server_fn::axum::register_explicit::<server_fns::SaveNfsConfig>();
    server_fn::axum::register_explicit::<server_fns::GetRetroachievementsConfig>();
    server_fn::axum::register_explicit::<server_fns::SaveRetroachievementsConfigAndRestart>();
    server_fn::axum::register_explicit::<server_fns::RebootSystem>();
    server_fn::axum::register_explicit::<server_fns::OrganizeFavorites>();
    server_fn::axum::register_explicit::<server_fns::GetSkins>();
    server_fn::axum::register_explicit::<server_fns::SetSkin>();
    server_fn::axum::register_explicit::<server_fns::SetSkinSync>();
    server_fn::axum::register_explicit::<server_fns::GetHostname>();
    server_fn::axum::register_explicit::<server_fns::SaveHostname>();
    server_fn::axum::register_explicit::<server_fns::ChangeRootPassword>();
    server_fn::axum::register_explicit::<server_fns::GetTlsCertificateInfo>();
    server_fn::axum::register_explicit::<server_fns::RegenerateTlsCertificateInfo>();
    server_fn::axum::register_explicit::<server_fns::ClearMetadata>();
    server_fn::axum::register_explicit::<server_fns::RegenerateMetadata>();
    server_fn::axum::register_explicit::<server_fns::DownloadMetadata>();
    server_fn::axum::register_explicit::<server_fns::ClearImages>();
    server_fn::axum::register_explicit::<server_fns::CleanupOrphanedImages>();
    server_fn::axum::register_explicit::<server_fns::GetSystemLogs>();
    server_fn::axum::register_explicit::<server_fns::GetLogLevelConfig>();
    server_fn::axum::register_explicit::<server_fns::SaveLogLevelConfig>();
    server_fn::axum::register_explicit::<server_fns::GetGameVideos>();
    server_fn::axum::register_explicit::<server_fns::GetProviderGameVideos>();
    server_fn::axum::register_explicit::<server_fns::AddGameVideo>();
    server_fn::axum::register_explicit::<server_fns::RemoveGameVideo>();
    server_fn::axum::register_explicit::<server_fns::SearchGameVideos>();
    server_fn::axum::register_explicit::<server_fns::GetGameResourceLinks>();
    server_fn::axum::register_explicit::<server_fns::AddGameResourceLink>();
    server_fn::axum::register_explicit::<server_fns::RemoveGameResourceLink>();
    server_fn::axum::register_explicit::<server_fns::GetCollection>();
    server_fn::axum::register_explicit::<server_fns::GetPlaylists>();
    server_fn::axum::register_explicit::<server_fns::GetPlaylist>();
    server_fn::axum::register_explicit::<server_fns::GetPlaylistName>();
    server_fn::axum::register_explicit::<server_fns::GetPlaylistShortcuts>();
    server_fn::axum::register_explicit::<server_fns::ChangePlaylist>();
    server_fn::axum::register_explicit::<server_fns::GlobalSearch>();
    server_fn::axum::register_explicit::<server_fns::GetAllGenres>();
    server_fn::axum::register_explicit::<server_fns::GetSystemGenres>();
    server_fn::axum::register_explicit::<server_fns::RandomGame>();
    server_fn::axum::register_explicit::<server_fns::RandomGameForSystem>();
    server_fn::axum::register_explicit::<server_fns::RandomSearchMatch>();
    server_fn::axum::register_explicit::<server_fns::SearchByDeveloper>();
    server_fn::axum::register_explicit::<server_fns::SearchByBoard>();
    server_fn::axum::register_explicit::<server_fns::GetRegionPreference>();
    server_fn::axum::register_explicit::<server_fns::SaveRegionPreference>();
    server_fn::axum::register_explicit::<server_fns::GetRegionPreferenceSecondary>();
    server_fn::axum::register_explicit::<server_fns::SaveRegionPreferenceSecondary>();
    server_fn::axum::register_explicit::<server_fns::GetFontSize>();
    server_fn::axum::register_explicit::<server_fns::SaveFontSize>();
    server_fn::axum::register_explicit::<server_fns::GetRecommendations>();
    server_fn::axum::register_explicit::<server_fns::GetFavoritesRecommendations>();
    server_fn::axum::register_explicit::<server_fns::UpdateThumbnails>();
    server_fn::axum::register_explicit::<server_fns::CancelThumbnailUpdate>();
    server_fn::axum::register_explicit::<server_fns::ClearThumbnailIndex>();
    server_fn::axum::register_explicit::<server_fns::GetGithubApiKey>();
    server_fn::axum::register_explicit::<server_fns::SaveGithubApiKey>();
    server_fn::axum::register_explicit::<server_fns::GetBoxartVariants>();
    server_fn::axum::register_explicit::<server_fns::SetBoxartOverride>();
    server_fn::axum::register_explicit::<server_fns::ResetBoxartOverride>();
    server_fn::axum::register_explicit::<server_fns::GetRelatedGames>();
    server_fn::axum::register_explicit::<server_fns::RebuildCorruptLibrary>();
    server_fn::axum::register_explicit::<server_fns::RebuildGameLibrary>();
    server_fn::axum::register_explicit::<server_fns::RepairCorruptUserData>();
    server_fn::axum::register_explicit::<server_fns::RestoreUserDataBackup>();
    server_fn::axum::register_explicit::<server_fns::CheckForUpdates>();
    server_fn::axum::register_explicit::<server_fns::GetUpdateChannel>();
    server_fn::axum::register_explicit::<server_fns::SaveUpdateChannel>();
    server_fn::axum::register_explicit::<server_fns::SkipVersion>();
    server_fn::axum::register_explicit::<server_fns::StartUpdate>();
    server_fn::axum::register_explicit::<server_fns::RescanGameLibrary>();
    server_fn::axum::register_explicit::<server_fns::GetSetupStatus>();
    server_fn::axum::register_explicit::<server_fns::DismissSetup>();
    server_fn::axum::register_explicit::<server_fns::GetReplayApiStatus>();
    server_fn::axum::register_explicit::<server_fns::GetLibraryPlaytime>();
    server_fn::axum::register_explicit::<server_fns::GetGamePlaytime>();
    server_fn::axum::register_explicit::<server_fns::ReprobeReplayApi>();
    server_fn::axum::register_explicit::<server_fns::VerifyReplayApiToken>();
    server_fn::axum::register_explicit::<server_fns::EnableReplayApiAssisted>();
    server_fn::axum::register_explicit::<server_fns::GetMetadataLibraryOverview>();
    server_fn::axum::register_explicit::<server_fns::GetMetadataPageSnapshot>();
    server_fn::axum::register_explicit::<server_fns::GetGameDocuments>();
    server_fn::axum::register_explicit::<server_fns::GetLocalManuals>();
    server_fn::axum::register_explicit::<server_fns::GetGameManualSuggestions>();
    server_fn::axum::register_explicit::<server_fns::DownloadManual>();
    server_fn::axum::register_explicit::<server_fns::DeleteManual>();
    server_fn::axum::register_explicit::<server_fns::GetLanguagePreference>();
    server_fn::axum::register_explicit::<server_fns::SaveLanguagePreference>();
    server_fn::axum::register_explicit::<server_fns::GetPreferredLanguages>();
    server_fn::axum::register_explicit::<server_fns::GetLocale>();
    server_fn::axum::register_explicit::<server_fns::SaveLocale>();
    server_fn::axum::register_explicit::<server_fns::GetAnalyticsPreference>();
    server_fn::axum::register_explicit::<server_fns::SaveAnalyticsPreference>();
    server_fn::axum::register_explicit::<server_fns::StartSetupMetadataDownloads>();
    server_fn::axum::register_explicit::<server_fns::GetReplayosSettings>();
    server_fn::axum::register_explicit::<server_fns::PowerOffReplayosDevice>();
    server_fn::axum::register_explicit::<server_fns::RestartReplayosGame>();
    server_fn::axum::register_explicit::<server_fns::SaveReplayosKioskMode>();
    server_fn::axum::register_explicit::<server_fns::GetSaveStateSlots>();
    server_fn::axum::register_explicit::<server_fns::SendReplayPlayerCommand>();
    server_fn::axum::register_explicit::<server_fns::SendReplayosMessage>();
}

/// Initialize the Leptos async executor for SSR.
/// Safe to call multiple times (only the first call takes effect).
pub fn init_executor() {
    let _ = any_spawner::Executor::init_tokio();
}

/// Helper to assert a response has status 200 and parse the JSON body.
pub async fn assert_json_ok(resp: axum::http::Response<axum::body::Body>) -> serde_json::Value {
    use http_body_util::BodyExt;

    assert_eq!(resp.status(), axum::http::StatusCode::OK);
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&body).unwrap()
}
