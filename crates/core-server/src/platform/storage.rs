use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::config::ReplayConfig;
use crate::storage_id::StorageId;
use replay_control_core::error::{Error, Result};

/// Represents the resolved storage location where ROMs, saves, and config live.
#[derive(Debug, Clone)]
pub struct StorageLocation {
    /// Root path of the storage (e.g., `/media/sd` or `/media/usb`)
    pub root: PathBuf,
    /// Storage type
    pub kind: StorageKind,
    library: Option<ReplayLibrary>,
    data_root: Option<PathBuf>,
    id: Option<StorageId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ReplayLibrary {
    root: PathBuf,
    kind: StorageKind,
    favorites_ready: bool,
    recent_ready: bool,
}

fn marker_directory(path: &Path) -> Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => Ok(true),
        Ok(_) => Err(Error::Other(format!(
            "Expected a directory at {}",
            path.display()
        ))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(Error::io(path, e)),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StorageKind {
    Sd,
    Usb,
    Nvme,
    Nfs,
    /// A plain local directory — used when running off-device with
    /// `--storage-path` and no RePlayOS storage type configured.
    Folder,
}

impl StorageKind {
    /// Returns `true` for local filesystems where inotify works reliably.
    /// NFS is excluded because inotify does not detect changes made by
    /// other NFS clients (only local VFS operations generate events).
    pub fn is_local(self) -> bool {
        matches!(self, Self::Sd | Self::Usb | Self::Nvme | Self::Folder)
    }

    /// Lowercase string tag (`"sd"`, `"usb"`, `"nvme"`, `"nfs"`, `"folder"`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sd => "sd",
            Self::Usb => "usb",
            Self::Nvme => "nvme",
            Self::Nfs => "nfs",
            Self::Folder => "folder",
        }
    }
}

/// Check whether a path is on a filesystem that supports POSIX locking
/// and shared memory (required for SQLite WAL mode).
///
/// Returns `true` for ext4, btrfs, xfs, etc.
/// Returns `false` for exfat, vfat/fat32, nfs, and unknown filesystems.
///
/// WAL mode requires the `-shm` (shared memory) file to be mmap'd by
/// multiple connections. Filesystems like exFAT don't support this
/// reliably, causing SQLITE_IOERR_SHORT_READ (522).
pub fn supports_wal(path: &std::path::Path) -> bool {
    // Read /proc/mounts to find the filesystem type for this path.
    let Ok(mounts) = std::fs::read_to_string("/proc/mounts") else {
        return false; // Can't determine — assume unsafe
    };

    // Find the longest mount point that's a prefix of our path.
    let path_str = path.to_string_lossy();
    let mut best_match: Option<(&str, &str)> = None; // (mount_point, fs_type)

    for line in mounts.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 3 {
            continue;
        }
        let mount_point = parts[1];
        let fs_type = parts[2];

        if path_str.starts_with(mount_point)
            && (best_match.is_none() || mount_point.len() > best_match.unwrap().0.len())
        {
            best_match = Some((mount_point, fs_type));
        }
    }

    match best_match {
        Some((_, fs_type)) => matches!(
            fs_type,
            "ext2" | "ext3" | "ext4" | "btrfs" | "xfs" | "f2fs" | "tmpfs"
        ),
        None => false,
    }
}

/// Directory name for Replay Control data on ROM storage.
pub const RC_DIR: &str = ".replay-control";
/// Filename for app-specific user settings.
pub const SETTINGS_FILE: &str = "settings.cfg";
/// Filename for the per-storage stable id marker (under `RC_DIR`).
/// Contains a single line: a `<kind>-<8 hex>` id like `usb-1a2b3c4d`.
/// Used to namespace the central `library.db` so ROM-storage swaps preserve
/// library state across reboots and mount-path churn.
pub const STORAGE_ID_FILE: &str = "storage-id";
const MTIME_PROBE_FILE: &str = "mtime-probe";

/// Well-known paths relative to the storage root.
const ROMS_DIR: &str = "roms";
const SAVES_DIR: &str = "saves";
const CONFIG_DIR: &str = "config";
const CAPTURES_DIR: &str = "captures";
const MANUALS_DIR: &str = "manuals";

impl StorageLocation {
    /// Detect the active storage location based on the RePlayOS config.
    pub fn detect(config: &ReplayConfig) -> Result<Self> {
        let (root, kind) = match config.storage_mode() {
            "usb" => {
                let path = find_usb_storage()?;
                (path, StorageKind::Usb)
            }
            "nvme" => {
                let path = PathBuf::from("/media/nvme");
                if !path.exists() {
                    return Err(Error::StorageNotFound);
                }
                (path, StorageKind::Nvme)
            }
            // Mount readiness comes from /proc/self/mountinfo. Even stat can stall on NFS.
            "nfs" => (PathBuf::from("/media/nfs"), StorageKind::Nfs),
            _ => {
                // Default: SD card
                let path = PathBuf::from("/media/sd");
                if !path.exists() {
                    return Err(Error::StorageNotFound);
                }
                (path, StorageKind::Sd)
            }
        };

        Ok(Self::from_path(root, kind))
    }

