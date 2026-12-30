pub mod activity;
pub mod analytics;
pub mod background;
pub(crate) mod core_api;
pub mod db_pools;
pub mod export;
pub mod favorites;
pub(crate) mod library;
pub(crate) mod library_systems;
mod mountinfo_watcher;
pub mod now_playing;
pub mod recents;
pub mod replay_api;
pub mod response_cache;
pub mod roms;
pub mod system_info;
pub mod thumbnail_orchestrator;
pub mod thumbnail_pipeline;
pub mod updates;
pub mod upload;

pub use activity::{Activity, ActivityGuard, MaintenanceKind, StartupPhase};
pub use library::LibraryService;
pub use replay_control_core_server::db_pool::{DbError, DbPool, rusqlite};
pub use thumbnail_pipeline::ThumbnailPipeline;

/// Cache-control header values for static asset responses.
pub const CACHE_1H: &str = "public, max-age=3600";
pub const CACHE_1D: &str = "public, max-age=86400";
pub const CACHE_IMMUTABLE: &str = "public, max-age=31536000, immutable";
pub const CACHE_REVALIDATE: &str = "public, max-age=0, must-revalidate";
pub const CACHE_PRIVATE_1D: &str = "private, max-age=86400";
pub const CACHE_PRIVATE_REVALIDATE: &str = "private, max-age=0, must-revalidate";
pub const CACHE_PRIVATE_IMMUTABLE: &str = "private, max-age=31536000, immutable";

/// Read pool size for the library DB. WAL on ext4 SD lets concurrent reads
/// actually parallelise. Two readers with 2 MiB caches were the best
/// memory/runtime tradeoff measured on the large NFS test library.
const LIBRARY_READ_POOL_SIZE: usize = 2;
const LIBRARY_READ_CACHE_KIB: i64 = 2048;
const LIBRARY_WRITE_CACHE_KIB: i64 = 2048;

/// Read pool size for the user_data DB. The DB lives on the ROM storage,
/// which can be DELETE-mode (exFAT/NFS); extra readers don't help there
/// and writers need exclusive access to the rollback journal.
const USER_DATA_READ_POOL_SIZE: usize = 1;

/// Read pool size for the host-global external_metadata DB. Metadata
/// snapshots, thumbnail planning, enrichment, box art variants, and metadata
/// server functions all read from here. Two readers keep short UI reads moving
/// while one longer background read is active.
const EXTERNAL_METADATA_READ_POOL_SIZE: usize = 2;
const EXTERNAL_METADATA_READ_CACHE_KIB: i64 = 2048;
const EXTERNAL_METADATA_WRITE_CACHE_KIB: i64 = 2048;

fn env_usize(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|v| *v > 0)
        .unwrap_or(default)
}

fn env_i64(name: &str, default: i64) -> i64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse::<i64>().ok())
        .filter(|v| *v > 0)
        .unwrap_or(default)
}

fn library_read_pool_size() -> usize {
    env_usize("REPLAY_LIBRARY_READ_POOL_SIZE", LIBRARY_READ_POOL_SIZE)
}

fn library_read_cache_kib() -> i64 {
    env_i64("REPLAY_LIBRARY_READ_CACHE_KIB", LIBRARY_READ_CACHE_KIB)
}

fn library_write_cache_kib() -> i64 {
    env_i64("REPLAY_LIBRARY_WRITE_CACHE_KIB", LIBRARY_WRITE_CACHE_KIB)
}

fn external_metadata_read_pool_size() -> usize {
    env_usize(
        "REPLAY_EXTERNAL_METADATA_READ_POOL_SIZE",
        EXTERNAL_METADATA_READ_POOL_SIZE,
    )
}

fn external_metadata_read_cache_kib() -> i64 {
    env_i64(
        "REPLAY_EXTERNAL_METADATA_READ_CACHE_KIB",
        EXTERNAL_METADATA_READ_CACHE_KIB,
    )
}

fn external_metadata_write_cache_kib() -> i64 {
    env_i64(
        "REPLAY_EXTERNAL_METADATA_WRITE_CACHE_KIB",
        EXTERNAL_METADATA_WRITE_CACHE_KIB,
    )
}

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::Duration;
use tokio::sync::{Mutex, MutexGuard};
use tokio::time::timeout;

use replay_control_core::error::{Error as CoreError, Result as CoreResult};
use replay_control_core::insiders::Access;
use replay_control_core::runtime_env::HostKind;
use replay_control_core::skins::{SkinId, theme_css};
use replay_control_core::update::UpdateCheck;
use replay_control_core_server::auth::{AuthStore, LoginRateLimiter};
use replay_control_core_server::config::{ReplayConfig, replay_config_path};
use replay_control_core_server::data_dir::DataDir;
use replay_control_core_server::insiders::Insiders;
use replay_control_core_server::roms::{StorageProbe, probe_storage_ready};
use replay_control_core_server::settings::{UserPreferences, repositories};
use replay_control_core_server::storage::{StorageKind, StorageLocation};
use replay_control_core_server::thumbnails::ThumbnailDirectories;
use replay_control_core_server::update::read_available_update;
use replay_control_core_server::{
    library_db::LibraryDb, user_data::location, user_data_db::UserDataDb,
};

pub use crate::types::{RomWatcherStatus, StorageStatus, storage_kind_label};

/// Config change events pushed to clients via the `/sse/config` broadcast channel.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(tag = "type")]
pub enum ConfigEvent {
    InsiderChanged {
        access: Access,
    },
    SkinChanged {
        skin_id: SkinId,
        skin_css: Option<String>,
    },
    StorageChanged {
        storage_kind: String,
        library_key: String,
    },
    UpdatesChecked {
        updates: UpdateCheck,
    },
    CorruptionChanged {
        library_corrupt: bool,
        user_data_corrupt: bool,
        user_data_backup_exists: bool,
    },
    AssetHealthChanged {
        issues: Vec<replay_control_core::asset_health::AssetHealthIssue>,
    },
    StorageStatusChanged {
        status: StorageStatus,
    },
    RomWatcherStatusChanged {
        status: RomWatcherStatus,
    },
    ReplayApiStatusChanged {
        status: replay_control_core::replay_api::ReplayApiStatus,
    },
}

/// Shared application state.
#[derive(Clone)]
pub struct AppState {
    pub storage: Arc<std::sync::RwLock<Option<StorageLocation>>>,
    pub storage_status: Arc<std::sync::RwLock<StorageStatus>>,
    pub rom_watcher_status: Arc<std::sync::RwLock<RomWatcherStatus>>,
    /// Last-known-good parsed `replay.cfg`. `None` means no readable config:
    /// on the device that is the `ConfigUnavailable` state; off-device it is
    /// normal (config-dependent features are disabled). Never an empty
    /// fabrication.
    pub replay_config: Arc<std::sync::RwLock<Option<ReplayConfig>>>,
    pub library: Arc<LibraryService>,
    /// Response-level cache for assembled recommendation payloads.
    pub response_cache: Arc<response_cache::ResponseCache>,
    pub thumbnail_directories: ThumbnailDirectories,
    pub host: HostKind,
    standalone_root: Option<PathBuf>,
    /// Resolved settings store (owns the directory path for settings.cfg).
    pub settings: replay_control_core_server::settings::SettingsStore,
    /// Resolved data directory (per-host root for storage-id-keyed library DBs).
    pub data_dir: DataDir,
    /// Host-local authentication runtime. Sessions never live on ROM storage.
    pub auth: AuthRuntime,
    pub insiders: Arc<Insiders>,
    /// Cached user preferences (skin, locale, region, font size).
    /// Loaded once at startup; updated in-memory on every settings change.
    pub prefs: Arc<std::sync::RwLock<UserPreferences>>,
    /// Library DB read handle. Type-fenced — readers cannot write.
    /// See `api/db_pools.rs`.
    pub library_reader: db_pools::LibraryReadPool,
    /// Library DB write handle. Holds the same underlying pool as
    /// `library_reader`; only background, scan, watcher, and explicit
    /// user-action paths should hold a writer.
    pub library_writer: db_pools::LibraryWritePool,
    /// User data DB read handle.
    pub user_data_reader: db_pools::UserDataReadPool,
    /// User data DB write handle. Server-fn user actions (favorites,
    /// box-art override, video add/remove, recents append) and
    /// destructive recovery paths (`repair_corrupt_user_data`,
    /// `restore_user_data_backup`) are the only legitimate writers.
    pub user_data_writer: db_pools::UserDataWritePool,
    /// Host-global external metadata DB read handle.
    pub external_metadata_reader: db_pools::ExternalMetadataReadPool,
    /// Host-global external metadata DB write handle. Only the
    /// LaunchBox refresh path and the libretro manifest refresh path
    /// should hold this; SSR/HTTP read handlers must use the reader.
    pub external_metadata_writer: db_pools::ExternalMetadataWritePool,
    /// Thumbnail pipeline (index + download operations).
    pub thumbnails: Arc<ThumbnailPipeline>,
    /// Single coordinator for all thumbnail-download work (bulk
    /// pre-fetch + on-demand): concurrency cap, dedup, and priority.
    /// See `api/thumbnail_orchestrator.rs`.
    pub thumbnail_orchestrator: Arc<thumbnail_orchestrator::ThumbnailDownloadOrchestrator>,
    /// Unified activity state: at most one activity at a time.
    /// Replaces `busy`, `busy_label`, `scanning`, and `rebuild_progress`.
    pub(crate) activity: Arc<std::sync::RwLock<Activity>>,
    /// Set once the boot library populate has finished at least once. Lets
    /// `/api/core/status` distinguish a genuinely-empty library (`ready`) from
    /// one that simply hasn't been scanned yet (an empty per-system map appears
    /// in both cases, and `activity` can't disambiguate — see the ~2s pre-Startup
    /// idle window). Never reset; a later rescan only touches per-system state.
    pub(crate) initial_populate_done: Arc<std::sync::atomic::AtomicBool>,
    pub updates: Arc<std::sync::RwLock<UpdateCheck>>,
    /// Broadcast channel for config change notifications (skin, storage).
    pub events_tx: tokio::sync::broadcast::Sender<ConfigEvent>,
    /// RePlayOS API integration (client + status machine). `None` in
    /// standalone mode — the absence is structural: off-device code cannot
    /// reach the API at all. See `api/replay_api.rs`.
    pub replay_api: Option<Arc<replay_api::ReplayApi>>,
    /// Broadcast channel for activity state changes (import, thumbnail, rebuild).
    pub activity_tx: tokio::sync::broadcast::Sender<Activity>,
    /// Current "Now Playing" session state.
    pub now_playing: Arc<std::sync::RwLock<crate::types::NowPlayingState>>,
    /// Broadcast channel for now-playing updates.
    pub now_playing_tx: tokio::sync::broadcast::Sender<crate::types::NowPlayingState>,
    /// Generation token for the local ROM filesystem watcher. Incrementing it
    /// asks any existing watcher task to stop before a storage swap starts a
    /// watcher for the new `roms/` path.
    pub(crate) rom_watcher_generation: Arc<AtomicU64>,
    /// Generation token for storage-bound scans. Incrementing it asks long
    /// rebuild/rescan/startup tasks to stop before writing into a DB that no
    /// longer belongs to the active storage.
    pub(crate) storage_generation: Arc<AtomicU64>,
    /// Mount instance whose databases are currently open. A replacement can
    /// appear at the same `/media/*` path without an observed unavailable tick.
    active_mount_signature: Arc<std::sync::RwLock<Option<String>>>,
    /// Config/mount events and retry ticks must not reopen storage pools at
    /// the same time. The lock covers config reload through activation.
    storage_redetect_lock: Arc<Mutex<()>>,
    nfs_probe: Arc<Mutex<()>>,
    /// Serializes deferred identity hashing batches. Hashing is intentionally
    /// background work, but multiple rebuild/rescan/startup batches must not
    /// compete with each other.
    pub(crate) identity_phase: Arc<tokio::sync::Mutex<()>>,
    /// Reportable health issues with shipped data assets (catalog schema
    /// mismatch today; future asset types via the release-asset-manifest plan).
    /// Populated at startup; consumed by the SSE init payload + the
    /// `<AssetHealthBanner>` UI component.
    pub asset_health:
        Arc<std::sync::RwLock<Vec<replay_control_core::asset_health::AssetHealthIssue>>>,
}