    /// Create a StorageLocation pointing at an arbitrary path.
    /// Useful for testing or when the user provides a custom path.
    pub fn from_path(root: PathBuf, kind: StorageKind) -> Self {
        Self {
            root,
            kind,
            library: None,
            data_root: None,
            id: None,
        }
    }

    /// Resolve RePlayOS save/capture storage independently of ROM storage.
    pub fn replay_data_location(&self, config: &ReplayConfig) -> Self {
        if config.data_location() == "local_sd" {
            Self::from_path(PathBuf::from("/media/sd"), StorageKind::Sd)
        } else {
            self.clone()
        }
    }

    /// The `.replay-control/` data directory for the companion app.
    pub fn rc_dir(&self) -> PathBuf {
        self.root.join(RC_DIR)
    }

    pub fn roms_dir(&self) -> PathBuf {
        self.root.join(ROMS_DIR)
    }

    pub fn saves_dir(&self) -> PathBuf {
        self.root.join(SAVES_DIR)
    }

    pub fn config_file(&self) -> PathBuf {
        self.root.join(CONFIG_DIR).join("replay.cfg")
    }

    pub fn captures_dir(&self) -> PathBuf {
        self.root.join(CAPTURES_DIR)
    }

    pub fn manuals_dir(&self) -> PathBuf {
        self.root.join(MANUALS_DIR)
    }

    /// Keep markers on the writable volume when only the ROM directory is mounted.
    pub fn with_mounted_roms(self) -> Result<Self> {
        let roms = self.roms_dir();
        if !is_mount_point(&roms) {
            return Err(Error::Other(format!(
                "Mount your ROM directory at {}",
                roms.display()
            )));
        }
        std::fs::read_dir(&roms).map_err(|err| Error::io(&roms, err))?;
        for name in ["favorites", "recent"] {
            let dir = self.root.join("library").join(name);
            std::fs::create_dir_all(&dir).map_err(|err| Error::io(&dir, err))?;
        }
        let data = self.clone();
        self.resolve_library(&data)
    }

    pub fn data_root(&self) -> &Path {
        self.data_root.as_deref().unwrap_or(&self.root)
    }

    pub fn resolve_library(mut self, data: &Self) -> Result<Self> {
        self.data_root = (data.root != self.root).then(|| data.root.clone());
        let root = data.root.join("library");
        self.library = if marker_directory(&root)? {
            Some(ReplayLibrary {
                favorites_ready: marker_directory(&root.join("favorites"))?,
                recent_ready: marker_directory(&root.join("recent"))?,
                root,
                kind: data.kind,
            })
        } else {
            None
        };
        Ok(self)
    }

    pub fn library_pending(&self) -> bool {
        self.library
            .as_ref()
            .is_some_and(|lib| !lib.favorites_ready || !lib.recent_ready)
    }

    pub fn library_key(&self) -> String {
        let roms = self
            .id
            .as_ref()
            .map_or(self.kind.as_str(), StorageId::as_str);
        match &self.library {
            None if self.data_root.is_some() => format!("{roms}-sd-legacy"),
            None => format!("{roms}-legacy"),
            Some(lib) => format!(
                "{roms}-{}-{}-{}",
                lib.kind.as_str(),
                lib.favorites_ready,
                lib.recent_ready
            ),
        }
    }

    pub fn same_library(&self, other: &Self) -> bool {
        self.data_root() == other.data_root() && self.library == other.library
    }

    pub fn local_library_dir(&self) -> Option<&Path> {
        self.library
            .as_ref()
            .filter(|lib| lib.kind.is_local())
            .map(|lib| lib.root.as_path())
    }

    pub(crate) fn prepare_marker_dir(&self, path: &Path) -> Result<()> {
        if self.library.is_none() {
            std::fs::create_dir_all(path).map_err(|e| Error::io(path, e))?;
        } else if !path.is_dir() {
            return Err(Error::Other(format!(
                "RePlayOS library directory is not ready: {}",
                path.display()
            )));
        }
        Ok(())
    }

    pub fn favorites_dir(&self) -> PathBuf {
        match &self.library {
            Some(lib) => lib.root.join("favorites"),
            None => self.roms_dir().join("_favorites"),
        }
    }

    pub fn recents_dir(&self) -> PathBuf {
        match &self.library {
            Some(lib) => lib.root.join("recent"),
            None => self.roms_dir().join("_recent"),
        }
    }

    pub fn system_roms_dir(&self, system_folder: &str) -> PathBuf {
        self.roms_dir().join(system_folder)
    }

    /// Returns the total and available disk space for this storage.
    pub async fn disk_usage(&self) -> Result<DiskUsage> {
        disk_usage_for(&self.root).await
    }

    pub fn identify(&mut self) -> Result<StorageId> {
        if let Some(id) = &self.id {
            return Ok(id.clone());
        }
        let id = ensure_storage_id_at(&self.rc_dir(), self.kind.as_str())?;
        self.id = Some(id.clone());
        Ok(id)
    }

    /// Check the mount before calling `identify` on RePlayOS to avoid creating
    /// a marker in the underlying root filesystem.
    pub fn is_ready(&self) -> bool {
        is_mount_point(&self.root)
    }

    /// Identity of this particular mount instance. Unlike the stable storage
    /// id, the kernel mount id changes when media is detached and reattached.
    /// This lets a running server reopen its pools even when the path stays
    /// `/media/usb` or `/media/nfs` and no unavailable tick was observed.
    pub fn mount_instance_signature(&self) -> Option<String> {
        let entry = mount_entry_for(&self.root)?;
        (Path::new(&entry.mount_point) == self.root).then(|| {
            format!(
                "{}|{}|{}|{}",
                entry.mount_id, entry.mount_point, entry.fs_type, entry.source
            )
        })
    }

    /// Probe whether this storage can use file mtimes as a startup-scan
    /// change detector. Failure is conservative: callers must scan normally.
    pub fn probe_mtime_reliability(&self) -> MtimeProbeResult {
        let signature = self.mtime_probe_signature();
        let mount = mount_entry_for(&self.root);
        let fs_type = mount.as_ref().map(|entry| entry.fs_type.clone());

        if matches!(fs_type.as_deref(), Some("exfat" | "vfat" | "msdos")) {
            return MtimeProbeResult {
                trustworthy: true,
                advanced: true,
                fs_type,
                signature,
                grain_ns: Some(2_000_000_000),
            };
        }

        match probe_mtime_inner(&self.rc_dir()) {
            Ok((advanced, grain_ns)) => MtimeProbeResult {
                trustworthy: advanced,
                advanced,
                fs_type,
                signature,
                grain_ns: Some(grain_ns),
            },
            Err(e) => {
                tracing::warn!(
                    "storage mtime probe failed at {}: {e}; startup skip disabled for this storage",
                    self.root.display()
                );
                MtimeProbeResult {
                    trustworthy: false,
                    advanced: false,
                    fs_type,
                    signature,
                    grain_ns: None,
                }
            }
        }
    }