/// Runtime authentication services and cookie policy.
#[derive(Debug, Clone)]
pub struct AuthRuntime {
    pub store: AuthStore,
    /// User (Net Control code) login attempts.
    pub login_rate_limiter: LoginRateLimiter,
    /// Admin (device password) login attempts — separate counter so a flood of
    /// bad user codes can't lock out the admin recovery path, and vice versa.
    pub admin_login_rate_limiter: LoginRateLimiter,
    pub cookie_policy: SessionCookiePolicy,
}

impl AuthRuntime {
    fn open(data_dir: &DataDir) -> CoreResult<Self> {
        Ok(Self {
            store: AuthStore::open(data_dir)?,
            login_rate_limiter: LoginRateLimiter::default(),
            admin_login_rate_limiter: LoginRateLimiter::default(),
            cookie_policy: SessionCookiePolicy::secure(),
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SessionCookiePolicy {
    secure: bool,
}

impl SessionCookiePolicy {
    fn secure() -> Self {
        Self { secure: true }
    }

    pub fn allow_insecure_transport(&mut self) {
        self.secure = false;
    }

    pub fn secure_attribute(self) -> bool {
        self.secure
    }
}

/// Register a corruption-change callback on each pool.
///
/// Both pools share a closure that reads the latest combined corruption state
/// and broadcasts `ConfigEvent::CorruptionChanged` on `events_tx`. The closure
/// captures atomic flag handles and the user-data path handle (no `DbPool`
/// clones), so there is no Pool ↔ callback reference cycle.
fn register_corruption_callbacks(
    library_pool: &DbPool,
    user_data_pool: &DbPool,
    events_tx: tokio::sync::broadcast::Sender<ConfigEvent>,
) {
    use std::sync::atomic::Ordering;

    let lib_flag = library_pool.corrupt_flag();
    let ud_flag = user_data_pool.corrupt_flag();
    let ud_path = user_data_pool.db_path_handle();

    let make_cb = || {
        let lib_flag = lib_flag.clone();
        let ud_flag = ud_flag.clone();
        let ud_path = ud_path.clone();
        let tx = events_tx.clone();
        move || {
            let _ = tx.send(ConfigEvent::CorruptionChanged {
                library_corrupt: lib_flag.load(Ordering::Relaxed),
                user_data_corrupt: ud_flag.load(Ordering::Relaxed),
                user_data_backup_exists: ud_path
                    .read()
                    .ok()
                    .map(|p| p.with_extension("db.bak").exists())
                    .unwrap_or(false),
            });
        }
    };

    library_pool.set_corruption_callback(make_cb());
    user_data_pool.set_corruption_callback(make_cb());
}

/// User-data opener: drops the corruption probe flag, since `DbPool::reopen`
/// just needs the connection. The caller running the *initial* open in
/// `AppState::new` calls `open_at` directly so it can act on the flag.
fn open_user_data_db(db_path: &Path) -> CoreResult<rusqlite::Connection> {
    UserDataDb::open_at(db_path).map(|(c, _)| c)
}

/// Resolved per-storage DB paths after one-time pre-attach steps.
struct ResolvedDbPaths {
    library: PathBuf,
    user_data: PathBuf,
}

/// Called after mount readiness is confirmed, on startup and live switches.
fn prepare_storage_dbs(
    storage: &mut StorageLocation,
    data_dir: &DataDir,
    open_library: bool,
    still_selected: impl Fn(&StorageLocation) -> bool,
) -> Result<ResolvedDbPaths, String> {
    let storage_id = storage
        .identify()
        .map_err(|e| format!("Failed to assign storage id: {e}"))?;
    tracing::info!("Storage id: {storage_id}");

    let library = data_dir.library_db_path(&storage_id);
    if open_library {
        LibraryDb::migrate_from_storage(&storage.root, &library)
            .map_err(|e| format!("Failed to migrate library DB: {e}"))?;
        let conn = LibraryDb::open_at(&library)
            .map_err(|e| format!("Failed to open library DB for mtime probe metadata: {e}"))?;
        ensure_mtime_probe_metadata(&conn, storage)
            .map_err(|e| format!("Failed to record storage mtime probe: {e}"))?;
    }
    let user_data = location::prepare(
        storage,
        &storage_id,
        &data_dir.storage_dir(&storage_id),
        || still_selected(storage),
    )
    .map_err(|e| format!("Could not prepare user data: {e}"))?;

    Ok(ResolvedDbPaths { library, user_data })
}

fn ensure_mtime_probe_metadata(
    conn: &rusqlite::Connection,
    storage: &replay_control_core_server::storage::StorageLocation,
) -> replay_control_core::error::Result<()> {
    use replay_control_core_server::library_db::library_meta;

    const PROBE_VERSION: &str = "1";

    let signature = storage.mtime_probe_signature();
    let existing_signature =
        library_meta::read_meta_result(conn, library_meta::keys::MTIME_PROBE_SIGNATURE)?;
    let existing_version =
        library_meta::read_meta_result(conn, library_meta::keys::MTIME_PROBE_VERSION)?;
    if existing_signature.as_deref() == Some(signature.as_str())
        && existing_version.as_deref() == Some(PROBE_VERSION)
    {
        let existing_trustworthy =
            library_meta::read_meta_result(conn, library_meta::keys::MTIME_PROBE_TRUSTWORTHY)?
                .as_deref()
                == Some("true");
        tracing::info!(
            "storage mtime probe: reused signature={} trustworthy={existing_trustworthy}",
            signature
        );
        return Ok(());
    }

    let probe = storage.probe_mtime_reliability();
    tracing::info!(
        "storage mtime probe: root={} kind={} fs={} advanced={} trustworthy={} grain_ns={:?} signature={}",
        storage.root.display(),
        storage.kind.as_str(),
        probe.fs_type.as_deref().unwrap_or("unknown"),
        probe.advanced,
        probe.trustworthy,
        probe.grain_ns,
        probe.signature
    );
    library_meta::write_meta(
        conn,
        library_meta::keys::MTIME_PROBE_TRUSTWORTHY,
        Some(if probe.trustworthy { "true" } else { "false" }),
    )?;
    library_meta::write_meta(
        conn,
        library_meta::keys::MTIME_PROBE_SIGNATURE,
        Some(&probe.signature),
    )?;
    library_meta::write_meta(
        conn,
        library_meta::keys::MTIME_PROBE_FSTYPE,
        probe.fs_type.as_deref(),
    )?;
    library_meta::write_meta(
        conn,
        library_meta::keys::MTIME_PROBE_VERSION,
        Some(PROBE_VERSION),
    )?;
    Ok(())
}

async fn reopen_user_data_or_mark_corrupt(
    pool: &db_pools::UserDataWritePool,
    db_path: &Path,
) -> bool {
    // A remount can point back to the live file. Drain before opening it for validation.
    if !pool.close().await {
        return false;
    }
    let path = db_path.to_owned();
    let check =
        tokio::task::spawn_blocking(move || location::open_checked(&path).map(|db| db.is_none()))
            .await;
    let corrupt = match check {
        Ok(Ok(corrupt)) => corrupt,
        Ok(Err(error)) => {
            tracing::warn!("Could not open {}: {error}", db_path.display());
            return false;
        }
        Err(error) => {
            tracing::error!("User data validation task failed: {error}");
            return false;
        }
    };
    if corrupt {
        tracing::error!(
            "user_data.db at {} failed validation — flagging pool corrupt",
            db_path.display()
        );
        pool.attach_corrupt(db_path).await
    } else {
        pool.reopen(db_path).await
    }
}

/// Resolve the settings directory from CLI arguments.
///
/// Priority:
/// 1. `--settings-path` explicit override
/// 2. `--storage-path` given -> `<storage>/.replay-control` (local dev backwards compat)
/// 3. Pi production fallback -> `/etc/replay-control`
fn resolve_settings_dir(
    settings_path: Option<&str>,
    standalone_root: Option<&std::path::Path>,
) -> replay_control_core_server::settings::SettingsStore {
    use replay_control_core_server::settings::SettingsStore;
    use replay_control_core_server::storage::RC_DIR;

    if let Some(p) = settings_path {
        return SettingsStore::new(p);
    }
    if let Some(root) = standalone_root {
        return SettingsStore::new(root.join(RC_DIR));
    }
    SettingsStore::new("/etc/replay-control")
}

/// Resolve the data directory (per-host root for storage-id-keyed DBs).
///
/// Priority:
/// 1. `--data-dir` explicit override
/// 2. `--storage-path` given -> `<storage>/.replay-control-data` (local dev,
///    keeps the dev tree self-contained — does not collide with the
///    in-storage `.replay-control/` folder used by user_data + thumbnails)
/// 3. Pi production fallback -> `/var/lib/replay-control`
fn resolve_data_dir(data_dir: Option<&str>, standalone_root: Option<&std::path::Path>) -> DataDir {
    if let Some(p) = data_dir {
        return DataDir::new(p);
    }
    if let Some(root) = standalone_root {
        return DataDir::new(root.join(".replay-control-data"));
    }
    DataDir::default_root()
}

impl AppState {
    pub fn new(
        host: HostKind,
        storage_path: Option<String>,
        settings_path: Option<String>,
        data_dir: Option<String>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let standalone_root = match host {
            HostKind::ReplayOs => None,
            HostKind::Standalone => {
                Some(PathBuf::from(storage_path.as_deref().ok_or(
                    "Standalone Replay Control requires a storage path",
                )?))
            }
        };
        let private_root = data_dir.is_some() || host.is_replayos();
        let data_dir = resolve_data_dir(data_dir.as_deref(), standalone_root.as_deref());
        tracing::info!("Data dir: {}", data_dir.root().display());
        let auth = AuthRuntime::open(&data_dir)
            .map_err(|e| format!("Failed to open auth signing key store: {e}"))?;

        let (mut storage, config, mut initial_storage_status): (
            Option<StorageLocation>,
            Option<ReplayConfig>,
            StorageStatus,
        ) = if let Some(ref storage_root) = standalone_root {
            // Standalone mode: the user pointed us at a folder. `storage_mode`
            // in replay.cfg is a RePlayOS-only concept (sd/usb/nvme/nfs control
            // device-side mount detection); off-device the folder is just a
            // folder. A replay.cfg may still exist alongside it (typical for
            // test fixtures), so we read it for general settings but ignore
            // its storage_mode.
            if !storage_root.exists() {
                return Err(
                    format!("Storage path does not exist: {}", storage_root.display()).into(),
                );
            }

            let config_file = replay_config_path(Some(storage_root.as_path()));
            let config: Option<ReplayConfig> = ReplayConfig::from_file(&config_file).ok();

            let mut storage = StorageLocation::from_path(storage_root.clone(), StorageKind::Folder);
            if crate::is_container() {
                storage = storage.with_mounted_roms()?;
            }
            (Some(storage), config, StorageStatus::Ready)
        } else {
            // On the device: RePlayOS owns replay.cfg. A missing or unreadable
            // file is an error — we never fabricate an empty config and never
            // guess storage from a default. Surface the waiting page via
            // ConfigUnavailable; the watcher adopts the file once it appears.
            let config_file = replay_config_path(None);
            let config_result: Result<ReplayConfig, String> = if config_file.exists() {
                ReplayConfig::from_file(&config_file).map_err(|e| e.to_string())
            } else {
                Err(format!("{} not found", config_file.display()))
            };

            match config_result {
                Err(reason) => {
                    tracing::error!("replay.cfg unavailable at startup: {reason}");
                    (None, None, StorageStatus::ConfigUnavailable { reason })
                }
                Ok(config) => {
                    let wanted = config.storage_mode().to_string();
                    let detected = StorageLocation::detect(&config).and_then(|storage| {
                        if storage.kind == StorageKind::Nfs || !storage.is_ready() {
                            return Ok(storage);
                        }
                        let data = storage.replay_data_location(&config);
                        if data.root != storage.root && !data.is_ready() {
                            return Err(CoreError::StorageNotFound);
                        }
                        storage.resolve_library(&data)
                    });
                    match detected {
                        // Let the background watcher probe network mounts after HTTP starts.
                        Ok(storage) if storage.kind == StorageKind::Nfs => {
                            (None, Some(config), StorageStatus::WaitingForMount)
                        }
                        Ok(storage) if storage.is_ready() => {
                            (Some(storage), Some(config), StorageStatus::Ready)
                        }
                        Ok(storage) => {
                            // Path exists but the kernel hasn't finished mounting
                            // on top of the rootfs stub yet (slow NFS first-mount,
                            // etc). Route to the no-storage path; background
                            // re-detection picks the mount up when it appears.
                            tracing::warn!(
                                "Storage path {} not yet a mount point — starting in no-storage mode, will retry",
                                storage.root.display()
                            );
                            (
                                None,
                                Some(config),
                                StorageStatus::Misconfigured {
                                    wanted,
                                    current_kind: None,
                                    reason: format!(
                                        "{} exists but is not a mounted storage device yet",
                                        storage.root.display()
                                    ),
                                },
                            )
                        }
                        Err(e) => {
                            tracing::warn!("Storage unavailable at startup: {e}");
                            (
                                None,
                                Some(config),
                                StorageStatus::Misconfigured {
                                    wanted,
                                    current_kind: None,
                                    reason: e.to_string(),
                                },
                            )
                        }
                    }
                }
            }
        };

        // Channels are constructed before the pools so the corruption
        // callbacks registered below can capture `events_tx`.
        let (events_tx, _) = tokio::sync::broadcast::channel::<ConfigEvent>(16);
        let (activity_tx, _) = tokio::sync::broadcast::channel::<Activity>(32);
        let (now_playing_tx, _) =
            tokio::sync::broadcast::channel::<crate::types::NowPlayingState>(32);

        // Open / create the host-global external_metadata.db before any
        // pool that might write to it. Same model as `init_catalog` —
        // single file directly under the data root, not per-storage.
        let em_path = data_dir.external_metadata_db_path();
        if let Some(parent) = em_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create {}: {e}", parent.display()))?;
        }
        replay_control_core_server::external_metadata::open_at(&em_path)
            .map_err(|e| format!("Failed to open external_metadata DB: {e}"))?;
        let em_read_pool_size = external_metadata_read_pool_size();
        let em_read_cache_kib = external_metadata_read_cache_kib();
        let em_write_cache_kib = external_metadata_write_cache_kib();
        tracing::info!(
            "external_metadata pool: {em_read_pool_size} read connection(s), {em_read_cache_kib} KiB read cache, {em_write_cache_kib} KiB write cache"
        );
        let external_metadata_pool = DbPool::new_with_cache(
            em_path.clone(),
            "external_metadata_db",
            replay_control_core_server::external_metadata::open_at,
            em_read_pool_size,
            em_read_cache_kib,
            em_write_cache_kib,
        )?;
        tracing::info!("external_metadata DB ready at {}", em_path.display());

        let paths = match storage
            .as_mut()
            .map(|storage| {
                let signature = storage.mount_instance_signature();
                prepare_storage_dbs(storage, &data_dir, true, |candidate| {
                    !host.is_replayos()
                        || config.as_ref().is_some_and(|expected| {
                            Self::selection_is_current(
                                &replay_config_path(None),
                                expected,
                                candidate,
                                signature.as_deref(),
                            )
                        })
                })
            })
            .transpose()
        {
            Ok(paths) => paths,
            Err(message) if host.is_replayos() => {
                tracing::warn!("Storage preparation deferred: {message}");
                initial_storage_status = StorageStatus::Error { message };
                storage = None;
                None
            }
            Err(message) => return Err(message.into()),
        };
        let (library_pool, user_data_pool) = if let Some(paths) = paths {
            let (corrupt, covers) =
                match location::open_checked(&paths.user_data).map_err(|e| e.to_string())? {
                    Some(conn) => (false, UserDataDb::cover_overrides(&conn)?),
                    None => (true, Vec::new()),
                };
            LibraryDb::replace_active_covers(&mut LibraryDb::open_at(&paths.library)?, &covers)?;
            tracing::info!("Library DB ready at {}", paths.library.display());
            let lib_read_pool_size = library_read_pool_size();
            let lib_read_cache_kib = library_read_cache_kib();
            let lib_write_cache_kib = library_write_cache_kib();
            tracing::info!(
                "library pool: {lib_read_pool_size} read connection(s), {lib_read_cache_kib} KiB read cache, {lib_write_cache_kib} KiB write cache"
            );
            let library_pool = DbPool::new_with_cache(
                paths.library.clone(),
                "library_db",
                LibraryDb::open_at,
                lib_read_pool_size,
                lib_read_cache_kib,
                lib_write_cache_kib,
            )?;

            let user_data_pool = if corrupt {
                tracing::warn!("User data DB failed validation, awaiting recovery");
                DbPool::new_corrupt(
                    paths.user_data,
                    "user_data_db",
                    open_user_data_db,
                    USER_DATA_READ_POOL_SIZE,
                )
            } else {
                let pool = DbPool::new(
                    paths.user_data.clone(),
                    "user_data_db",
                    open_user_data_db,
                    USER_DATA_READ_POOL_SIZE,
                )?;
                if let Err(e) = location::backup(&paths.user_data) {
                    tracing::warn!("Could not back up user data: {e}");
                }
                pool
            };

            register_corruption_callbacks(&library_pool, &user_data_pool, events_tx.clone());

            (library_pool, user_data_pool)
        } else {
            tracing::warn!(
                "Starting without storage — all requests will redirect to /waiting until storage appears"
            );
            let library_pool = DbPool::new_deferred(
                "library_db",
                LibraryDb::open_at,
                library_read_pool_size(),
                library_read_cache_kib(),
                library_write_cache_kib(),
            );
            let user_data_pool = DbPool::new_deferred(
                "user_data_db",
                open_user_data_db,
                USER_DATA_READ_POOL_SIZE,
                4096,
                2048,
            );
            register_corruption_callbacks(&library_pool, &user_data_pool, events_tx.clone());
            (library_pool, user_data_pool)
        };

        let storage_status = Arc::new(std::sync::RwLock::new(initial_storage_status));

        let rom_watcher_status = Arc::new(std::sync::RwLock::new(RomWatcherStatus::default()));

        let activity = Arc::new(std::sync::RwLock::new(Activity::Idle));
        let initial_populate_done = Arc::new(std::sync::atomic::AtomicBool::new(false));

        let thumbnails = Arc::new(ThumbnailPipeline::new());

        // Resolve settings directory from CLI args.
        let settings = resolve_settings_dir(settings_path.as_deref(), standalone_root.as_deref());

        // Copy v1 settings before serving; retain the source for rollback.
        if host.is_replayos()
            && let Some(ref s) = storage
        {
            settings.migrate_from_storage(&s.root)?;
        }

        let insiders = Arc::new(Insiders::open(private_root.then_some(data_dir.root())));
        let active = insiders.status().is_insider();
        if (std::env::var_os("REPLAY_CONTROL_PACKAGED").is_some() || crate::is_container())
            && let Err(error) = repositories::initialize(&settings, active)
        {
            tracing::warn!("Could not synchronize update channel: {error}");
        }

        // Load all user preferences from settings.cfg once at startup.
        let prefs = UserPreferences::load(&settings);
        let installable = read_available_update(&settings, active);

        // RePlayOS API integration: device-only by construction. The stored
        // Net Control code (if onboarding happened) seeds the client; the
        // startup probe in `spawn_boot_tasks` resolves the status.
        let replay_api = host.is_replayos().then(|| {
            Arc::new(replay_api::ReplayApi::new(
                replay_control_core_server::settings::read_replay_api_token(&settings),
                events_tx.clone(),
            ))
        });

        // Seed the asset-health registry from startup probes. Today's only
        // reporter is the catalog schema check (set in init_catalog before
        // AppState construction); future asset types plug in here when the
        // release-asset-manifest work lands.
        let mut initial_issues: Vec<replay_control_core::asset_health::AssetHealthIssue> =
            Vec::new();
        if replay_control_core_server::catalog_pool::schema_outdated() {
            initial_issues.push(replay_control_core::asset_health::AssetHealthIssue {
                asset: "catalog.sqlite".into(),
                kind: "schema_too_old".into(),
                message: "Catalog out of date. Reinstall Replay Control to refresh.".into(),
            });
        }

        let library_reader = db_pools::LibraryReadPool::from_pool(library_pool.clone());
        let library_writer = db_pools::LibraryWritePool::from_pool(library_pool);
        let user_data_reader = db_pools::UserDataReadPool::from_pool(user_data_pool.clone());
        let user_data_writer = db_pools::UserDataWritePool::from_pool(user_data_pool);
        let external_metadata_reader =
            db_pools::ExternalMetadataReadPool::from_pool(external_metadata_pool.clone());
        let external_metadata_writer =
            db_pools::ExternalMetadataWritePool::from_pool(external_metadata_pool);

        let active_mount_signature = storage
            .as_ref()
            .and_then(StorageLocation::mount_instance_signature);
        let state = Self {
            host,
            standalone_root,
            storage: Arc::new(std::sync::RwLock::new(storage)),
            storage_status,
            rom_watcher_status,
            replay_config: Arc::new(std::sync::RwLock::new(config)),
            library: Arc::new(LibraryService::new()),
            thumbnail_directories: ThumbnailDirectories::default(),
            response_cache: Arc::new(response_cache::ResponseCache::new()),
            settings,
            insiders,
            data_dir,
            auth,
            prefs: Arc::new(std::sync::RwLock::new(prefs)),
            library_reader,
            library_writer,
            user_data_reader,
            user_data_writer,
            external_metadata_reader,
            external_metadata_writer,
            thumbnails,
            thumbnail_orchestrator: Arc::new(
                thumbnail_orchestrator::ThumbnailDownloadOrchestrator::spawn(
                    thumbnail_orchestrator::Config::default(),
                ),
            ),
            activity,
            initial_populate_done,
            events_tx,
            updates: Arc::new(std::sync::RwLock::new(UpdateCheck {
                installable,
                ..Default::default()
            })),
            replay_api,
            activity_tx,
            now_playing: Arc::new(std::sync::RwLock::new(
                crate::types::NowPlayingState::NotRunning,
            )),
            now_playing_tx,
            rom_watcher_generation: Arc::new(AtomicU64::new(0)),
            storage_generation: Arc::new(AtomicU64::new(0)),
            active_mount_signature: Arc::new(std::sync::RwLock::new(active_mount_signature)),
            storage_redetect_lock: Arc::new(Mutex::new(())),
            nfs_probe: Arc::new(Mutex::new(())),
            identity_phase: Arc::new(tokio::sync::Mutex::new(())),
            asset_health: Arc::new(std::sync::RwLock::new(initial_issues)),
        };

        Ok(state)
    }

    /// Check whether storage is available.
    pub fn has_storage(&self) -> bool {
        self.storage
            .read()
            .expect("storage lock poisoned")
            .is_some()
    }

    /// Whether the app can serve its normal UI, or must show the waiting page.
    /// Requires storage AND a readable config: on the device, `replay.cfg` can
    /// go missing while the mount is still present (`has_storage()` true), and
    /// in that `ConfigUnavailable` state we must route to `/waiting` too.
    pub fn is_serviceable(&self) -> bool {
        self.has_storage()
            && !matches!(
                self.storage_status(),
                StorageStatus::ConfigUnavailable { .. }
            )
    }

    pub fn storage_status(&self) -> StorageStatus {
        self.storage_status
            .read()
            .expect("storage status lock poisoned")
            .clone()
    }

    fn set_storage_status(&self, status: StorageStatus) {
        let mut guard = self
            .storage_status
            .write()
            .expect("storage status lock poisoned");
        if *guard == status {
            return;
        }
        *guard = status.clone();
        drop(guard);
        let _ = self
            .events_tx
            .send(ConfigEvent::StorageStatusChanged { status });
    }

    #[cfg(test)]
    pub(crate) fn set_storage_status_for_test(&self, status: StorageStatus) {
        self.set_storage_status(status);
    }

    pub fn rom_watcher_status(&self) -> RomWatcherStatus {
        self.rom_watcher_status
            .read()
            .expect("rom watcher status lock poisoned")
            .clone()
    }

    pub(crate) fn set_rom_watcher_status(&self, status: RomWatcherStatus) {
        let mut guard = self
            .rom_watcher_status
            .write()
            .expect("rom watcher status lock poisoned");
        if *guard == status {
            return;
        }
        *guard = status.clone();
        drop(guard);
        let _ = self
            .events_tx
            .send(ConfigEvent::RomWatcherStatusChanged { status });
    }

    #[cfg(test)]
    pub(crate) fn set_rom_watcher_status_for_test(&self, status: RomWatcherStatus) {
        self.set_rom_watcher_status(status);
    }

    pub(crate) fn storage_generation(&self) -> u64 {
        self.storage_generation
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    fn bump_storage_generation(&self) {
        self.thumbnail_directories.clear();
        self.storage_generation
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    fn cancel_storage_scans_if_ready(&self) {
        if matches!(
            self.storage_status(),
            StorageStatus::Ready | StorageStatus::Activating
        ) {
            self.bump_storage_generation();
        }
    }

    pub(crate) fn ensure_storage_generation(
        &self,
        expected: u64,
    ) -> replay_control_core::error::Result<()> {
        if self.storage_generation() != expected {
            return Err(CoreError::StorageChanged);
        }
        Ok(())
    }

    /// User-initiated mutations must not write to fallback storage while
    /// replay.cfg points at an unavailable target. Refresh first so a stale
    /// Ready status cannot race ahead of the config/mount watcher.
    ///
    /// The extra work is bounded to user-triggered mutation paths: one
    /// replay.cfg read plus storage detection syscalls per click/action, not
    /// per request or polling loop.
    pub async fn require_configured_storage_ready_for_mutation(
        &self,
        action: &str,
    ) -> Result<(), String> {
        self.reload_config_and_redetect_storage()
            .await
            .map_err(|e| format!("Cannot {action}: failed to refresh storage status: {e}"))?;

        match self.storage_status() {
            StorageStatus::Ready => Ok(()),
            StorageStatus::Misconfigured {
                wanted,
                current_kind,
                reason,
            } => {
                let fallback = current_kind
                    .map(|kind| format!(" Replay Control is currently using {kind} as fallback."))
                    .unwrap_or_default();
                Err(format!(
                    "Cannot {action}: configured storage {wanted} is unavailable.{fallback} \
                     Restore the configured storage or change the storage selection in RePlayOS settings. \
                     ({reason})"
                ))
            }
            StorageStatus::Activating => {
                Err(format!("Cannot {action}: storage is still activating."))
            }
            StorageStatus::Error { message } => {
                Err(format!("Cannot {action}: storage error: {message}"))
            }
            StorageStatus::WaitingForMount => {
                Err(format!("Cannot {action}: storage is not mounted yet."))
            }
            StorageStatus::ConfigUnavailable { reason } => Err(format!(
                "Cannot {action}: the system configuration is unavailable. ({reason})"
            )),
        }
    }

    /// Axum-handler variant of
    /// [`Self::require_configured_storage_ready_for_mutation`]: not-ready
    /// storage maps to `409 Conflict` — the mutation is retryable once
    /// storage settles, not a client error.
    pub async fn require_storage_ready_or_conflict(
        &self,
        action: &str,
    ) -> Result<(), axum::http::StatusCode> {
        self.require_configured_storage_ready_for_mutation(action)
            .await
            .map_err(|_| axum::http::StatusCode::CONFLICT)
    }

    fn active_storage_kind(&self) -> Option<String> {
        self.storage
            .read()
            .expect("storage lock poisoned")
            .as_ref()
            .map(|storage| storage.kind.as_str().to_string())
    }

    pub(crate) async fn refresh_active_covers(&self) -> Result<(), DbError> {
        let covers = if self.user_data_reader.is_corrupt() {
            Vec::new()
        } else {
            self.user_data_reader
                .try_read(UserDataDb::cover_overrides)
                .await??
        };
        self.library_writer
            .try_write(move |conn| LibraryDb::replace_active_covers(conn, &covers))
            .await??;
        self.invalidate_user_caches().await;
        Ok(())
    }

    pub fn user_data_dir(&self) -> PathBuf {
        self.user_data_reader
            .db_path()
            .parent()
            .expect("active user database has a parent")
            .to_owned()
    }

    /// Hold only during the file/DB commit, never during network downloads.
    pub(crate) async fn user_data_commit(&self, generation: u64) -> CoreResult<MutexGuard<'_, ()>> {
        let guard = self.storage_redetect_lock.lock().await;
        self.ensure_storage_generation(generation)?;
        if self.storage_status() != StorageStatus::Ready {
            return Err(CoreError::StorageChanged);
        }
        Ok(guard)
    }

    /// Read-lock storage and clone the current StorageLocation.
    /// Panics if storage is None — the middleware redirects ALL requests to
    /// `/waiting` when storage is unavailable, so no handler should ever
    /// reach this when storage is None.
    pub fn storage(&self) -> StorageLocation {
        self.storage
            .read()
            .expect("storage lock poisoned")
            .clone()
            .expect(
                "storage() called without storage — middleware should have redirected to /waiting",
            )
    }

    /// RePlayOS may keep saves and captures on SD while ROMs live elsewhere.
    /// Standalone libraries always keep both under their selected folder.
    pub fn replay_data_storage(&self) -> StorageLocation {
        let storage = self.storage();
        if !self.host.is_replayos() {
            return storage;
        }
        self.replay_config
            .read()
            .expect("replay_config lock poisoned")
            .as_ref()
            .map_or_else(
                || storage.clone(),
                |config| storage.replay_data_location(config),
            )
    }

    /// Check if either database has been flagged as corrupt.
    /// Returns `(library_corrupt, user_data_corrupt)`.
    pub fn is_db_corrupt(&self) -> (bool, bool) {
        (
            self.library_reader.is_corrupt(),
            self.user_data_reader.is_corrupt(),
        )
    }

    /// Snapshot of currently-reported asset health issues. Used by
    /// `sse_config_stream` to seed the `init` payload.
    pub fn asset_health_snapshot(
        &self,
    ) -> Vec<replay_control_core::asset_health::AssetHealthIssue> {
        self.asset_health
            .read()
            .expect("asset_health lock poisoned")
            .clone()
    }

    /// Append an asset health issue to the registry and broadcast on the
    /// config channel. Idempotent on `(asset, kind)` — if the same issue is
    /// already reported, no-op (avoids duplicate banners on retry paths).
    pub fn report_asset_issue(&self, issue: replay_control_core::asset_health::AssetHealthIssue) {
        let snapshot = {
            let mut guard = self
                .asset_health
                .write()
                .expect("asset_health lock poisoned");
            if guard
                .iter()
                .any(|existing| existing.asset == issue.asset && existing.kind == issue.kind)
            {
                return;
            }
            guard.push(issue);
            guard.clone()
        };
        let _ = self
            .events_tx
            .send(ConfigEvent::AssetHealthChanged { issues: snapshot });
    }

    /// Invalidate user-facing caches that depend on library state:
    /// the `ResponseCache` TTL slots and the `recommendations` snapshot.
    /// The metadata page reads DB-backed system stats directly.
    pub async fn invalidate_user_caches(&self) {
        self.response_cache.invalidate_all();
        self.library.invalidate_recommendations().await;
    }

    /// Returns `(library_corrupt, user_data_corrupt, user_data_backup_exists)`.
    /// Used by `sse_config_stream` to seed the `init` payload.
    pub fn corruption_status(&self) -> (bool, bool, bool) {
        let (library_corrupt, user_data_corrupt) = self.is_db_corrupt();
        (
            library_corrupt,
            user_data_corrupt,
            self.user_data_writer.backup_path_exists(),
        )
    }

    pub fn now_playing(&self) -> crate::types::NowPlayingState {
        self.now_playing
            .read()
            .expect("now_playing lock poisoned")
            .clone()
    }

    pub fn set_now_playing(&self, next: crate::types::NowPlayingState) {
        let changed = {
            let mut guard = self.now_playing.write().expect("now_playing lock poisoned");
            if *guard == next {
                false
            } else {
                *guard = next.clone();
                true
            }
        };
        if changed {
            let _ = self.now_playing_tx.send(next);
        }
    }

    /// Get the user's region preference from cached preferences.
    pub fn region_preference(&self) -> replay_control_core::rom_tags::RegionPreference {
        self.prefs.read().expect("prefs lock poisoned").region
    }

    /// Get the user's secondary (fallback) region preference from cached preferences.
    pub fn region_preference_secondary(
        &self,
    ) -> Option<replay_control_core::rom_tags::RegionPreference> {
        self.prefs
            .read()
            .expect("prefs lock poisoned")
            .region_secondary
    }

    /// Whether first setup has been completed. Standalone mode bypasses
    /// first-setup enforcement; this cached flag is used only on RePlayOS.
    pub fn first_setup_done(&self) -> bool {
        self.prefs
            .read()
            .expect("prefs lock poisoned")
            .first_setup_done
    }

    /// Get the effective skin ID: app preference if set,
    /// otherwise fall back to `replay.cfg`'s `system_skin` (sync mode).
    pub fn effective_skin(&self) -> SkinId {
        let selected = self
            .prefs
            .read()
            .expect("prefs lock poisoned")
            .skin
            .clone()
            .unwrap_or_else(|| {
                self.replay_config
                    .read()
                    .expect("replay_config lock poisoned")
                    .as_ref()
                    .map(ReplayConfig::system_skin)
                    .unwrap_or_default()
            });
        if selected.is_supported() {
            selected
        } else {
            SkinId::default()
        }
    }

    /// Enable RePlayOS Net Control in `replay.cfg` and write back to disk.
    /// RePlayOS generates `replay_http_token`; this only flips the feature flag.
    pub fn enable_replayos_net_control(&self) -> Result<(), Box<dyn std::error::Error>> {
        let config_path = self.config_file_path();
        let mut config = ReplayConfig::from_file(&config_path)?;
        config.set_system_net_control(true);
        config.write_to_file(&config_path, &config_path)?;
        *self
            .replay_config
            .write()
            .expect("replay_config lock poisoned") = Some(config);
        Ok(())
    }

    /// Re-read `replay.cfg` into the in-memory config (the source SSR and the
    /// UI read). RePlayOS owns the file and rewrites it atomically; the app
    /// only mirrors it. A freshly read config is adopted ONLY when the file is
    /// present, non-empty, and parses:
    ///
    ///   - missing / empty → expected transient (mid atomic-rename, or storage
    ///     briefly unmounted during the frontend restart a wifi/NFS save
    ///     triggers); logged at debug,
    ///   - unparseable → unexpected (corruption, or a non-atomic external
    ///     rewrite caught mid-write); logged at warn.
    ///
    /// In every failure case we keep the last-known-good config rather than
    /// blanking live settings — the mirror of the write path, which likewise
    /// refuses to act on a missing/empty `replay.cfg`. Returns whether a fresh
    /// config was adopted.
    pub fn reload_replay_config(&self) -> bool {
        let config_path = self.config_file_path();
        // `ReplayConfig::from_file` itself rejects empty/whitespace-only files,
        // so we don't need a separate stat-then-read window — any failure here
        // (missing, empty, corrupt, mid-rewrite) is treated the same: keep the
        // last-known-good config in memory and let the next tick try again.
        let fresh_config = match ReplayConfig::from_file(&config_path) {
            Ok(config) => config,
            Err(e) => {
                tracing::debug!(
                    path = %config_path.display(),
                    "replay.cfg unreadable; keeping last-known-good config: {e}"
                );
                return false;
            }
        };

        let old_skin = self.effective_skin();
        {
            let mut guard = self
                .replay_config
                .write()
                .expect("replay_config lock poisoned");
            *guard = Some(fresh_config);
        }
        let new_skin = self.effective_skin();
        if old_skin != new_skin {
            let skin_css = theme_css(&new_skin);
            let _ = self.events_tx.send(ConfigEvent::SkinChanged {
                skin_id: new_skin,
                skin_css,
            });
        }
        true
    }

    /// Spawn the ordered startup library pipeline and, once it finishes the boot
    /// scan, mark the populate done — which gates `ready` in `/api/core/status`.
    /// Used at boot and after a storage swap. The pipeline runs on its own task;
    /// tracking that the boot populate completed is this startup orchestration's
    /// concern, not something the pipeline body reaches back into.
    pub(crate) fn spawn_startup_pipeline(&self) {
        let state = self.clone();
        tokio::spawn(async move {
            if background::run_pipeline(&state).await {
                state.mark_initial_populate_done();
            }
        });
    }

    /// Reload `replay.cfg` and then re-detect storage from it. Used by the
    /// config-file watcher, the fallback poll, and user-triggered refreshes —
    /// any path where the on-disk config may have changed. Returns whether the
    /// active storage location changed.
    pub async fn reload_config_and_redetect_storage(
        &self,
    ) -> Result<bool, Box<dyn std::error::Error>> {
        let _redetect_guard = self.storage_redetect_lock.lock().await;
        let config_adopted = self.reload_replay_config();
        let storage_changed = self.redetect_storage().await?;
        // Report change when either the in-memory config rolled forward or the
        // storage location moved. Without the OR, a watcher tick that adopted a
        // fresh config but kept the same mount would return Ok(false), and any
        // user-triggered refresh would falsely report 'no change' even though
        // the wifi/RA/NFS values just changed under it.
        Ok(config_adopted || storage_changed)
    }

    /// Re-detect the active storage location from the current in-memory config
    /// (unless a CLI override was given). Called with
    /// `storage_redetect_lock` held after re-reading `replay.cfg`. Returns
    /// `true` if the storage location actually changed; handles None->Some
    /// transitions (storage appearing after startup).
    async fn redetect_storage(&self) -> Result<bool, Box<dyn std::error::Error>> {
        if let Some(root) = self.standalone_root.as_deref() {
            // Standalone: the storage root is fixed at startup; no auto-detection
            // to run, but we still owe the user a liveness check — an external
            // mount (USB, NFS, SMB) can disappear out-of-band. Surface a missing
            // root as `Misconfigured` so the existing waiting-page / banner flow
            // takes over, instead of letting downstream ROM reads fail with raw
            // IO errors. `Folder` is the only kind in Standalone (mod.rs:480).
            let alive = tokio::task::spawn_blocking({
                let root = root.to_path_buf();
                move || root.is_dir()
            })
            .await
            .unwrap_or(false);
            // `wanted = "folder"` is the marker for "Standalone liveness check
            // wrote this" — we only clear that exact shape on recovery, so we
            // never overwrite a Misconfigured set by tests or some future
            // Standalone-specific path.
            const LIVENESS_WANTED: &str = "folder";
            if !alive {
                self.cancel_storage_scans_if_ready();
                self.set_storage_status(StorageStatus::Misconfigured {
                    wanted: LIVENESS_WANTED.to_string(),
                    current_kind: Some(LIVENESS_WANTED.to_string()),
                    reason: format!("Storage path {} is not accessible", root.display()),
                });
            } else {
                let owned_by_liveness = matches!(
                    &*self
                        .storage_status
                        .read()
                        .expect("storage_status lock poisoned"),
                    StorageStatus::Misconfigured { wanted, .. } if wanted == LIVENESS_WANTED
                );
                if owned_by_liveness {
                    self.set_storage_status(StorageStatus::Ready);
                }
            }
            return Ok(false);
        }

        // No readable config ⇒ we can't determine the storage mode. Refuse to
        // detect against a default (that would silently pick "sd"); the device
        // is in the ConfigUnavailable state until the file is restored.
        let Some(config) = self
            .replay_config
            .read()
            .expect("replay_config lock poisoned")
            .clone()
        else {
            return Ok(false);
        };
        let wanted = config.storage_mode().to_string();
        let current_kind = self.active_storage_kind();
        let detected = StorageLocation::detect(&config);
        let new_storage = match detected {
            Ok(storage) => storage,
            Err(e) => {
                let status = StorageStatus::Misconfigured {
                    wanted,
                    current_kind,
                    reason: e.to_string(),
                };
                if self.storage_status() != status {
                    tracing::warn!("redetect_storage: configured storage unavailable: {e}");
                }
                self.cancel_storage_scans_if_ready();
                self.set_storage_status(status);
                return Ok(false);
            }
        };
        if !new_storage.is_ready() {
            // Path exists but mount hasn't completed — same rootfs-stub
            // race the startup detect site handles. Caller's next tick
            // will retry; treating as no-change avoids tearing down a
            // working storage state for a transient mount-not-ready blip.
            tracing::debug!(
                "redetect_storage: {} not yet a mount point; deferring",
                new_storage.root.display()
            );
            self.cancel_storage_scans_if_ready();
            self.set_storage_status(StorageStatus::Misconfigured {
                wanted,
                current_kind,
                reason: format!(
                    "{} exists but is not a mounted storage device yet",
                    new_storage.root.display()
                ),
            });
            return Ok(false);
        }
        let previous_status = self.storage_status();
        let new_mount_signature = new_storage.mount_instance_signature();
        let activate = {
            let current = self.storage.read().expect("storage lock poisoned");
            let active_mount_signature = self
                .active_mount_signature
                .read()
                .expect("mount signature lock poisoned");
            storage_activation_required(
                current.as_ref(),
                &new_storage,
                &previous_status,
                active_mount_signature.as_deref(),
                new_mount_signature.as_deref(),
            )
        };

        let new_storage = if activate {
            new_storage
        } else {
            self.storage()
        };
        let data = new_storage.replay_data_location(&config);
        if data.root != new_storage.root && !data.is_ready() {
            self.set_storage_status(StorageStatus::Misconfigured {
                wanted,
                current_kind,
                reason: "Local SD is not mounted".into(),
            });
            return Ok(false);
        }
        let switch_data = !activate && self.storage().data_root() != data.root;
        if !activate && !switch_data && !data.kind.is_local() && !self.storage().library_pending() {
            return Ok(false);
        }

        let resolved = self.probe_library(new_storage, data, activate).await;
        let new_storage = match resolved {
            Ok(storage) => storage,
            Err(reason) => {
                self.cancel_storage_scans_if_ready();
                self.set_storage_status(StorageStatus::Misconfigured {
                    wanted,
                    current_kind,
                    reason,
                });
                return Ok(false);
            }
        };

        if !activate && !switch_data {
            if self.storage().same_library(&new_storage) {
                return Ok(false);
            }
            // Only RePlayOS marker readiness changed.
            *self.storage.write().expect("storage lock poisoned") = Some(new_storage);
            self.library.invalidate_favorites().await;
            self.library.invalidate_recents().await;
            self.invalidate_user_caches().await;
            background::restart_rom_watcher(self);
            self.notify_storage_changed();
            return Ok(true);
        }

        self.activate_storage(new_storage, &config, new_mount_signature, activate)
            .await
    }

    async fn activate_storage(
        &self,
        new_storage: StorageLocation,
        config: &ReplayConfig,
        new_mount_signature: Option<String>,
        reopen_library: bool,
    ) -> Result<bool, Box<dyn std::error::Error>> {
        let had_storage = self.has_storage();
        tracing::info!(
            "Opening {:?} user data at {}",
            new_storage.kind,
            new_storage.data_root().display()
        );
        self.bump_storage_generation();
        self.set_storage_status(StorageStatus::Activating);

        let mut storage = new_storage;
        let state = self.clone();
        let expected = config.clone();
        let signature = new_mount_signature.clone();
        let remote = storage.kind == StorageKind::Nfs
            && (reopen_library || storage.data_root() == storage.root);
        let prepared = self
            .storage_task(
                remote,
                async move {
                    tokio::task::spawn_blocking(move || {
                        let paths = prepare_storage_dbs(
                            &mut storage,
                            &state.data_dir,
                            reopen_library,
                            |candidate| {
                                Self::selection_is_current(
                                    &state.config_file_path(),
                                    &expected,
                                    candidate,
                                    signature.as_deref(),
                                )
                            },
                        )?;
                        Ok((storage, paths))
                    })
                    .await
                    .map_err(|e| e.to_string())?
                },
                // Stop waiting, but let the single in-flight migration finish
                // if its mount and selection are still current. The next probe reuses it.
                Duration::from_secs(3),
            )
            .await;
        let (new_storage, paths) = match prepared {
            Ok(paths) => paths,
            Err(e) => {
                let message = format!("Could not prepare storage databases: {e}");
                tracing::warn!("{message}");
                self.set_storage_status(StorageStatus::Error { message });
                return Ok(false);
            }
        };

        if !Self::selection_is_current(
            &self.config_file_path(),
            config,
            &new_storage,
            new_mount_signature.as_deref(),
        ) {
            self.set_storage_status(StorageStatus::Error {
                message: "Storage selection changed while opening data".into(),
            });
            return Ok(false);
        }
        if reopen_library && !self.library_writer.reopen(&paths.library).await {
            let message = format!(
                "Could not open library database at {}",
                paths.library.display()
            );
            tracing::warn!("{message}");
            self.set_storage_status(StorageStatus::Error { message });
            return Ok(false);
        }

        if !reopen_user_data_or_mark_corrupt(&self.user_data_writer, &paths.user_data).await {
            let message = format!(
                "Could not open user data database at {}",
                paths.user_data.display()
            );
            tracing::warn!("{message}");
            self.set_storage_status(StorageStatus::Error { message });
            return Ok(false);
        }

        if let Err(error) = self.refresh_active_covers().await {
            self.set_storage_status(StorageStatus::Error {
                message: error.to_string(),
            });
            return Ok(false);
        }
        {
            let mut guard = self.storage.write().expect("storage lock poisoned");
            *guard = Some(new_storage);
        }
        *self
            .active_mount_signature
            .write()
            .expect("mount signature lock poisoned") = new_mount_signature;
        if !self.user_data_writer.is_corrupt() {
            let path = paths.user_data;
            if let Err(e) = self
                .user_data_reader
                .try_read(move |_| location::backup(&path))
                .await
                .map_err(|e| e.to_string())
                .and_then(|result| result.map_err(|e| e.to_string()))
            {
                tracing::warn!("Could not back up user data: {e}");
            }
        }

        // The writer now points at the newly selected storage's central
        // library DB. Do not call the destructive `clear_library_and_invalidate_caches()` here:
        // it clears that DB and a Some -> Some storage swap would leave
        // the metadata page/library empty until a manual rebuild. Drop
        // only in-memory snapshots; the pipeline below verifies or
        // populates stored library rows using the strict reconcile rules.
        self.library.invalidate_in_memory_views().await;

        // Reload user preferences from the settings store.
        let new_prefs = UserPreferences::load(&self.settings);
        *self.prefs.write().expect("prefs lock poisoned") = new_prefs;

        self.set_storage_status(StorageStatus::Ready);
        self.notify_storage_changed();

        // None->Some transition: start background pipeline and ROM watcher.
        if !had_storage {
            tracing::info!("Storage appeared — starting background pipeline and ROM watcher");
            background::spawn_boot_tasks(self);
        } else {
            if reopen_library || !self.initial_populate_done() || !self.is_idle() {
                self.spawn_startup_pipeline();
            } else {
                let state = self.clone();
                let generation = self.storage_generation();
                tokio::spawn(async move {
                    background::reconcile_playlists(&state, generation).await;
                });
            }
            background::restart_rom_watcher(self);
        }
        Ok(true)
    }

    fn selection_is_current(
        config_path: &Path,
        expected: &ReplayConfig,
        storage: &StorageLocation,
        signature: Option<&str>,
    ) -> bool {
        ReplayConfig::from_file(config_path).is_ok_and(|config| {
            config.storage_mode() == expected.storage_mode()
                && config.data_location() == expected.data_location()
                && config.nfs_server() == expected.nfs_server()
                && config.nfs_share() == expected.nfs_share()
                && storage.mount_instance_signature().as_deref() == signature
        })
    }

    fn notify_storage_changed(&self) {
        let storage = self.storage();
        let _ = self.events_tx.send(ConfigEvent::StorageChanged {
            storage_kind: storage.kind.as_str().to_string(),
            library_key: storage.library_key(),
        });
    }

    pub fn library_key(&self) -> String {
        self.storage
            .read()
            .expect("storage lock poisoned")
            .as_ref()
            .map(StorageLocation::library_key)
            .unwrap_or_default()
    }

    async fn probe_library(
        &self,
        storage: StorageLocation,
        data: StorageLocation,
        activate: bool,
    ) -> Result<StorageLocation, String> {
        let is_local = data.kind.is_local() && (!activate || storage.kind.is_local());
        let probe = async move {
            if activate && probe_storage_ready(&storage).await == StorageProbe::NotReady {
                return Err(format!(
                    "{} is mounted but its roms directory is not readable yet",
                    storage.root.display()
                ));
            }
            tokio::task::spawn_blocking(move || storage.resolve_library(&data))
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())
        };
        self.storage_task(!is_local, probe, Duration::from_secs(3))
            .await
    }

    async fn storage_task<T: Send + 'static>(
        &self,
        remote: bool,
        task: impl Future<Output = Result<T, String>> + Send + 'static,
        limit: Duration,
    ) -> Result<T, String> {
        if !remote {
            return task.await;
        }
        // A timeout cannot cancel a hard-mounted NFS syscall. Keep the permit
        // until the task actually finishes so retries cannot pile up.
        let permit = self
            .nfs_probe
            .clone()
            .try_lock_owned()
            .map_err(|_| "Waiting for the previous NFS probe".to_string())?;
        let task = tokio::spawn(async move {
            let _permit = permit;
            task.await
        });
        timeout(limit, task)
            .await
            .map_err(|_| "NFS storage check timed out".to_string())?
            .map_err(|e| e.to_string())?
    }

    pub(crate) fn config_file_path(&self) -> PathBuf {
        replay_config_path(self.standalone_root.as_deref())
    }
}

fn storage_activation_required(
    current: Option<&StorageLocation>,
    next: &StorageLocation,
    previous_status: &StorageStatus,
    active_mount_signature: Option<&str>,
    new_mount_signature: Option<&str>,
) -> bool {
    current.is_none_or(|storage| storage.root != next.root || storage.kind != next.kind)
        || !matches!(previous_status, StorageStatus::Ready)
        || matches!(
            (active_mount_signature, new_mount_signature),
            (Some(active), Some(new)) if active != new
        )
}

/// Build the application router with API routes, server function handler,
/// and SSR fallback. Extracted from main.rs so integration tests can reuse
/// the same router construction.
pub fn build_router(
    app_state: AppState,
    leptos_options: leptos::config::LeptosOptions,
) -> axum::Router {
    use axum::Router;
    use leptos::prelude::*;

    let api_routes = Router::new()
        .merge(system_info::routes())
        .merge(roms::routes())
        .merge(favorites::routes())
        .merge(export::routes())
        .merge(upload::routes())
        .merge(recents::routes())
        .nest("/core", core_api::routes());

    let state_for_ssr = app_state.clone();
    let opts_for_ssr = leptos_options.clone();

    let ssr_handler = leptos_axum::render_app_to_stream_with_context(
        move || {
            use crate::i18n::{InitialLocale, resolve_locale_from_accept_language};
            use replay_control_core::locale::Locale;

            let state = state_for_ssr.clone();

            // Resolve locale: cached prefs → Accept-Language header → En
            let locale = state.prefs.read().expect("prefs lock poisoned").locale;

            let locale = locale.unwrap_or_else(|| {
                // Fall back to Accept-Language header
                use_context::<axum::http::request::Parts>()
                    .map(|parts| resolve_locale_from_accept_language(&parts.headers))
                    .unwrap_or(Locale::En)
            });

            interface::provide_interface(&state);
            provide_context(InitialLocale(locale));
            provide_context(state);
        },
        move || {
            let opts = opts_for_ssr.clone();
            view! { <crate::Shell options=opts /> }
        },
    );

    let state_for_sfn = app_state.clone();

    Router::new()
        .route(
            "/interface",
            axum::routing::get(interface::recovery).post(interface::reset),
        )
        .nest("/api", api_routes)
        .route(
            "/sfn/{*fn_name}",
            axum::routing::post(move |req: axum::http::Request<axum::body::Body>| {
                let state = state_for_sfn.clone();
                async move {
                    let ctx_state = state.clone();
                    leptos_axum::handle_server_fns_with_context(
                        move || provide_context(ctx_state.clone()),
                        req,
                    )
                    .await
                }
            })
            // Server functions read the request body directly (bypassing axum's
            // extractor-level DefaultBodyLimit), so cap the raw body here. Their
            // payloads are small serialized args; large binary transfers use the
            // multipart upload routes, which enforce their own streaming caps.
            .layer(tower_http::limit::RequestBodyLimitLayer::new(
                4 * 1024 * 1024,
            )),
        )
        .route(
            "/static/style.css",
            axum::routing::get(|| async {
                (
                    [("content-type", "text/css"), ("cache-control", CACHE_1H)],
                    include_str!(concat!(env!("OUT_DIR"), "/style.css")),
                )
            }),
        )
        .fallback(ssr_handler)
        .with_state(app_state)
}

/// Stable REST routes consumed by the in-repo libretro core.
pub fn core_routes() -> axum::Router<AppState> {
    core_api::routes()
}

mod auth_gate;
pub(crate) mod interface;
mod waiting;

pub use auth_gate::{is_public_without_auth, with_auth_guard};
pub use waiting::{
    is_allowed_without_storage, waiting_page_html, waiting_page_response, waiting_reboot_response,
    with_storage_guard,
};

/// Shared test fixture: an `AppState` rooted at a temp storage dir with a
/// minimal NFS replay.cfg — used by the waiting-page tests (api::waiting)
/// and the watcher/guard tests below.
#[cfg(test)]
pub(crate) fn build_waiting_page_test_state(storage_root: &std::path::Path) -> AppState {
    std::fs::create_dir_all(storage_root.join("roms")).unwrap();
    std::fs::create_dir_all(storage_root.join("config")).unwrap();
    std::fs::write(
        storage_root.join("config/replay.cfg"),
        "system_storage=\"nfs\"\nsystem_skin=0\n",
    )
    .unwrap();

    AppState::new(
        HostKind::Standalone,
        Some(storage_root.to_string_lossy().into_owned()),
        None,
        None,
    )
    .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn changing_data_location_switches_user_pool_and_rejects_stale_work() {
        let tmp = tempfile::tempdir().unwrap();
        let state = build_waiting_page_test_state(tmp.path());
        state.mark_initial_populate_done();
        let library = state.library_reader.db_path();
        let share = StorageLocation::from_path(tmp.path().join("share"), StorageKind::Nfs);
        let sd = StorageLocation::from_path(tmp.path().join("sd"), StorageKind::Sd);
        for storage in [&share, &sd] {
            std::fs::create_dir_all(storage.root.join("roms")).unwrap();
        }
        let shared = share.clone().resolve_library(&share).unwrap();
        let private = share.resolve_library(&sd).unwrap();
        let select = |location: &str| {
            let path = state.config_file_path();
            std::fs::write(
                &path,
                format!("system_storage=\"nfs\"\nsystem_data_location=\"{location}\"\n"),
            )
            .unwrap();
            ReplayConfig::from_file(&path).unwrap()
        };
        let config = select("storage_unit");
        assert!(
            state
                .activate_storage(shared.clone(), &config, None, false)
                .await
                .unwrap()
        );
        let original = state.user_data_reader.db_path();
        assert!(original.starts_with(&shared.root));
        assert!(original.with_extension("db.bak").is_file());
        let generation = state.storage_generation();
        state
            .user_data_writer
            .try_write(|conn| UserDataDb::set_override(conn, "nes", "game", "chosen.png"))
            .await
            .unwrap()
            .unwrap();
        let local = select("local_sd");
        assert!(
            state
                .activate_storage(private.clone(), &local, None, false)
                .await
                .unwrap()
        );
        let on_sd = state.user_data_reader.db_path();
        assert!(on_sd.starts_with(&sd.root));
        assert!(
            state
                .user_data_reader
                .try_read(UserDataDb::cover_overrides)
                .await
                .unwrap()
                .unwrap()
                .is_empty()
        );
        assert_eq!(state.user_data_writer.db_path(), on_sd);
        assert!(state.user_data_commit(generation).await.is_err());
        select("storage_unit");
        assert!(
            !state
                .activate_storage(private, &local, None, false)
                .await
                .unwrap()
        );
        assert!(
            state
                .activate_storage(shared, &config, None, false)
                .await
                .unwrap()
        );
        assert_eq!(state.user_data_reader.db_path(), original);
        assert_eq!(
            state
                .user_data_reader
                .try_read(UserDataDb::cover_overrides)
                .await
                .unwrap()
                .unwrap()[0]
                .1,
            "chosen.png"
        );
        assert_eq!(state.library_reader.db_path(), library);
        assert!(state.user_data_commit(generation).await.is_err());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn pending_nfs_probe_never_queues_more_work_or_blocks_local_discovery() {
        let tmp = tempfile::tempdir().unwrap();
        let state = build_waiting_page_test_state(tmp.path());
        let nfs = StorageLocation::from_path(tmp.path().join("share"), StorageKind::Nfs);
        let sd = StorageLocation::from_path(tmp.path().join("sd"), StorageKind::Sd);
        std::fs::create_dir_all(sd.root.join("library/favorites")).unwrap();
        std::fs::create_dir_all(sd.root.join("library/recent")).unwrap();
        let _stalled = state.nfs_probe.lock().await;
        assert!(
            state
                .probe_library(nfs.clone(), nfs.clone(), true)
                .await
                .is_err()
        );
        let local = state.probe_library(nfs, sd.clone(), false).await.unwrap();
        assert_eq!(local.favorites_dir(), sd.root.join("library/favorites"));
        assert!(!local.library_pending());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn data_location_switch_notifies_tabs_and_rejects_stale_actions() {
        use crate::server_fns::library_for_mutation;
        let tmp = tempfile::tempdir().unwrap();
        let state = build_waiting_page_test_state(tmp.path());
        let storage = state.storage();
        let sd = StorageLocation::from_path(tmp.path().join("sd"), StorageKind::Sd);
        for base in [&storage, &sd] {
            std::fs::create_dir_all(base.root.join("library/favorites")).unwrap();
            std::fs::create_dir_all(base.root.join("library/recent")).unwrap();
        }
        let previous = storage.clone().resolve_library(&storage).unwrap();
        let current = storage.resolve_library(&sd).unwrap();
        let mut rx = state.events_tx.subscribe();
        *state.storage.write().unwrap() = Some(current.clone());
        state.notify_storage_changed();
        let ConfigEvent::StorageChanged {
            storage_kind,
            library_key,
        } = rx.recv().await.unwrap()
        else {
            panic!("missing storage notification");
        };
        assert_eq!(storage_kind, previous.kind.as_str());
        assert_eq!(library_key, current.library_key());
        assert_ne!(library_key, previous.library_key());
        assert!(
            library_for_mutation(&state, "organize", &previous.library_key())
                .await
                .is_err()
        );
        let checked = library_for_mutation(&state, "organize", &library_key)
            .await
            .unwrap();
        assert_eq!(checked.favorites_dir(), sd.root.join("library/favorites"));
    }

    #[test]
    fn selecting_sd_after_usb_is_a_storage_change_even_if_usb_remains_available() {
        let usb = StorageLocation::from_path(PathBuf::from("/media/usb"), StorageKind::Usb);
        let sd = StorageLocation::from_path(PathBuf::from("/media/sd"), StorageKind::Sd);

        assert!(storage_activation_required(
            Some(&usb),
            &sd,
            &StorageStatus::Ready,
            Some("mount-1"),
            Some("mount-2"),
        ));
        assert!(!storage_activation_required(
            Some(&sd),
            &sd,
            &StorageStatus::Ready,
            Some("mount-1"),
            Some("mount-1"),
        ));
        assert!(storage_activation_required(
            None,
            &sd,
            &StorageStatus::Ready,
            None,
            Some("mount-1"),
        ));
    }

    #[test]
    fn recovered_or_replaced_same_path_reopens_storage_pools() {
        let usb = StorageLocation::from_path(PathBuf::from("/media/usb"), StorageKind::Usb);
        assert!(storage_activation_required(
            Some(&usb),
            &usb,
            &StorageStatus::Misconfigured {
                wanted: "usb".into(),
                current_kind: Some("usb".into()),
                reason: "mount disappeared".into(),
            },
            Some("mount-1"),
            Some("mount-1"),
        ));
        assert!(storage_activation_required(
            Some(&usb),
            &usb,
            &StorageStatus::Ready,
            Some("mount-1"),
            Some("mount-2"),
        ));
        assert!(!storage_activation_required(
            Some(&usb),
            &usb,
            &StorageStatus::Ready,
            Some("mount-1"),
            None,
        ));
    }

    /// `redetect_storage`'s symmetric pre-flight: when the re-attached
    /// storage has a clobbered user_data.db magic header, the helper
    /// flags the pool corrupt instead of leaving `reopen` to fail
    /// silently. This is the §A2 fix from the WAL-unlink investigation;
    /// without the test a future refactor that drops the header check
    /// would silently break the corruption banner on storage swap.
    #[tokio::test(flavor = "multi_thread")]
    async fn reopen_user_data_or_mark_corrupt_flags_bad_header() {
        let tmp = tempfile::tempdir().unwrap();
        let valid_path = tmp.path().join("good.db");
        let bad_path = tmp.path().join("bad.db");

        UserDataDb::open_at(&valid_path).unwrap();

        let raw = DbPool::new(
            valid_path,
            "user_data_db",
            open_user_data_db,
            USER_DATA_READ_POOL_SIZE,
        )
        .unwrap();
        let pool = db_pools::UserDataWritePool::from_pool(raw);
        assert!(!pool.is_corrupt());

        // 4 KiB of garbage = clobbered SQLite magic header.
        std::fs::write(&bad_path, [0xDEu8; 4096]).unwrap();

        reopen_user_data_or_mark_corrupt(&pool, &bad_path).await;

        assert_eq!(pool.db_path(), bad_path);
        assert!(
            pool.is_corrupt(),
            "bad-header path must flag the pool corrupt so the banner fires"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn reopen_user_data_or_mark_corrupt_proceeds_on_healthy_header() {
        let tmp = tempfile::tempdir().unwrap();
        let initial_path = tmp.path().join("a.db");
        let new_path = tmp.path().join("b.db");

        UserDataDb::open_at(&initial_path).unwrap();
        UserDataDb::open_at(&new_path).unwrap();

        let raw = DbPool::new(
            initial_path,
            "user_data_db",
            open_user_data_db,
            USER_DATA_READ_POOL_SIZE,
        )
        .unwrap();
        let pool = db_pools::UserDataWritePool::from_pool(raw);

        reopen_user_data_or_mark_corrupt(&pool, &new_path).await;

        assert!(!pool.is_corrupt(), "healthy header must not flag corrupt");
        assert_eq!(pool.db_path(), new_path, "pool must reopen at new path");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn rom_watcher_status_broadcasts_only_on_transition() {
        let tmp = tempfile::tempdir().unwrap();
        let state = build_waiting_page_test_state(tmp.path());
        let mut rx = state.events_tx.subscribe();
        let failed = RomWatcherStatus::Failed {
            reason: "inotify max_user_watches exceeded".into(),
        };

        state.set_rom_watcher_status_for_test(failed.clone());
        state.set_rom_watcher_status_for_test(failed);

        let event = rx.try_recv().expect("first transition should broadcast");
        assert!(matches!(
            event,
            ConfigEvent::RomWatcherStatusChanged {
                status: RomWatcherStatus::Failed { .. }
            }
        ));
        assert!(
            rx.try_recv().is_err(),
            "duplicate status should not broadcast"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn rom_watcher_status_skipped_does_not_block_active_transition() {
        let tmp = tempfile::tempdir().unwrap();
        let state = build_waiting_page_test_state(tmp.path());
        let mut rx = state.events_tx.subscribe();

        state.set_rom_watcher_status_for_test(RomWatcherStatus::Skipped {
            reason: "NFS".into(),
        });
        state.set_rom_watcher_status_for_test(RomWatcherStatus::Active);

        let _ = rx.try_recv().expect("Skipped should broadcast");
        let event = rx.try_recv().expect("Active transition should broadcast");
        assert!(matches!(
            event,
            ConfigEvent::RomWatcherStatusChanged {
                status: RomWatcherStatus::Active
            }
        ));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn storage_status_broadcasts_only_on_transition() {
        let tmp = tempfile::tempdir().unwrap();
        let state = build_waiting_page_test_state(tmp.path());
        let mut rx = state.events_tx.subscribe();
        let status = StorageStatus::Misconfigured {
            wanted: "nvme".into(),
            current_kind: Some("usb".into()),
            reason: "not mounted".into(),
        };

        state.set_storage_status_for_test(status.clone());
        state.set_storage_status_for_test(status);

        let event = rx.try_recv().expect("first transition should broadcast");
        assert!(matches!(
            event,
            ConfigEvent::StorageStatusChanged {
                status: StorageStatus::Misconfigured { .. }
            }
        ));
        assert!(
            rx.try_recv().is_err(),
            "duplicate status should not broadcast"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn mutation_guard_blocks_misconfigured_fallback_storage() {
        let tmp = tempfile::tempdir().unwrap();
        let state = build_waiting_page_test_state(tmp.path());
        state.set_storage_status_for_test(StorageStatus::Misconfigured {
            wanted: "nvme".into(),
            current_kind: Some("usb".into()),
            reason: "not mounted".into(),
        });

        let err = state
            .require_configured_storage_ready_for_mutation("launch games")
            .await
            .expect_err("misconfigured fallback must block mutations");

        assert!(err.contains("Cannot launch games"));
        assert!(err.contains("configured storage nvme is unavailable"));
        assert!(err.contains("using usb as fallback"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn mutation_guard_allows_ready_storage() {
        let tmp = tempfile::tempdir().unwrap();
        let state = build_waiting_page_test_state(tmp.path());
        state.set_storage_status_for_test(StorageStatus::Ready);

        state
            .require_configured_storage_ready_for_mutation("launch games")
            .await
            .expect("ready storage should allow mutations");
    }
}