    /// Stable identity for the mtime-probe decision. A stored probe result is
    /// reused only when this signature still matches the active storage.
    pub fn mtime_probe_signature(&self) -> String {
        let root = std::fs::canonicalize(&self.root).unwrap_or_else(|_| self.root.clone());
        match mount_entry_for(&self.root) {
            Some(entry) => format!(
                "v1|kind={}|root={}|fs={}|source={}|mount={}",
                self.kind.as_str(),
                root.display(),
                entry.fs_type,
                entry.source,
                entry.mount_point
            ),
            None => format!(
                "v1|kind={}|root={}|fs=unknown|source=unknown|mount=unknown",
                self.kind.as_str(),
                root.display()
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MtimeProbeResult {
    pub trustworthy: bool,
    pub advanced: bool,
    pub fs_type: Option<String>,
    pub signature: String,
    pub grain_ns: Option<u128>,
}

/// Prefer the stored marker, then filesystem identity, then a random ID.
fn ensure_storage_id_at(rc_dir: &Path, kind: &str) -> Result<StorageId> {
    let marker = rc_dir.join(STORAGE_ID_FILE);
    let storage_root = rc_dir.parent().unwrap_or(rc_dir);

    let existing = read_marker(&marker)?;
    if kind != StorageKind::Folder.as_str()
        && let Some(id) = existing
    {
        return Ok(id);
    }
    let filesystem_id = filesystem_id_for(storage_root);
    if let Some(id) = existing {
        // Older standalone installs derived the id from the filesystem alone.
        // Two folders on one disk then shared a library index. Re-key those
        // markers; the index is rebuilt from each folder's ROMs on startup.
        let legacy_folder_id = filesystem_id
            .as_deref()
            .map(|fs_id| StorageId::from_filesystem_id(kind, fs_id));
        if legacy_folder_id.as_ref() != Some(&id) {
            return Ok(id);
        }
    }

    let id = match filesystem_id {
        Some(fs_id) => {
            let identity = if kind == StorageKind::Folder.as_str() {
                let canonical_root =
                    std::fs::canonicalize(storage_root).map_err(|e| Error::io(storage_root, e))?;
                format!("{fs_id}\0{}", canonical_root.display())
            } else {
                fs_id.clone()
            };
            let derived = StorageId::from_filesystem_id(kind, &identity);
            tracing::info!("Deriving storage id from filesystem id ({fs_id}) -> {derived}");
            derived
        }
        None => {
            tracing::warn!(
                "Could not determine filesystem id for {}; using random id (will rotate on remount)",
                storage_root.display()
            );
            generate_storage_id(kind)
        }
    };
    write_marker(rc_dir, &marker, &id)?;
    Ok(id)
}

/// Random-fallback storage id, used only when no stable filesystem identifier
/// is obtainable (tmpfs, overlay, exotic mounts). Rotates on remount. The OS
/// RNG lives here (native-only) rather than in the pure core crate; the id is
/// built through `StorageId::from_crc`.
fn generate_storage_id(kind: &str) -> StorageId {
    let mut buf = [0u8; 4];
    // `getrandom` reads from `getrandom(2)` (Linux), which never blocks after
    // early boot. A failure means the kernel RNG itself is broken — no useful
    // local fallback, so panic loudly.
    getrandom::fill(&mut buf).expect("OS RNG must be available");
    StorageId::from_crc(kind, u32::from_le_bytes(buf))
}

/// Read the marker. `Ok(Some(id))` when valid; `Ok(None)` when missing or
/// malformed (caller falls through to derivation). Any other IO error
/// (permission denied, IO error) propagates — silently treating those as
/// "missing" was the bug that let mount races silently rotate the id.
fn read_marker(marker: &Path) -> Result<Option<StorageId>> {
    match std::fs::read_to_string(marker) {
        Ok(buf) => match StorageId::parse(buf.trim()) {
            Ok(id) => Ok(Some(id)),
            Err(e) => {
                tracing::warn!(
                    "Storage id marker at {} is invalid ({:?}: {e}); regenerating",
                    marker.display(),
                    buf.trim()
                );
                Ok(None)
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error::io(marker, e)),
    }
}

fn write_marker(rc_dir: &Path, marker: &Path, id: &StorageId) -> Result<()> {
    std::fs::create_dir_all(rc_dir).map_err(|e| Error::io(rc_dir, e))?;
    // tmp + sync + rename keeps the marker crash-safe (no torn write on power
    // loss). Two replay-control processes racing here is last-writer-wins
    // since `rename` overwrites — fine for our single-service deployment, and
    // both writers compute the same id from FS UUID so the race is benign.
    let tmp = rc_dir.join(format!("{STORAGE_ID_FILE}.tmp.{}", std::process::id()));
    {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp)
            .map_err(|e| Error::io(&tmp, e))?;
        f.write_all(id.as_str().as_bytes())
            .and_then(|_| f.write_all(b"\n"))
            .and_then(|_| f.sync_all())
            .map_err(|e| Error::io(&tmp, e))?;
    }
    std::fs::rename(&tmp, marker).map_err(|e| Error::io(marker, e))?;
    tracing::info!("Wrote storage id {id} ({})", marker.display());
    Ok(())
}

fn probe_mtime_inner(rc_dir: &Path) -> Result<(bool, u128)> {
    std::fs::create_dir_all(rc_dir).map_err(|e| Error::io(rc_dir, e))?;
    let probe = rc_dir.join(MTIME_PROBE_FILE);
    let _ = std::fs::remove_file(&probe);

    write_and_sync(&probe, b"probe-a")?;
    let first = std::fs::metadata(&probe)
        .and_then(|metadata| metadata.modified())
        .map_err(|e| Error::io(&probe, e))?;

    std::thread::sleep(Duration::from_millis(1200));

    write_and_sync(&probe, b"probe-b")?;
    let second = std::fs::metadata(&probe)
        .and_then(|metadata| metadata.modified())
        .map_err(|e| Error::io(&probe, e))?;
    let _ = std::fs::remove_file(&probe);

    Ok((second > first, timestamp_grain_ns(first, second)))
}

fn write_and_sync(path: &Path, content: &[u8]) -> Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(path)
        .map_err(|e| Error::io(path, e))?;
    file.write_all(content)
        .and_then(|_| file.sync_all())
        .map_err(|e| Error::io(path, e))?;
    Ok(())
}

fn timestamp_grain_ns(first: SystemTime, second: SystemTime) -> u128 {
    let first = first
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let second = second
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    if first.is_multiple_of(1_000_000_000) && second.is_multiple_of(1_000_000_000) {
        1_000_000_000
    } else if first.is_multiple_of(1_000_000) && second.is_multiple_of(1_000_000) {
        1_000_000
    } else {
        1
    }
}

/// Resolved mount entry for a path: the source (block device or NFS export)
/// and filesystem type.
struct MountEntry {
    mount_id: u64,
    mount_point: String,
    source: String,
    fs_type: String,
}

/// Find the longest-prefix mount entry whose mount point covers `path`. We
/// prefer `/proc/self/mountinfo` over `/proc/mounts` because the former is
/// namespace-correct (handles bind mounts and chroots). Returns `None` if
/// `/proc/self/mountinfo` is unreadable (non-Linux test environments).
fn mount_entry_for(path: &Path) -> Option<MountEntry> {
    let content = std::fs::read_to_string("/proc/self/mountinfo").ok()?;
    mount_entry_from(path, &content)
}

fn mount_entry_from(path: &Path, content: &str) -> Option<MountEntry> {
    let path_str = path.to_str()?;
    let mut best: Option<MountEntry> = None;
    for line in content.lines() {
        // mountinfo line: id parent dev path mount_point options - fs_type source super_options
        // The " - " separator splits the optional-fields head from the tail.
        let Some((head, tail)) = line.split_once(" - ") else {
            continue;
        };
        let head_parts: Vec<&str> = head.split(' ').collect();
        let tail_parts: Vec<&str> = tail.split(' ').collect();
        if head_parts.len() < 5 || tail_parts.len() < 2 {
            continue;
        }
        let Ok(mount_id) = head_parts[0].parse::<u64>() else {
            continue;
        };
        let mount_point = head_parts[4];
        let fs_type = tail_parts[0];
        let source = tail_parts[1];
        if path_str == mount_point
            || path_str.starts_with(&format!("{mount_point}/"))
            || mount_point == "/"
        {
            // Equal-length entries can be stacked overmounts. The newer
            // mount has the larger kernel mount id and is the visible one.
            if best.as_ref().is_none_or(|entry| {
                mount_point.len() > entry.mount_point.len()
                    || (mount_point.len() == entry.mount_point.len() && mount_id > entry.mount_id)
            }) {
                best = Some(MountEntry {
                    mount_id,
                    mount_point: mount_point.to_string(),
                    source: source.to_string(),
                    fs_type: fs_type.to_string(),
                });
            }
        }
    }
    best
}

/// True if `path` is itself a distinct mount point (its longest-prefix mount
/// entry's mount point equals `path`). Returns `false` when `path` is just a
/// regular directory inside another filesystem — the rootfs-stub case.
fn is_mount_point(path: &Path) -> bool {
    mount_entry_for(path)
        .map(|m| Path::new(&m.mount_point) == path)
        .unwrap_or(false)
}

/// Resolve a stable filesystem identifier for `path`. Block-backed filesystems
/// return the FS UUID (32-bit volume serial on exFAT/FAT32, 128-bit UUID on
/// ext4/btrfs/xfs). NFS returns `server:/share`, which is stable across
/// mounts of the same export. Returns `None` when no stable id is available
/// (tmpfs, overlay, etc.) — caller falls back to random.
fn filesystem_id_for(path: &Path) -> Option<String> {
    let entry = mount_entry_for(path)?;
    if entry.fs_type.starts_with("nfs") {
        return Some(entry.source);
    }
    blkid_uuid(&entry.source).or(Some(entry.source))
}

/// Look up a block device's UUID by walking `/dev/disk/by-uuid/` symlinks.
/// Cleaner than shelling out to `blkid` — no setuid concerns, pure Rust.
fn blkid_uuid(device: &str) -> Option<String> {
    let target = std::fs::canonicalize(device).ok()?;
    let entries = std::fs::read_dir("/dev/disk/by-uuid").ok()?;
    for entry in entries.flatten() {
        if let Ok(canonical) = std::fs::canonicalize(entry.path())
            && canonical == target
            && let Some(name) = entry.file_name().to_str()
        {
            return Some(name.to_string());
        }
    }
    None
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct DiskUsage {
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub used_bytes: u64,
}

async fn disk_usage_for(path: &Path) -> Result<DiskUsage> {
    let owned_path = path.to_owned();
    let stats = tokio::task::spawn_blocking(move || rustix::fs::statvfs(owned_path))
        .await
        .map_err(|error| Error::Other(format!("Disk usage task failed: {error}")))?
        .map_err(|error| Error::io(path, error.into()))?;
    let unit = if stats.f_frsize == 0 {
        stats.f_bsize
    } else {
        stats.f_frsize
    };
    Ok(DiskUsage {
        total_bytes: stats.f_blocks.saturating_mul(unit),
        available_bytes: stats.f_bavail.saturating_mul(unit),
        used_bytes: stats
            .f_blocks
            .saturating_sub(stats.f_bfree)
            .saturating_mul(unit),
    })
}

fn find_usb_storage() -> Result<PathBuf> {
    find_usb_storage_at(PathBuf::from("/media/usb"))
}

fn find_usb_storage_at(path: PathBuf) -> Result<PathBuf> {
    // RePlayOS has a fixed USB mount path. A different /media/* directory
    // containing ROMs is not evidence that it is the selected USB device.
    path.exists().then_some(path).ok_or(Error::StorageNotFound)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn disk_usage_resolves_paths_with_spaces_and_reports_missing_mounts() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("ROM storage");
        assert!(disk_usage_for(&path).await.is_err());
        std::fs::create_dir(&path).unwrap();
        let usage = disk_usage_for(&path).await.unwrap();
        assert!(usage.total_bytes > 0);
        assert!(usage.used_bytes + usage.available_bytes <= usage.total_bytes);
    }

    #[test]
    fn container_rejects_an_unmounted_rom_directory_before_creating_markers() {
        let root = tempfile::tempdir().unwrap();
        let storage = StorageLocation::from_path(root.path().to_owned(), StorageKind::Folder);
        std::fs::create_dir(storage.roms_dir()).unwrap();
        assert!(storage.with_mounted_roms().is_err());
        assert!(!root.path().join("library").exists());
    }

    #[test]
    fn stacked_mounts_resolve_to_the_visible_newer_mount() {
        let mountinfo = "42 1 0:1 / / rw - ext4 /dev/root rw\n\
            50 42 0:2 / /media/usb rw - exfat /dev/sda1 rw\n\
            51 50 0:3 / /media/usb rw - exfat /dev/sdb1 rw\n";
        let entry = mount_entry_from(Path::new("/media/usb"), mountinfo).unwrap();
        assert_eq!(entry.mount_id, 51);
        assert_eq!(entry.source, "/dev/sdb1");
    }

    #[test]
    fn usb_detection_does_not_choose_another_media_folder() {
        let media = tempfile::tempdir().unwrap();
        let usb = media.path().join("usb");
        let nfs_roms = media.path().join("nfs/roms");
        std::fs::create_dir_all(&nfs_roms).unwrap();

        assert!(matches!(
            find_usb_storage_at(usb.clone()),
            Err(Error::StorageNotFound)
        ));

        std::fs::create_dir(&usb).unwrap();
        assert_eq!(find_usb_storage_at(usb.clone()).unwrap(), usb);
    }

    #[test]
    fn is_local_returns_true_for_local_storage() {
        assert!(StorageKind::Sd.is_local());
        assert!(StorageKind::Usb.is_local());
        assert!(StorageKind::Nvme.is_local());
    }

    #[test]
    fn is_local_returns_false_for_nfs() {
        assert!(!StorageKind::Nfs.is_local());
    }

    #[test]
    fn folder_is_local_and_tagged_folder() {
        assert!(StorageKind::Folder.is_local());
        assert_eq!(StorageKind::Folder.as_str(), "folder");
    }

    #[test]
    fn replay_data_location_defaults_to_rom_storage_for_older_configs() {
        let nfs = StorageLocation::from_path(PathBuf::from("/media/nfs"), StorageKind::Nfs);
        let old_config = ReplayConfig::parse("system_storage = \"nfs\"").unwrap();
        let local_sd = ReplayConfig::parse("system_data_location = \"local_sd\"").unwrap();

        assert_eq!(nfs.replay_data_location(&old_config).root, nfs.root);
        let resolved = nfs.replay_data_location(&local_sd);
        assert_eq!(resolved.root, PathBuf::from("/media/sd"));
        assert_eq!(resolved.kind, StorageKind::Sd);
    }

    #[tokio::test]
    async fn favorites_and_recents_round_trip_in_both_layouts() {
        use crate::{favorites, recents};
        use std::fs;

        for (base, favs, recent) in [
            ("roms", "_favorites", "_recent"),
            ("library", "favorites", "recent"),
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path();
            let markers = root.join(base);
            fs::create_dir_all(markers.join(favs)).unwrap();
            fs::create_dir_all(markers.join(recent)).unwrap();
            let rom = "roms/sega_smd/Sonic.md";
            fs::create_dir_all(root.join("roms/sega_smd")).unwrap();
            fs::write(root.join(rom), "rom").unwrap();
            let data = StorageLocation::from_path(root.into(), StorageKind::Usb);
            let storage = data.clone().resolve_library(&data).unwrap();
            let fav = favorites::add_favorite(&storage, "sega_smd", rom, false)
                .await
                .unwrap();
            assert_eq!(favorites::group_by_system(&storage).unwrap(), 1);
            assert!(
                markers
                    .join(favs)
                    .join("sega_smd/sega_smd@Sonic.md.fav")
                    .is_file()
            );
            assert_eq!(
                favorites::list_favorites(&storage).await.unwrap()[0]
                    .game
                    .rom_path,
                rom
            );
            assert_eq!(favorites::flatten_favorites(&storage).unwrap(), 1);
            favorites::remove_favorite(&storage, &fav.marker_filename, None).unwrap();
            assert!(
                favorites::list_favorites(&storage)
                    .await
                    .unwrap()
                    .is_empty()
            );
            recents::add_recent(&storage, "sega_smd", "Sonic.md", rom).unwrap();
            assert!(markers.join(recent).join("sega_smd@Sonic.md.rec").is_file());
            assert_eq!(
                recents::list_recents(&storage).await.unwrap()[0]
                    .game
                    .rom_path,
                rom
            );
            recents::delete_recent(&storage, "sega_smd@Sonic.md.rec").unwrap();
            assert!(recents::list_recents(&storage).await.unwrap().is_empty());
            assert_eq!(fs::read(root.join(rom)).unwrap(), b"rom");
            assert_eq!(root.join("library").exists(), base == "library");
            assert_eq!(root.join("roms/_favorites").exists(), base == "roms");
            assert_eq!(root.join("roms/_recent").exists(), base == "roms");
        }
    }

    #[tokio::test]
    async fn interrupted_migration_never_recreates_or_merges_marker_directories() {
        use crate::{favorites, recents};
        use std::fs;

        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let data = StorageLocation::from_path(root.into(), StorageKind::Sd);
        fs::create_dir_all(root.join("roms/_favorites")).unwrap();
        let original = root.join("roms/_favorites/sega_smd@Old.md.fav");
        fs::write(&original, "old").unwrap();
        let legacy = StorageLocation::from_path(root.into(), StorageKind::Sd)
            .resolve_library(&data)
            .unwrap();
        fs::create_dir(root.join("library")).unwrap();
        let partial = legacy.clone().resolve_library(&data).unwrap();
        assert!(!partial.same_library(&legacy));
        assert!(
            favorites::add_favorite(&partial, "sega_smd", "New.md", true)
                .await
                .is_err()
        );
        assert!(recents::add_recent(&partial, "sega_smd", "New.md", "New.md").is_err());
        assert_eq!(fs::read_dir(root.join("library")).unwrap().count(), 0);
        assert!(
            favorites::list_favorites(&partial)
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(fs::read(original).unwrap(), b"old");
        fs::create_dir(root.join("library/favorites")).unwrap();
        let ready = partial.clone().resolve_library(&data).unwrap();
        assert!(!ready.same_library(&partial));
        favorites::add_favorite(&ready, "sega_smd", "New.md", true)
            .await
            .unwrap();
        assert!(
            root.join("library/favorites/sega_smd/sega_smd@New.md.fav")
                .exists()
        );
        assert!(partial.library_pending());
        assert!(ready.library_pending());
        fs::create_dir(root.join("library/recent")).unwrap();
        let complete = ready.clone().resolve_library(&data).unwrap();
        assert!(!complete.library_pending());
        assert!(!complete.same_library(&ready));
        fs::remove_dir(root.join("library/recent")).unwrap();
        fs::write(root.join("library/recent"), "unexpected file").unwrap();
        assert!(ready.resolve_library(&data).is_err());
    }

    #[test]
    fn local_sd_markers_are_independent_of_rom_storage() {
        let tmp = tempfile::tempdir().unwrap();
        let sd = StorageLocation::from_path(tmp.path().join("sd"), StorageKind::Sd);
        std::fs::create_dir_all(sd.root.join("library/favorites")).unwrap();
        for kind in [StorageKind::Nfs, StorageKind::Usb, StorageKind::Nvme] {
            let mut storage = StorageLocation::from_path(tmp.path().join(kind.as_str()), kind);
            let roms = storage.roms_dir();
            assert_eq!(storage.favorites_dir(), roms.join("_favorites"));
            storage = storage.resolve_library(&sd).unwrap();
            assert_eq!(storage.favorites_dir(), sd.root.join("library/favorites"));
            assert_eq!(
                storage.local_library_dir(),
                Some(sd.root.join("library").as_path())
            );
            assert_eq!(storage.roms_dir(), roms);
            std::fs::create_dir_all(storage.root.join("library/recent")).unwrap();
            let selected = storage.clone().resolve_library(&storage).unwrap();
            assert!(!selected.same_library(&storage));
            assert_eq!(selected.recents_dir(), selected.root.join("library/recent"));
            assert_eq!(selected.local_library_dir().is_some(), kind.is_local());
        }
    }

    #[test]
    fn library_key_distinguishes_same_kind_and_reuses_active_id() {
        let tmp = tempfile::tempdir().unwrap();
        let mut a = StorageLocation::from_path(tmp.path().join("a"), StorageKind::Usb);
        let mut b = StorageLocation::from_path(tmp.path().join("b"), StorageKind::Usb);
        a.id = Some(StorageId::from_crc("usb", 1));
        b.id = Some(StorageId::from_crc("usb", 2));
        assert_ne!(a.library_key(), b.library_key());
        assert_eq!(a.identify().unwrap().hex(), "00000001");
        assert!(!a.root.exists());
    }

    #[test]
    fn ensure_storage_id_creates_marker_on_first_call() {
        let tmp = tempfile::tempdir().unwrap();
        let rc_dir = tmp.path().join(RC_DIR);
        let id = ensure_storage_id_at(&rc_dir, "usb").expect("first call");
        let marker = rc_dir.join(STORAGE_ID_FILE);
        assert!(marker.exists());
        let written = std::fs::read_to_string(&marker).unwrap();
        assert_eq!(written.trim(), id.as_str());
    }

    #[test]
    fn ensure_storage_id_is_stable_across_calls() {
        let tmp = tempfile::tempdir().unwrap();
        let rc_dir = tmp.path().join(RC_DIR);
        let a = ensure_storage_id_at(&rc_dir, "usb").unwrap();
        let b = ensure_storage_id_at(&rc_dir, "usb").unwrap();
        let c = ensure_storage_id_at(&rc_dir, "usb").unwrap();
        assert_eq!(a, b);
        assert_eq!(b, c);
    }

    #[test]
    fn standalone_folders_on_one_filesystem_have_distinct_ids() {
        let tmp = tempfile::tempdir().unwrap();
        let first = tmp.path().join("first");
        let second = tmp.path().join("second");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();

        let first_id = ensure_storage_id_at(&first.join(RC_DIR), "folder").unwrap();
        let second_id = ensure_storage_id_at(&second.join(RC_DIR), "folder").unwrap();

        assert_ne!(first_id, second_id);
        assert_eq!(
            first_id,
            ensure_storage_id_at(&first.join(RC_DIR), "folder").unwrap()
        );
        assert_eq!(
            second_id,
            ensure_storage_id_at(&second.join(RC_DIR), "folder").unwrap()
        );
    }

    #[test]
    fn standalone_legacy_filesystem_id_is_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("games");
        let rc_dir = root.join(RC_DIR);
        std::fs::create_dir_all(&rc_dir).unwrap();
        let fs_id = filesystem_id_for(&root).unwrap();
        let legacy_id = StorageId::from_filesystem_id("folder", &fs_id);
        std::fs::write(rc_dir.join(STORAGE_ID_FILE), legacy_id.as_str()).unwrap();

        let new_id = ensure_storage_id_at(&rc_dir, "folder").unwrap();
        assert_ne!(legacy_id, new_id);
        assert_eq!(
            std::fs::read_to_string(rc_dir.join(STORAGE_ID_FILE))
                .unwrap()
                .trim(),
            new_id.as_str()
        );
        assert_eq!(new_id, ensure_storage_id_at(&rc_dir, "folder").unwrap());
    }

    #[test]
    fn ensure_storage_id_rewrites_invalid_marker() {
        let tmp = tempfile::tempdir().unwrap();
        let rc_dir = tmp.path().join(RC_DIR);
        std::fs::create_dir_all(&rc_dir).unwrap();
        std::fs::write(rc_dir.join(STORAGE_ID_FILE), "garbage-shape\n").unwrap();
        let id = ensure_storage_id_at(&rc_dir, "usb").unwrap();
        let written = std::fs::read_to_string(rc_dir.join(STORAGE_ID_FILE)).unwrap();
        assert_eq!(written.trim(), id.as_str());
    }

    #[test]
    fn mtime_probe_advances_on_temp_storage() {
        let tmp = tempfile::tempdir().unwrap();
        let storage = StorageLocation::from_path(tmp.path().to_path_buf(), StorageKind::Usb);
        let probe = storage.probe_mtime_reliability();
        assert!(probe.advanced);
        assert!(probe.trustworthy);
        assert!(probe.signature.contains("kind=usb"));
    }
}
