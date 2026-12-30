use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;

pub use replay_control_core::roms::{RomEntry, SystemSummary};

use super::fs_walk;
use crate::game_ref::GameRef;
use crate::storage::StorageLocation;
use replay_control_core::error::{Error, Result};
use replay_control_core::rom_tags::{self, RegionPreference};
use replay_control_core::systems::{self, System};
use replay_control_core::title_utils::filename_stem;

/// Probe budget: number of attempts and inter-attempt delay. Constants so
/// tests can reason about the worst-case wall time.
pub const PROBE_MAX_TRIES: u32 = 3;
pub const PROBE_RETRY_DELAY: std::time::Duration = std::time::Duration::from_secs(1);

/// Outcome of [`probe_storage_ready`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageProbe {
    /// At least one visible system folder is exposing at least one
    /// directory entry. The mount is alive enough to start scanning.
    /// Note: this answers "is the mount surfaced?", not "does the user
    /// have ROMs" — the per-system meta-write rule (see
    /// `scan_and_reconcile_system`) is what protects against persisting
    /// empty meta on partial-mount cold-start states.
    HasVisibleEntries,
    /// Every visible system folder either doesn't exist or returned
    /// zero entries, consistently across the retry budget. Either the
    /// library is genuinely empty or the partial-mount state is sticky
    /// enough that we've stopped waiting; either way the gate can open.
    StableEmpty,
    /// `read_dir(roms_dir)` itself failed throughout the retry budget.
    /// Mount has not surfaced; leave the gate closed.
    NotReady,
}

/// Confirm that `storage` is alive enough to start scanning before
/// opening the middleware gate. Cheap — one `read_dir(roms_dir)` plus
/// one `read_dir(roms/<sys>)` per visible system, short-circuiting on
/// the first dirent found. No recursion, no ROM-file filtering.
///
/// A single `HasVisibleEntries` result returns immediately; otherwise
/// we require two consecutive identical outcomes before treating
/// storage as stably empty / stably unreadable. Wall-time bound:
/// `(PROBE_MAX_TRIES - 1) * PROBE_RETRY_DELAY` plus the syscall cost.
pub async fn probe_storage_ready(storage: &StorageLocation) -> StorageProbe {
    let mut last = StorageProbe::NotReady;
    let mut prev: Option<StorageProbe> = None;
    for attempt in 0..PROBE_MAX_TRIES {
        let outcome = probe_once(storage).await;
        if outcome == StorageProbe::HasVisibleEntries {
            return outcome;
        }
        if prev == Some(outcome) {
            return outcome;
        }
        prev = Some(outcome);
        last = outcome;
        if attempt + 1 < PROBE_MAX_TRIES {
            tokio::time::sleep(PROBE_RETRY_DELAY).await;
        }
    }
    last
}

/// One probe pass: confirm the roms root reads, then ask each visible
/// system folder for its first dirent until one yields content.
async fn probe_once(storage: &StorageLocation) -> StorageProbe {
    let roms_dir = storage.roms_dir();
    let probe = move || -> StorageProbe {
        // Layer 1: roms_dir itself must be readable.
        if std::fs::read_dir(&roms_dir).is_err() {
            return StorageProbe::NotReady;
        }
        // Layer 2: any visible system with at least one dirent ⇒ alive.
        for system in systems::visible_systems() {
            let system_dir = roms_dir.join(system.folder_name);
            if let Ok(mut iter) = std::fs::read_dir(&system_dir)
                && iter.next().is_some()
            {
                return StorageProbe::HasVisibleEntries;
            }
        }
        StorageProbe::StableEmpty
    };
    tokio::task::spawn_blocking(probe)
        .await
        .unwrap_or_else(|e| {
            tracing::warn!("probe_storage_ready task panicked: {e}");
            StorageProbe::NotReady
        })
}

/// List ROM files for a specific system, treating filesystem read failures as
/// errors instead of silently collapsing to an empty list.
///
/// `region_pref` controls the sort order of region variants: ROMs from the
/// preferred region sort before others within the same title group. The
/// optional `region_secondary` provides a fallback region preference.
///
/// Strict semantics: a missing top-level system directory is treated as an
/// empty system (`Ok(empty)`). A `read_dir` failure on any nested directory
/// returns `Err`, so callers preserve stored state instead of silently
/// wiping rows on a transient FS error.
pub async fn list_roms(
    storage: &StorageLocation,
    system_folder: &str,
    region_pref: RegionPreference,
    region_secondary: Option<RegionPreference>,
) -> Result<Vec<RomEntry>> {
    let system = systems::find_system(system_folder)
        .ok_or_else(|| Error::SystemNotFound(system_folder.to_string()))?;

    let system_dir = storage.system_roms_dir(system_folder);
    let roms_root = storage.roms_dir();

    let raw = walk_raw_roms_blocking(system_dir, roms_root.clone(), system).await?;
    let raw = resolve_rom_companions_blocking(raw, roms_root, system).await;
    let mut roms = materialize_rom_entry(system, raw).await;

    roms.sort_by(|a, b| {
        let a_name = a
            .game
            .display_name
            .as_deref()
            .unwrap_or(&a.game.rom_filename);
        let b_name = b
            .game
            .display_name
            .as_deref()
            .unwrap_or(&b.game.rom_filename);
        let (a_tier, a_region, _) = rom_tags::classify(&a.game.rom_filename);
        let (b_tier, b_region, _) = rom_tags::classify(&b.game.rom_filename);
        a_name
            .to_lowercase()
            .cmp(&b_name.to_lowercase())
            .then(a_tier.cmp(&b_tier))
            .then(
                a_region
                    .sort_key(region_pref, region_secondary)
                    .cmp(&b_region.sort_key(region_pref, region_secondary)),
            )
    });

    Ok(roms)
}

/// Stable fingerprint for a recursive system scan. Includes path, filename,
/// size, and mtime so a same-size file replacement dirties the system.
pub fn scan_fingerprint(roms: &[RomEntry]) -> String {
    let mut rows: Vec<_> = roms
        .iter()
        .map(|rom| {
            (
                rom.game.rom_path.as_str(),
                rom.game.rom_filename.as_str(),
                rom.size_bytes,
                rom.mtime_nanos,
                match rom.game.system.as_str() {
                    "native_games" | "scummvm" => rom.game.display_name.as_deref(),
                    _ => None,
                },
            )
        })
        .collect();
    rows.sort_unstable_by(|a, b| a.0.cmp(b.0).then(a.1.cmp(b.1)));

    let mut hasher = crc32fast::Hasher::new();
    hasher.update(b"replay-control-scan-v1\0");
    for (path, filename, size, mtime, name) in rows {
        if let Some(name) = name {
            hash_str(&mut hasher, name);
        }
        hash_str(&mut hasher, path);
        hash_str(&mut hasher, filename);
        hasher.update(&size.to_le_bytes());
        hasher.update(&mtime.unwrap_or(-1).to_le_bytes());
    }
    format!("{:08x}", hasher.finalize())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScanMtimeStats {
    pub total: usize,
    pub unique_mtimes: usize,
    pub dominant_count: usize,
    pub missing_or_invalid: usize,
}

impl ScanMtimeStats {
    pub fn unique_ratio(self) -> f64 {
        if self.total == 0 {
            1.0
        } else {
            self.unique_mtimes as f64 / self.total as f64
        }
    }

    pub fn dominant_ratio(self) -> f64 {
        if self.total == 0 {
            0.0
        } else {
            self.dominant_count as f64 / self.total as f64
        }
    }

    pub fn is_suspicious(self) -> bool {
        self.total >= 50
            && (self.unique_ratio() < 0.05
                || self.dominant_ratio() > 0.5
                || self.missing_or_invalid > 0)
    }
}

pub fn scan_mtime_stats(roms: &[RomEntry]) -> ScanMtimeStats {
    let mut counts = std::collections::HashMap::new();
    let mut missing_or_invalid = 0usize;
    for rom in roms {
        let Some(mtime) = rom.mtime_nanos.filter(|mtime| *mtime > 0) else {
            missing_or_invalid += 1;
            continue;
        };
        *counts.entry(mtime).or_insert(0usize) += 1;
    }
    ScanMtimeStats {
        total: roms.len(),
        unique_mtimes: counts.len(),
        dominant_count: counts.values().copied().max().unwrap_or(0),
        missing_or_invalid,
    }
}

fn hash_str(hasher: &mut crc32fast::Hasher, value: &str) {
    hasher.update(&(value.len() as u64).to_le_bytes());
    hasher.update(value.as_bytes());
}

/// Walk the system's ROM directory on the blocking pool. Returns `Ok(empty)`
/// if the system directory does not exist (caller treats that as a real
/// "no ROMs" answer per the per-system reconcile rule). Returns `Err` on
/// any inner `read_dir` failure so callers preserve stored state.
async fn walk_raw_roms_blocking(
    system_dir: PathBuf,
    roms_root: PathBuf,
    system: &'static System,
) -> Result<Vec<RawRom>> {
    let system_dir_for_walk = system_dir.clone();
    let walk = move || -> Result<Vec<RawRom>> {
        match system_dir_for_walk.try_exists() {
            Ok(false) => return Ok(Vec::new()),
            Ok(true) => {}
            Err(e) => return Err(Error::io(&system_dir_for_walk, e)),
        }
        let mut raw = Vec::new();
        collect_raw_roms(&system_dir_for_walk, &roms_root, system, &mut raw)?;
        // On-device scans can run before Net Control connects. Check the
        // installed core registry once per ScummVM scan, even on a Pi 3.
        if system.folder_name == "scummvm"
            && let Ok(cores) = std::fs::read_to_string("/opt/replay/cores/cores.cfg")
        {
            filter_scummvm_shortcuts(&mut raw, &cores);
        }
        Ok(raw)
    };

    tokio::task::spawn_blocking(walk).await.unwrap_or_else(|e| {
        Err(Error::Other(format!(
            "strict ROM walk task panicked for {}: {e}",
            system_dir.display()
        )))
    })
}

/// Runs the multi-file container resolution passes (M3U discs, MAME-family
/// CHD companion directories, self-contained folder-games) on the blocking
/// pool in one round-trip.
async fn resolve_rom_companions_blocking(
    raw: Vec<RawRom>,
    roms_root: PathBuf,
    system: &'static System,
) -> Vec<RawRom> {
    let resolve = move || {
        let mut raw = raw;
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            resolve_m3u_containers(&mut raw, &roms_root, system);
            resolve_arcade_chd_companions(&mut raw, &roms_root, system);
            resolve_self_contained_folders(&mut raw, &roms_root, system);
        }));
        raw
    };
    tokio::task::spawn_blocking(resolve)
        .await
        .unwrap_or_else(|e| {
            tracing::warn!("ROM container resolution task join failed: {e}");
            Vec::new()
        })
}

/// Delete a ROM file.
pub fn delete_rom(storage: &StorageLocation, relative_path: &str) -> Result<()> {
    let full_path = storage.root.join(relative_path.trim_start_matches('/'));
    if !full_path.exists() {
        return Err(Error::RomNotFound(full_path));
    }
    std::fs::remove_file(&full_path).map_err(|e| Error::io(&full_path, e))
}

/// Rename a ROM file.
///
/// Also renames the MAME-family CHD companion directory (see
/// [`arcade_chd_companion_dir`]), if the ROM has one, so it keeps resolving
/// under the new name — otherwise a rename would silently orphan it, undoing
/// both the size-accounting fix (issue #93) and the delete-cleanup fix
/// (issue #84) for that convention.
pub fn rename_rom(
    storage: &StorageLocation,
    system: &str,
    relative_path: &str,
    new_filename: &str,
) -> Result<PathBuf> {
    // The new name must be a plain filename, and the source must resolve inside
    // the storage root — guard here so every caller (REST handler and server
    // function alike) is covered rather than each re-deriving the check.
    validate_rom_path_component(new_filename, "filename")?;
    let full_path = storage.root.join(relative_path.trim_start_matches('/'));
    if !full_path.exists() {
        return Err(Error::RomNotFound(full_path));
    }
    let canonical = full_path
        .canonicalize()
        .map_err(|e| Error::io(&full_path, e))?;
    let root_canonical = storage
        .root
        .canonicalize()
        .map_err(|e| Error::io(&storage.root, e))?;
    if !canonical.starts_with(&root_canonical) {
        return Err(Error::Other("Path traversal detected".to_string()));
    }

    if is_scummvm_archive(system, &full_path) {
        return Err(Error::Other(ARCHIVE_RENAME_REASON.into()));
    }

    let new_path = full_path
        .parent()
        .unwrap_or(Path::new("/"))
        .join(new_filename);
    let old_companion_dir = arcade_chd_companion_dir(system, &full_path);
    let companion_move = old_companion_dir.and_then(|old_dir| {
        let new_stem = new_path.file_stem().and_then(|s| s.to_str())?;
        let new_dir = new_path.parent().unwrap_or(Path::new("/")).join(new_stem);
        (new_dir != old_dir).then_some((old_dir, new_dir))
    });

    // Preflight: if the companion directory's destination is already taken,
    // fail before touching anything, rather than after the primary file has
    // already moved (which would leave the rename half-applied).
    if let Some((_, new_dir)) = &companion_move
        && new_dir.exists()
    {
        return Err(Error::RenameTargetExists(new_dir.clone()));
    }

    std::fs::rename(&full_path, &new_path).map_err(|e| Error::io(&full_path, e))?;

    if let Some((old_dir, new_dir)) = companion_move
        && let Err(e) = std::fs::rename(&old_dir, &new_dir)
    {
        // The primary file already moved; roll it back so the pair stays
        // consistent (either both moved or neither did) rather than leaving
        // the ROM renamed with an orphaned, stale-named companion directory.
        let _ = std::fs::rename(&new_path, &full_path);
        return Err(Error::io(&old_dir, e));
    }

    Ok(new_path)
}

// ---------------------------------------------------------------------------
// ROM grouping, multi-file delete, rename restrictions, and disc detection
// ---------------------------------------------------------------------------

/// Classification of a file within a ROM group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileKind {
    /// The main ROM file the user interacts with (M3U, CUE, CHD, ZIP, etc.)
    Primary,
    /// A disc image referenced by an M3U or CUE (CHD, BIN, DIM, GDI dir, etc.)
    Disc,
    /// A companion sidecar file (SBI, etc.)
    Companion,
    /// An entire data directory (ScummVM game folder contents)
    DataDir,
}

/// A single file (or directory) within a grouped ROM set.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupedFile {
    /// Absolute path on disk.
    pub path: PathBuf,
    /// Size in bytes (for directories, the recursive total).
    pub size_bytes: u64,
    /// Classification of this file in the group.
    pub kind: FileKind,
}

/// Report returned by `delete_rom_group`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeleteReport {
    pub deleted: Vec<PathBuf>,
    pub bytes_freed: u64,
    pub errors: Vec<String>,
}

/// Information about multi-disc sets detected by filename pattern.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscInfo {
    pub disc_number: u32,
    pub total_discs: u32,
    /// Filenames of all sibling discs (including this one).
    pub siblings: Vec<String>,
}

/// Enumerate all files that belong to a ROM group.
///
/// Given the `relative_path` of the primary ROM file (as returned by
/// `rom_path` in `GameRef`), returns every file and directory that should
/// be treated as a unit for delete/size purposes.
///
/// `system` is the system folder name (e.g. "sony_psx", "scummvm").
pub fn list_rom_group(
    storage: &StorageLocation,
    system: &str,
    relative_path: &str,
) -> Result<Vec<GroupedFile>> {
    let full_path = storage.root.join(relative_path.trim_start_matches('/'));
    if !full_path.exists() {
        return Err(Error::RomNotFound(full_path.clone()));
    }

    // Validate path stays within storage root.
    let canonical = full_path
        .canonicalize()
        .map_err(|e| Error::io(&full_path, e))?;
    let root_canonical = storage
        .root
        .canonicalize()
        .map_err(|e| Error::io(&storage.root, e))?;
    if !canonical.starts_with(&root_canonical) {
        return Err(Error::Other("Path traversal detected".to_string()));
    }

    let ext = full_path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();

    let parent_dir = full_path.parent().unwrap_or(Path::new("/"));

    let mut group = Vec::new();

    // Always include the primary file.
    let primary_size = std::fs::metadata(&full_path).map(|m| m.len()).unwrap_or(0);
    group.push(GroupedFile {
        path: full_path.clone(),
        size_bytes: primary_size,
        kind: FileKind::Primary,
    });

    let self_contained_dir =
        self_contained_folder(system, &full_path, &storage.system_roms_dir(system));
    let has_self_contained_dir = self_contained_dir.is_some();

    if let Some((dir, dir_size)) = self_contained_dir {
        // Self-contained folder-game (e.g. a standalone ScummVM .svm, no M3U
        // wrapper — see `self_contained_folder`): every data file the
        // game needs lives in this same folder as the marker file, unlike
        // the M3U/CHD-companion cases below where the marker sits *beside* a
        // same-named data directory. Replace the lone-file entry with the
        // whole folder so size and delete both reflect the real game, not
        // just the marker.
        group[0] = GroupedFile {
            path: dir,
            size_bytes: dir_size,
            kind: FileKind::DataDir,
        };
    } else if ext == "m3u" {
        // Determine if this is a ScummVM M3U by checking the system folder.
        let is_scummvm = system == "scummvm";

        // Parse the M3U to get referenced filenames.
        let refs = parse_m3u_references(&full_path);

        if is_scummvm {
            // ScummVM M3U: the M3U references a .svm/.scummvm file inside a
            // game subdirectory. We want to include the entire subdirectory.
            //
            // Parse the raw lines to find the subdirectory path.
            let raw_lines = parse_m3u_raw_lines(&full_path);
            for raw_line in &raw_lines {
                let normalized = raw_line.replace('\\', "/");
                // Try resolving the referenced file to find its parent dir.
                let resolved = resolve_m3u_reference(&normalized, parent_dir, &storage.roms_dir());
                if let Some(ref_path) = resolved
                    && let Some((game_dir, dir_size)) =
                        self_contained_folder(system, &ref_path, &storage.system_roms_dir(system))
                    && game_dir != parent_dir
                    && !group.iter().any(|file| file.path == game_dir)
                {
                    group.push(GroupedFile {
                        path: game_dir,
                        size_bytes: dir_size,
                        kind: FileKind::DataDir,
                    });
                }
            }
        } else {
            // Non-ScummVM M3U: add each referenced disc file.
            // Parse raw lines once (needed for resolving subdirectory references).
            let raw_lines = parse_m3u_raw_lines(&full_path);
            for ref_name in &refs {
                // Try to find the file in the same directory or resolve
                // from the raw M3U lines.
                let disc_path = parent_dir.join(ref_name);
                if disc_path.exists() && disc_path.is_file() {
                    let size = std::fs::metadata(&disc_path).map(|m| m.len()).unwrap_or(0);
                    group.push(GroupedFile {
                        path: disc_path,
                        size_bytes: size,
                        kind: FileKind::Disc,
                    });
                } else {
                    // Try resolving from raw lines (subdirectory references).
                    for raw_line in &raw_lines {
                        let normalized = raw_line.replace('\\', "/");
                        let filename = Path::new(&normalized)
                            .file_name()
                            .and_then(|f| f.to_str())
                            .unwrap_or("");
                        if filename.eq_ignore_ascii_case(ref_name)
                            && let Some(resolved) =
                                resolve_m3u_reference(&normalized, parent_dir, &storage.roms_dir())
                        {
                            if resolved.is_file() {
                                let size =
                                    std::fs::metadata(&resolved).map(|m| m.len()).unwrap_or(0);
                                group.push(GroupedFile {
                                    path: resolved,
                                    size_bytes: size,
                                    kind: FileKind::Disc,
                                });
                            } else if resolved.is_dir() {
                                // GDI subdirectory reference.
                                let size = dir_total_size(&resolved);
                                group.push(GroupedFile {
                                    path: resolved,
                                    size_bytes: size,
                                    kind: FileKind::Disc,
                                });
                            }
                        }
                    }
                }
            }

            // For M3U + CHD/DIM: also check for SBI companions for each disc.
            for ref_name in &refs {
                let disc_path = parent_dir.join(ref_name);
                add_sbi_companion(&disc_path, &mut group);
            }
        }
    } else if ext == "cue" {
        // CUE+BIN: parse FILE directives to find referenced BIN files.
        let bin_files = parse_cue_file_references(&full_path);
        for bin_name in &bin_files {
            let bin_path = parent_dir.join(bin_name);
            if bin_path.exists() && bin_path.is_file() {
                let size = std::fs::metadata(&bin_path).map(|m| m.len()).unwrap_or(0);
                group.push(GroupedFile {
                    path: bin_path,
                    size_bytes: size,
                    kind: FileKind::Disc,
                });
            }
        }
    } else if ext == "gdi" {
        // Dreamcast GDI: include referenced track files. The descriptor itself
        // is tiny, so showing only its size makes the detail page misleading.
        let track_files = parse_gdi_file_references(&full_path);
        for track_name in &track_files {
            let track_path = parent_dir.join(track_name);
            if track_path.exists() && track_path.is_file() {
                let size = std::fs::metadata(&track_path).map(|m| m.len()).unwrap_or(0);
                group.push(GroupedFile {
                    path: track_path,
                    size_bytes: size,
                    kind: FileKind::Disc,
                });
            }
        }
    } else if ext == "chd" {
        // Single CHD: check for SBI companions.
        add_sbi_companion(&full_path, &mut group);
    } else if let Some(dir) = arcade_chd_companion_dir(system, &full_path) {
        let size = dir_total_size(&dir);
        group.push(GroupedFile {
            path: dir,
            size_bytes: size,
            kind: FileKind::DataDir,
        });
    }

    // Add SBI companion for the primary file itself (non-M3U case). Skipped
    // for a self-contained folder-game: its whole folder is already the
    // DataDir entry, and an SBI check makes no sense against a marker file
    // that no longer has its own group entry.
    if !has_self_contained_dir && ext != "m3u" && ext != "cue" {
        add_sbi_companion(&full_path, &mut group);
        // Deduplicate: remove any SBI that was added twice (by the primary check
        // and by the CHD-specific check).
        dedup_group(&mut group);
    }

    Ok(group)
}

/// Delete all files in a ROM group and clean up empty parent directories.
pub fn delete_rom_group(
    storage: &StorageLocation,
    system: &str,
    relative_path: &str,
) -> Result<DeleteReport> {
    let group = list_rom_group(storage, system, relative_path)?;

    let mut report = DeleteReport {
        deleted: Vec::new(),
        bytes_freed: 0,
        errors: Vec::new(),
    };

    // Delete files first, then directories (in reverse order so children
    // are deleted before parents).
    let (dirs, files): (Vec<_>, Vec<_>) = group
        .into_iter()
        .partition(|g| g.kind == FileKind::DataDir || g.path.is_dir());

    for file in &files {
        match std::fs::remove_file(&file.path) {
            Ok(()) => {
                report.deleted.push(file.path.clone());
                report.bytes_freed += file.size_bytes;
            }
            Err(e) => {
                report.errors.push(format!("{}: {e}", file.path.display()));
            }
        }
    }

    // Delete data directories (recursively).
    for dir in &dirs {
        match std::fs::remove_dir_all(&dir.path) {
            Ok(()) => {
                report.deleted.push(dir.path.clone());
                report.bytes_freed += dir.size_bytes;
            }
            Err(e) => {
                report.errors.push(format!("{}: {e}", dir.path.display()));
            }
        }
    }

    // Clean up empty parent directories (walk up from the primary file's
    // parent, stopping at the system roms directory).
    let system_dir = storage.system_roms_dir(system);
    if let Some(primary) = files.first().or(dirs.first())
        && let Some(parent) = primary.path.parent()
    {
        cleanup_empty_parents(parent, &system_dir);
    }

    Ok(report)
}

/// Detect multi-disc sets based on `(Disc N)` / `(Disk N)` filename patterns.
///
/// Returns `Some(DiscInfo)` if this filename is part of a multi-disc set
/// (i.e., there are sibling files with the same base name but different
/// disc numbers). Returns `None` for single-disc games or non-matching names.
pub fn detect_disc_set(
    storage: &StorageLocation,
    system: &str,
    rom_filename: &str,
) -> Option<DiscInfo> {
    let (base, disc_num) = parse_disc_pattern(rom_filename)?;

    let system_dir = storage.system_roms_dir(system);
    if !system_dir.exists() {
        return None;
    }

    // Scan the directory for siblings with the same base pattern.
    let entries = std::fs::read_dir(&system_dir).ok()?;
    let mut siblings: Vec<(u32, String)> = Vec::new();

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if let Some((other_base, other_num)) = parse_disc_pattern(&name)
            && other_base == base
        {
            siblings.push((other_num, name));
        }
    }

    // Only report as multi-disc if there's more than one disc.
    if siblings.len() <= 1 {
        return None;
    }

    siblings.sort_by_key(|(num, _)| *num);
    let total_discs = siblings.len() as u32;
    let sibling_names: Vec<String> = siblings.into_iter().map(|(_, name)| name).collect();

    Some(DiscInfo {
        disc_number: disc_num,
        total_discs,
        siblings: sibling_names,
    })
}

const ARCHIVE_RENAME_REASON: &str =
    "Renaming a ScummVM archive disconnects it from its saved game data.";

fn is_scummvm_archive(system: &str, path: &Path) -> bool {
    matches!(system, "native_games" | "scummvm")
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("zsvm"))
}

/// Determine whether a ROM file can be safely renamed.
///
/// Returns `(allowed, reason)` where `reason` explains why rename is blocked.
pub fn check_rename_allowed(
    storage: &StorageLocation,
    system: &str,
    relative_path: &str,
) -> (bool, Option<String>) {
    let full_path = storage.root.join(relative_path.trim_start_matches('/'));
    let ext = full_path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();

    if is_scummvm_archive(system, &full_path) {
        return (false, Some(ARCHIVE_RENAME_REASON.into()));
    }

    // CUE+BIN: renaming would break internal FILE directives.
    if ext == "cue" {
        return (
            false,
            Some("Rename is not available for CUE files — they reference BIN files by name internally, and renaming would break the game.".to_string()),
        );
    }

    // ScummVM M3U: contains absolute paths to game data.
    if ext == "m3u" && system == "scummvm" {
        return (
            false,
            Some("Rename is not available for ScummVM games — playlists contain absolute paths to game data.".to_string()),
        );
    }

    // Binary M3U (X68000): check if the M3U contains binary data.
    if ext == "m3u" && is_binary_m3u(&full_path) {
        return (
            false,
            Some(
                "Rename is not available — this playlist contains embedded disc data.".to_string(),
            ),
        );
    }

    // MAME-family CHD-based arcade sets: the emulator core matches this ROM
    // to a driver by the ZIP's filename, not its contents, so renaming would
    // stop the game from being recognized regardless of the companion
    // directory being kept in sync (see `rename_rom`).
    if arcade_chd_companion_dir(system, &full_path).is_some() {
        return (
            false,
            Some("Rename is not available for this arcade game — it requires a disc image (CHD) matched to it by filename.".to_string()),
        );
    }

    (true, None)
}

// ---------------------------------------------------------------------------
// Helper functions for ROM grouping
// ---------------------------------------------------------------------------

/// Parse an M3U file and return the raw line content (before extracting filenames).
/// This preserves full paths for ScummVM absolute path resolution.
fn parse_m3u_raw_lines(m3u_path: &Path) -> Vec<String> {
    const MAX_M3U_BYTES: u64 = 8192;

    let file = match std::fs::File::open(m3u_path) {
        Ok(f) => f,
        Err(_) => return vec![],
    };

    let reader = BufReader::new(file.take(MAX_M3U_BYTES));
    let mut lines = Vec::new();

    for line_result in reader.lines() {
        let line = match line_result {
            Ok(l) => l,
            Err(_) => break,
        };
        let trimmed = line.trim().to_string();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if !looks_like_filename(&trimmed) {
            break;
        }
        lines.push(trimmed);
    }

    lines
}

/// Resolve an M3U reference line to an absolute path on disk.
///
/// Handles:
/// - Absolute paths with `/roms/` prefix (Pi-side paths)
/// - Relative paths (resolved from the M3U's parent directory)
fn resolve_m3u_reference(line: &str, m3u_parent: &Path, roms_root: &Path) -> Option<PathBuf> {
    let normalized = line.replace('\\', "/");

    // Try resolving via /roms/ prefix (absolute Pi-side paths).
    if let Some(after_roms) = normalized.split("/roms/").nth(1) {
        let candidate = roms_root.join(after_roms);
        if candidate.exists() {
            return Some(candidate);
        }
    }

    // Try resolving relative to the M3U file's parent directory.
    let candidate = m3u_parent.join(&normalized);
    if candidate.exists() {
        return Some(candidate);
    }

    // Try just the filename in the parent directory.
    let filename = Path::new(&normalized)
        .file_name()
        .and_then(|f| f.to_str())?;
    let candidate = m3u_parent.join(filename);
    if candidate.exists() {
        return Some(candidate);
    }

    None
}

/// Parse CUE file FILE directives to extract referenced BIN filenames.
///
/// CUE files contain lines like:
///   FILE "023 RADIANT SILVERGUN (J).BIN" BINARY
fn parse_cue_file_references(cue_path: &Path) -> Vec<String> {
    let content = match std::fs::read_to_string(cue_path) {
        Ok(c) => c,
        Err(_) => return vec![],
    };

    let mut files = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("FILE ") {
            // Extract the filename between quotes, or the first token.
            if let Some(start) = rest.find('"') {
                if let Some(end) = rest[start + 1..].find('"') {
                    files.push(rest[start + 1..start + 1 + end].to_string());
                }
            } else {
                // No quotes: take first whitespace-delimited token.
                if let Some(name) = rest.split_whitespace().next() {
                    files.push(name.to_string());
                }
            }
        }
    }

    files
}

fn parse_gdi_file_references(gdi_path: &Path) -> Vec<String> {
    let content = match std::fs::read_to_string(gdi_path) {
        Ok(c) => c,
        Err(_) => return Vec::new(),
    };

    content
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.parse::<u32>().is_ok() {
                return None;
            }

            let mut parts = trimmed.split_whitespace();
            let _track = parts.next()?;
            let _lba = parts.next()?;
            let _control = parts.next()?;
            let _sector_size = parts.next()?;
            let filename = parts.next()?.trim_matches('"');
            Some(filename.to_string())
        })
        .collect()
}

/// Check if an M3U file is a binary M3U (X68000 style: first line is a
/// filename, followed by raw binary disc data).
fn is_binary_m3u(m3u_path: &Path) -> bool {
    let file = match std::fs::File::open(m3u_path) {
        Ok(f) => f,
        Err(_) => return false,
    };

    // Read the first 256 bytes. If we find non-UTF-8 data after the first
    // line, it's a binary M3U.
    let mut buf = [0u8; 256];
    let n = match std::io::Read::read(&mut &file, &mut buf) {
        Ok(n) => n,
        Err(_) => return false,
    };

    // Find the end of the first line.
    let first_newline = buf[..n].iter().position(|&b| b == b'\n' || b == b'\r');
    if let Some(pos) = first_newline {
        // Check if data after the first line contains control characters
        // (indicating binary content). Skip CR/LF.
        let after = &buf[pos..n];
        for &b in after {
            if b == b'\n' || b == b'\r' || b == b'\t' {
                continue;
            }
            if !(0x20..=0x7E).contains(&b) {
                return true; // Binary data found.
            }
        }
    }

    false
}

/// Add SBI companion file if it exists alongside the given ROM path.
fn add_sbi_companion(rom_path: &Path, group: &mut Vec<GroupedFile>) {
    if let Some(stem) = rom_path.file_stem().and_then(|s| s.to_str())
        && let Some(parent) = rom_path.parent()
    {
        let sbi_path = parent.join(format!("{stem}.sbi"));
        if sbi_path.exists() && sbi_path.is_file() {
            let size = std::fs::metadata(&sbi_path).map(|m| m.len()).unwrap_or(0);
            group.push(GroupedFile {
                path: sbi_path,
                size_bytes: size,
                kind: FileKind::Companion,
            });
        }
    }
}

/// Directory holding a MAME-family CHD-based arcade set's disc image(s), if
/// one exists next to `zip_path`. MAME sets like `kinst.zip` store the CHD(s)
/// in a directory sharing the zip's exact basename (`kinst/kinst.chd`), which
/// MAME resolves itself via its own rompath search at runtime — independent
/// of what file the frontend launches. CHD filenames inside don't reliably
/// match the ROM name (e.g. `raycris/raycrisj.chd`, `redearth/cap-wzd-3.chd`)
/// and some sets ship more than one disc, so callers treat the whole
/// directory as one unit rather than matching individual files inside it.
///
/// This is the single authoritative definition of the convention — all gates
/// live here so scan, delete, and rename can't drift apart:
/// - Arcade systems only; the convention is MAME's, and a same-named
///   directory next to e.g. an `ibm_pc` zip is unrelated user content.
/// - `.zip` primaries only.
/// - At least one `.chd` file inside — a same-named folder could just as
///   easily hold notes, artwork, or extracted files, which must never be
///   folded into the ROM's size or deleted/renamed alongside it.
fn arcade_chd_companion_dir(system: &str, zip_path: &Path) -> Option<PathBuf> {
    if !systems::is_arcade_system(system) {
        return None;
    }
    if !zip_path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    {
        return None;
    }
    let stem = zip_path.file_stem()?.to_str()?;
    let dir = zip_path.parent()?.join(stem);
    if !dir.is_dir() {
        return None;
    }
    let has_chd = std::fs::read_dir(&dir).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            entry.file_type().is_ok_and(|ft| ft.is_file())
                && Path::new(&entry.file_name())
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("chd"))
        })
    });
    has_chd.then_some(dir)
}

/// Systems that ship a self-contained folder-game: a marker file living
/// *inside* the very folder that holds all of the game's data, rather than
/// *beside* a same-named data directory (contrast [`arcade_chd_companion_dir`]).
/// Only ScummVM does this today (the official RePlayOS pack ships
/// `<Game>/<Game>.svm` with no `.m3u` wrapper) — a data-driven table only
/// earns its keep once a second system needs it.
fn is_self_contained_folder_system(system: &str) -> bool {
    system == "scummvm"
}

/// Directory and size of a self-contained folder-game, if `path` is a
/// marker file for one — see [`is_self_contained_folder_system`]. The whole
/// folder (marker included) is the unit for size and delete, since the
/// marker already sits inside it — contrast [`arcade_chd_companion_dir`] and
/// [`resolve_m3u_containers`]'s FolderLauncher case, where the marker sits
/// beside a same-named data directory instead. Excludes a bare marker
/// dropped directly under `system_dir` (`roms/<system>/`, not a per-game
/// subfolder) — that's not this convention and would otherwise treat the
/// entire system folder as one game.
///
/// The single authoritative definition of the convention, mirroring
/// [`arcade_chd_companion_dir`] — scan and delete both call this so they
/// can't drift apart.
fn self_contained_folder(system: &str, path: &Path, system_dir: &Path) -> Option<(PathBuf, u64)> {
    if !is_self_contained_folder_system(system) {
        return None;
    }
    let parent = path.parent()?;
    if !is_scummvm_launcher(path) || parent == system_dir {
        return None;
    }
    let folder = parent.canonicalize().ok()?;
    let root = system_dir.canonicalize().ok()?;
    if folder == root || !folder.starts_with(root) || parent.is_symlink() {
        return None;
    }
    scummvm_folder_size(path).map(|size| (parent.to_path_buf(), size))
}

fn is_scummvm_launcher(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("svm") || ext.eq_ignore_ascii_case("scummvm"))
}

// Only a single launcher can claim a directory. Stop at the first
// ambiguous entry rather than traversing a shared tree once per game.
fn scummvm_folder_size(launcher: &Path) -> Option<u64> {
    let mut pending = vec![launcher.parent()?.to_owned()];
    let mut size = 0;
    let mut found = false;
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(dir).ok()? {
            let entry = entry.ok()?;
            let path = entry.path();
            let metadata = entry.metadata().ok()?;
            if metadata.is_dir() {
                pending.push(path);
            } else if !metadata.is_file() {
                return None;
            } else if path == launcher {
                found = true;
                size += metadata.len();
            } else if is_scummvm_launcher(&path)
                || is_scummvm_archive("scummvm", &path)
                || path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("m3u"))
            {
                return None;
            } else {
                size += metadata.len();
            }
        }
    }
    found.then_some(size)
}

/// Compute the total size of all regular files under a directory. Best-effort:
/// a partial walk on a filesystem error still returns what it summed.
fn dir_total_size(dir: &Path) -> u64 {
    let mut total = 0u64;
    let _ = fs_walk::for_each_file(dir, false, |_, _, metadata| total += metadata.len());
    total
}

/// Relative paths and sizes of the first `cap` regular files under `dir`,
/// plus the true total file count. The cap is the caller's display policy
/// (e.g. the delete confirmation lists a handful of files, then summarizes);
/// this layer only enumerates and truncates, it doesn't decide how much to
/// show. Best-effort: a partial walk on a filesystem error reports what it
/// saw.
pub fn list_data_dir_contents(dir: &Path, cap: usize) -> (Vec<(PathBuf, u64)>, usize) {
    let mut files = Vec::new();
    let mut total = 0usize;
    let _ = fs_walk::for_each_file(dir, false, |_, path, metadata| {
        total += 1;
        if files.len() < cap {
            let relative = path.strip_prefix(dir).unwrap_or(path).to_path_buf();
            files.push((relative, metadata.len()));
        }
    });
    (files, total)
}

/// Remove duplicate entries from a GroupedFile list (by path).
fn dedup_group(group: &mut Vec<GroupedFile>) {
    let mut seen = HashSet::new();
    group.retain(|g| seen.insert(g.path.clone()));
}

/// Walk up from `dir` towards `stop_at`, removing empty directories.
fn cleanup_empty_parents(dir: &Path, stop_at: &Path) {
    let mut current = dir.to_path_buf();
    while current != *stop_at && current.starts_with(stop_at) {
        // Only remove if the directory is empty.
        match std::fs::read_dir(&current) {
            Ok(mut entries) => {
                if entries.next().is_some() {
                    break; // Directory not empty.
                }
                let _ = std::fs::remove_dir(&current);
            }
            Err(_) => break,
        }
        current = match current.parent() {
            Some(p) => p.to_path_buf(),
            None => break,
        };
    }
}

/// Parse `(Disc N)`, `(Disk N)`, or `(Side X)` pattern from a filename.
///
/// Returns `(base_with_ext, disc_number)` where `base_with_ext` is the
/// filename with the disc/side indicator removed but extension preserved,
/// used for matching siblings.
///
/// Side letters are mapped to numbers: A=1, B=2, C=3, etc.
fn parse_disc_pattern(filename: &str) -> Option<(String, u32)> {
    // Match patterns like "(Disc 1)", "(Disk 2)", "(Disc 1 of 4)",
    // "(Side A)", "(Side B)" etc. Case-insensitive.
    let lower = filename.to_lowercase();

    // Find the disc/disk/tape/part pattern.
    let patterns = ["(disc ", "(disk ", "(tape ", "(part "];
    for pattern in &patterns {
        if let Some(start) = lower.find(pattern) {
            // Find the closing parenthesis.
            if let Some(end) = lower[start..].find(')') {
                let inner = &lower[start + pattern.len()..start + end];
                // Extract the disc number (might be "1", "1 of 4", etc.)
                let num_str = inner.split_whitespace().next()?;
                let disc_num: u32 = num_str.parse().ok()?;

                // Build the base string: everything except the disc pattern.
                // Preserve the original case for the base.
                let base = format!(
                    "{}{}",
                    filename[..start].trim_end(),
                    &filename[start + end + 1..]
                );

                return Some((base.trim().to_string(), disc_num));
            }
        }
    }

    // Match "(Side A)", "(Side B)", etc. Map letter to number (A=1, B=2, ...).
    if let Some(start) = lower.find("(side ")
        && let Some(end) = lower[start..].find(')')
    {
        let inner = &lower[start + 6..start + end];
        let letter = inner.trim().chars().next()?;
        if letter.is_ascii_alphabetic() {
            let side_num = (letter as u32) - ('a' as u32) + 1;

            let base = format!(
                "{}{}",
                filename[..start].trim_end(),
                &filename[start + end + 1..]
            );

            return Some((base.trim().to_string(), side_num));
        }
    }

    None
}

/// Detect duplicate ROMs across all systems by file size + name similarity.
///
/// Best-effort: per-system scan errors are logged and skipped — the
/// surrounding API contract (`GET /roms/duplicates`) returns whatever
/// was collected. Strict per-system semantics give us a useful log line
/// when a system's scan fails, but partial duplicate-detection is more
/// useful than a 500.
pub async fn find_duplicates(storage: &StorageLocation) -> Vec<(RomEntry, RomEntry)> {
    let mut all_roms: Vec<RomEntry> = Vec::new();

    for system in systems::visible_systems() {
        match list_roms(
            storage,
            system.folder_name,
            RegionPreference::default(),
            None,
        )
        .await
        {
            Ok(mut entries) => all_roms.append(&mut entries),
            Err(e) => tracing::warn!(
                "find_duplicates: skipped {} (scan error): {e}",
                system.folder_name
            ),
        }
    }
    // Group by (filename, size) — exact duplicates
    let mut seen: std::collections::HashMap<(String, u64), RomEntry> =
        std::collections::HashMap::new();
    let mut duplicates = Vec::new();

    for rom in all_roms {
        let key = (rom.game.rom_filename.to_lowercase(), rom.size_bytes);
        if let Some(original) = seen.get(&key) {
            duplicates.push((original.clone(), rom));
        } else {
            seen.insert(key, rom);
        }
    }

    duplicates
}

/// Raw scan result — filename and path only, no catalog-resolved display name.
struct RawRom {
    rom_filename: String,
    rom_path: String,
    size_bytes: u64,
    mtime_nanos: Option<i128>,
    is_m3u: bool,
}

// Native Games and direct ScummVM launches shipped together. Keep
// legacy wrappers on older installations and in standalone libraries.
fn filter_scummvm_shortcuts(raw: &mut Vec<RawRom>, cores: &str) {
    if cores.lines().any(|line| line.trim() == "[native_games]") {
        raw.retain(|rom| !rom.is_m3u);
    }
}

fn collect_raw_roms(
    dir: &Path,
    roms_root: &Path,
    system: &System,
    out: &mut Vec<RawRom>,
) -> Result<()> {
    fs_walk::for_each_file(dir, true, |entry, path, metadata| {
        if !is_rom_file(path, system) {
            return;
        }
        let rom_filename = entry.file_name().to_string_lossy().to_string();
        let relative = path
            .strip_prefix(roms_root.parent().unwrap_or(Path::new("/")))
            .unwrap_or(path);
        let mtime_nanos = metadata
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos() as i128);
        out.push(RawRom {
            rom_filename,
            rom_path: format!("/{}", relative.display()),
            size_bytes: metadata.len(),
            mtime_nanos,
            is_m3u: path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("m3u")),
        });
    })
}

/// Resolve display names for a raw scan in one batch per system, then build
/// `RomEntry` rows.
async fn materialize_rom_entry(system: &System, raw: Vec<RawRom>) -> Vec<RomEntry> {
    use crate::arcade_db;
    use crate::game_db;

    let is_arcade = system.is_arcade();
    let mut out: Vec<RomEntry> = Vec::with_capacity(raw.len());

    if is_arcade {
        let stems: Vec<&str> = raw.iter().map(|r| filename_stem(&r.rom_filename)).collect();
        let mut batch = arcade_db::lookup_arcade_games_batch(system.folder_name, &stems).await;
        for r in raw {
            let stem = filename_stem(&r.rom_filename);
            let resolved = batch
                .remove(stem)
                .map(|info| info.display_name)
                .filter(|s| !s.is_empty());
            let game =
                GameRef::from_parts(system.folder_name, r.rom_filename, r.rom_path, resolved);
            out.push(RomEntry {
                game,
                size_bytes: r.size_bytes,
                mtime_nanos: r.mtime_nanos,
                is_m3u: r.is_m3u,
                is_favorite: false,
                box_art_url: None,
                driver_status: None,
                rating: None,
                players: None,
            });
        }
    } else {
        let filenames: Vec<&str> = raw.iter().map(|r| r.rom_filename.as_str()).collect();
        let names = game_db::display_names_batch(system.folder_name, &filenames).await;
        for r in raw {
            let resolved = names.get(&r.rom_filename).cloned();
            let game =
                GameRef::from_parts(system.folder_name, r.rom_filename, r.rom_path, resolved);
            out.push(RomEntry {
                game,
                size_bytes: r.size_bytes,
                mtime_nanos: r.mtime_nanos,
                is_m3u: r.is_m3u,
                is_favorite: false,
                box_art_url: None,
                driver_status: None,
                rating: None,
                players: None,
            });
        }
    }

    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum M3uContainerKind {
    DiscPlaylist,
    FolderLauncher,
    BinaryPlaylist,
}

fn classify_m3u_container(system: &System, m3u_path: &Path) -> M3uContainerKind {
    if system.folder_name == "scummvm" {
        M3uContainerKind::FolderLauncher
    } else if is_binary_m3u(m3u_path) {
        M3uContainerKind::BinaryPlaylist
    } else {
        M3uContainerKind::DiscPlaylist
    }
}

fn raw_abs_path(raw: &RawRom, storage_root: &Path) -> PathBuf {
    storage_root.join(raw.rom_path.trim_start_matches('/'))
}

fn path_key(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/").to_lowercase()
}

fn m3u_reference_candidates(line: &str, m3u_parent: &Path, roms_root: &Path) -> Vec<PathBuf> {
    let normalized = line.replace('\\', "/");
    let mut candidates = Vec::new();

    if let Some(after_roms) = normalized.split("/roms/").nth(1) {
        candidates.push(roms_root.join(after_roms));
    }

    candidates.push(m3u_parent.join(&normalized));

    if let Some(filename) = Path::new(&normalized).file_name() {
        candidates.push(m3u_parent.join(filename));
    }

    candidates
}

fn m3u_reference_alternates(line: &str) -> Vec<String> {
    let normalized = line.replace('\\', "/");
    let lower = normalized.to_lowercase();
    if lower.ends_with(".svm") {
        vec![format!("{}.scummvm", &normalized[..normalized.len() - 4])]
    } else if lower.ends_with(".scummvm") {
        vec![format!("{}.svm", &normalized[..normalized.len() - 8])]
    } else {
        Vec::new()
    }
}

fn matching_raw_indices_for_m3u_reference(
    line: &str,
    m3u_parent: &Path,
    roms_root: &Path,
    path_index: &HashMap<String, usize>,
) -> Vec<usize> {
    let mut indices = Vec::new();
    for candidate_line in std::iter::once(line.to_string()).chain(m3u_reference_alternates(line)) {
        for candidate in m3u_reference_candidates(&candidate_line, m3u_parent, roms_root) {
            if let Some(idx) = path_index.get(&path_key(&candidate)).copied()
                && !indices.contains(&idx)
            {
                indices.push(idx);
            }
        }
    }
    indices
}

fn resolve_m3u_containers(raw: &mut Vec<RawRom>, roms_root: &Path, system: &System) {
    if !raw.iter().any(|rom| rom.is_m3u) {
        return;
    }

    let storage_root = roms_root.parent().unwrap_or(Path::new("/"));
    let raw_paths: Vec<PathBuf> = raw
        .iter()
        .map(|rom| raw_abs_path(rom, storage_root))
        .collect();
    let path_index: HashMap<String, usize> = raw_paths
        .iter()
        .enumerate()
        .map(|(idx, path)| (path_key(path), idx))
        .collect();
    let mut consumed_indices: HashSet<usize> = HashSet::new();

    for m3u_idx in 0..raw.len() {
        if !raw[m3u_idx].is_m3u {
            continue;
        }

        let m3u_path = raw_paths[m3u_idx].clone();
        let Some(m3u_parent) = m3u_path.parent() else {
            continue;
        };
        let lines = parse_m3u_raw_lines(&m3u_path);
        if lines.is_empty() {
            continue;
        }

        let kind = classify_m3u_container(system, &m3u_path);
        let mut child_indices = HashSet::new();
        let mut child_dirs = HashMap::new();

        for line in &lines {
            for child_idx in
                matching_raw_indices_for_m3u_reference(line, m3u_parent, roms_root, &path_index)
            {
                if child_idx == m3u_idx
                    || (kind == M3uContainerKind::FolderLauncher
                        && !is_scummvm_launcher(&raw_paths[child_idx]))
                {
                    continue;
                }
                child_indices.insert(child_idx);
                if kind == M3uContainerKind::FolderLauncher
                    && let Some((parent, size)) = self_contained_folder(
                        system.folder_name,
                        &raw_paths[child_idx],
                        &roms_root.join(system.folder_name),
                    )
                {
                    child_dirs.insert(parent, size);
                }
            }
        }

        if child_indices.is_empty() {
            consumed_indices.insert(m3u_idx);
            continue;
        }

        let extra_size: u64 = if kind == M3uContainerKind::FolderLauncher {
            child_dirs.values().sum()
        } else {
            child_indices.iter().map(|idx| raw[*idx].size_bytes).sum()
        };
        raw[m3u_idx].size_bytes += extra_size;
        consumed_indices.extend(child_indices);
    }

    let mut idx = 0;
    raw.retain(|_| {
        let keep = !consumed_indices.contains(&idx);
        idx += 1;
        keep
    });
}

/// Fold a MAME-family CHD-based arcade set's disc-image directory size into
/// its ZIP's reported size, the same way [`resolve_m3u_containers`] folds a
/// multi-disc M3U's referenced files into the playlist's size. Unlike M3U
/// discs, the CHD files were never discovered as ROMs of their own (`.chd`
/// isn't a registered extension for these systems — see
/// [`arcade_chd_companion_dir`]), so there's nothing to consume out of `raw`,
/// only a size to add.
///
/// This runs on every scan of a system that can hold thousands of ZIPs,
/// possibly over NFS, so it must not probe the filesystem per ROM. Instead
/// it reads each parent directory once to learn which subdirectories exist
/// and only runs the (per-hit) companion check for ZIPs whose stem matches
/// one — the common no-companions case then costs one readdir per directory
/// instead of one stat per ZIP.
fn resolve_arcade_chd_companions(raw: &mut [RawRom], roms_root: &Path, system: &System) {
    if !system.is_arcade() {
        return;
    }
    let storage_root = roms_root.parent().unwrap_or(Path::new("/"));

    let mut zips_by_parent: HashMap<PathBuf, Vec<usize>> = HashMap::new();
    for (idx, rom) in raw.iter().enumerate() {
        let is_zip = Path::new(&rom.rom_filename)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"));
        if !is_zip {
            continue;
        }
        if let Some(parent) = raw_abs_path(rom, storage_root).parent() {
            zips_by_parent
                .entry(parent.to_path_buf())
                .or_default()
                .push(idx);
        }
    }

    for (parent, indices) in zips_by_parent {
        let Ok(entries) = std::fs::read_dir(&parent) else {
            continue;
        };
        // DirEntry::file_type doesn't follow symlinks; include symlinks so a
        // linked companion dir isn't filtered out here (the companion check
        // itself resolves them via is_dir).
        let subdirs: HashSet<std::ffi::OsString> = entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|ft| ft.is_dir() || ft.is_symlink()))
            .map(|e| e.file_name())
            .collect();
        if subdirs.is_empty() {
            continue;
        }
        for idx in indices {
            let has_same_named_dir = Path::new(&raw[idx].rom_filename)
                .file_stem()
                .is_some_and(|stem| subdirs.contains(stem));
            if !has_same_named_dir {
                continue;
            }
            let abs_path = raw_abs_path(&raw[idx], storage_root);
            if let Some(dir) = arcade_chd_companion_dir(system.folder_name, &abs_path) {
                raw[idx].size_bytes += dir_total_size(&dir);
            }
        }
    }
}

/// Fold a self-contained folder-game's real size into its own reported size
/// at scan time — see [`self_contained_folder`] for the convention and
/// [`list_rom_group`]'s matching delete-side branch, which calls the same
/// predicate so the two can't drift apart.
fn resolve_self_contained_folders(raw: &mut [RawRom], roms_root: &Path, system: &System) {
    if !is_self_contained_folder_system(system.folder_name) {
        return;
    }
    let system_dir = roms_root.join(system.folder_name);
    let storage_root = roms_root.parent().unwrap_or(Path::new("/"));
    for rom in raw.iter_mut() {
        if rom.is_m3u {
            continue; // handled by resolve_m3u_containers
        }
        let abs_path = raw_abs_path(rom, storage_root);
        if let Some((_, size)) = self_contained_folder(system.folder_name, &abs_path, &system_dir) {
            rom.size_bytes = size;
        }
    }
}

/// Parse an M3U file and return the list of referenced filenames (just the
/// filename portion, no directories).
///
/// Handles both text M3U files (multi-disc playlists) and X68000 binary M3U
/// files where the first line is a filename followed by binary disc data.
/// Uses `BufReader` and reads at most `MAX_M3U_BYTES` to avoid loading large
/// binary files into memory.
fn parse_m3u_references(m3u_path: &Path) -> Vec<String> {
    /// Maximum bytes to read from an M3U file. Covers any reasonable text
    /// playlist while protecting against X68000 binary M3U files (~1.2 MB).
    const MAX_M3U_BYTES: u64 = 8192;

    let file = match std::fs::File::open(m3u_path) {
        Ok(f) => f,
        Err(_) => return vec![],
    };

    let reader = BufReader::new(file.take(MAX_M3U_BYTES));
    let mut refs = Vec::new();

    for line_result in reader.lines() {
        let line: String = match line_result {
            Ok(l) => l,
            // Non-UTF-8 line means we hit binary data; stop parsing.
            Err(_) => break,
        };
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if !looks_like_filename(trimmed) {
            // Binary/garbage line; stop parsing.
            break;
        }
        // Extract just the filename from a potentially absolute or relative path.
        // ScummVM uses absolute paths like /media/nfs/roms/scummvm/Game/Game.svm.
        // Windows-created M3U files may use backslashes (e.g., "subdir\disc1.chd")
        // which are NOT recognized as path separators on Linux by std::path::Path.
        let normalized = trimmed.replace('\\', "/");
        let filename = Path::new(&normalized)
            .file_name()
            .and_then(|f| f.to_str())
            .unwrap_or(trimmed);
        refs.push(filename.to_string());
    }

    refs
}

/// Check whether a string looks like a valid filename reference in an M3U.
/// Rejects binary data lines and overly long strings.
fn looks_like_filename(s: &str) -> bool {
    // Must contain a dot (for the extension), be reasonably short, and
    // contain no control characters except tab.
    s.contains('.') && s.len() < 512 && s.chars().all(|c| !c.is_control() || c == '\t')
}

fn is_rom_file(path: &Path, system: &System) -> bool {
    let Some(ext) = path.extension() else {
        return false;
    };
    let ext_lower = ext.to_string_lossy().to_lowercase();

    // Native Games only accepts direct launches.
    if ext_lower == "m3u" {
        return system.folder_name != "native_games";
    }

    if !system.extensions.iter().any(|e| *e == ext_lower) {
        return false;
    }

    // Filter supplementary GD-ROM disc images in arcade_dc.
    // Files like "gdl-0010.chd" and "gds-0009a.chd" are MAME GD-ROM data
    // required alongside the parent ZIP ROM — they are not standalone games.
    if system.folder_name == "arcade_dc"
        && ext_lower == "chd"
        && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
    {
        let lower = stem.to_ascii_lowercase();
        if lower.starts_with("gdl-") || lower.starts_with("gds-") {
            return false;
        }
    }

    true
}

/// Maximum bytes accepted for a single uploaded ROM. Bounds disk use; the
/// streaming upload handler enforces it mid-transfer so process memory never
/// holds the whole file. Generous enough for CD/DVD-sized images.
pub const MAX_ROM_UPLOAD_BYTES: u64 = 8 * 1024 * 1024 * 1024;

/// Reject a path component that isn't a plain name — empty, `.`/`..`, or one
/// containing a path separator — so a crafted `system` or upload `filename`
/// can't escape the ROM root via `join`. Substring `..` in an otherwise
/// separator-free name (e.g. `MASTER VER..iso`) is safe and allowed; only the
/// exact `..` component and separators traverse.
pub fn validate_rom_path_component(value: &str, label: &str) -> Result<()> {
    if value.is_empty()
        || value == "."
        || value == ".."
        || value.contains('/')
        || value.contains('\\')
    {
        return Err(Error::Other(format!("Invalid {label}")));
    }
    Ok(())
}

/// Validate an upload's `system` + `filename` and return the destination path
/// under `<storage>/roms/<system>/`, creating the system directory. The single
/// place upload destinations are resolved, so streaming and buffered writes
/// share the same traversal guard.
pub fn rom_upload_dest(storage: &StorageLocation, system: &str, filename: &str) -> Result<PathBuf> {
    validate_rom_path_component(system, "system")?;
    validate_rom_path_component(filename, "filename")?;
    let system_dir = storage.system_roms_dir(system);
    if !system_dir.exists() {
        std::fs::create_dir_all(&system_dir).map_err(|e| Error::io(&system_dir, e))?;
    }
    Ok(system_dir.join(filename))
}

/// Write an uploaded ROM to `<storage>/roms/<system>/<filename>`.
///
/// Validates the path components and creates the system directory. Writes the
/// whole payload at once — fine for tests and small ROMs; the HTTP upload path
/// streams instead (see [`rom_upload_dest`]) so it never buffers a large ROM.
pub async fn write_rom(
    storage: &StorageLocation,
    system: &str,
    filename: &str,
    bytes: &[u8],
) -> Result<PathBuf> {
    let dest = rom_upload_dest(storage, system, filename)?;
    tokio::fs::write(&dest, bytes)
        .await
        .map_err(|e| Error::io(&dest, e))?;
    Ok(dest)
}

/// Crash-safe staging for a streamed ROM upload.
///
/// Writes go to a uniquely-named temp file in the **same directory** as the
/// final destination; only [`commit`](Self::commit) atomically renames it into
/// place. Until then — and on any early drop (oversized body, client read
/// error, write error) — an existing file at the destination is left
/// **untouched**, and the temp file is removed. This is the difference between
/// a rejected replacement upload and destroying the user's existing ROM.
pub struct RomUploadStaging {
    tmp: tempfile::NamedTempFile,
    file: tokio::fs::File,
    dest: PathBuf,
}

impl RomUploadStaging {
    /// Validate the destination (see [`rom_upload_dest`]) and open a temp file
    /// beside it. Does not touch any existing file at the destination.
    pub fn create(storage: &StorageLocation, system: &str, filename: &str) -> Result<Self> {
        let dest = rom_upload_dest(storage, system, filename)?;
        let parent = dest
            .parent()
            .ok_or_else(|| Error::Other("upload destination has no parent".into()))?;
        let tmp = tempfile::NamedTempFile::new_in(parent).map_err(|e| Error::io(parent, e))?;
        let handle = tmp.reopen().map_err(|e| Error::io(tmp.path(), e))?;
        let file = tokio::fs::File::from_std(handle);
        Ok(Self { tmp, file, dest })
    }

    /// Append a chunk to the staged file.
    pub async fn write_all(&mut self, buf: &[u8]) -> std::io::Result<()> {
        self.file.write_all(buf).await
    }

    /// Flush and atomically move the staged file over the destination. The
    /// destination changes only if this returns `Ok`; before that, any existing
    /// file there is intact.
    pub async fn commit(self) -> Result<PathBuf> {
        let Self {
            tmp,
            mut file,
            dest,
        } = self;
        file.flush().await.map_err(|e| Error::io(&dest, e))?;
        drop(file); // close the write handle before renaming
        tmp.persist(&dest).map_err(|e| Error::io(&dest, e.error))?;
        Ok(dest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::StorageKind;
    use std::fs;
    #[cfg(unix)]
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[tokio::test]
    async fn native_games_only_scans_directly_launchable_files() {
        let temp = tempfile::tempdir().unwrap();
        let storage = StorageLocation::from_path(temp.path().to_path_buf(), StorageKind::Sd);
        let dir = storage.system_roms_dir("native_games").join("Ports");
        fs::create_dir_all(&dir).unwrap();
        let formats = "scummvm svm zsvm win droid unx ios port apk yyp yyz gmd gmk gm6 gm81 exe anygm zgm zdkn zcoi zaitd";
        for ext in formats.split_whitespace() {
            fs::write(
                dir.join(format!("test-{ext}.{}", ext.to_uppercase())),
                "data",
            )
            .unwrap();
        }
        fs::write(dir.join("test.m3u"), "test-zgm.ZGM").unwrap();
        fs::write(dir.join("test.zip"), "data").unwrap();
        let games = list_roms(&storage, "native_games", RegionPreference::default(), None)
            .await
            .unwrap();
        assert_eq!(games.len(), formats.split_whitespace().count());
        for ext in formats.split_whitespace() {
            assert!(
                games.iter().any(
                    |rom| rom.game.rom_filename == format!("test-{ext}.{}", ext.to_uppercase())
                )
            );
        }
    }

    #[test]
    fn scummvm_shared_directory_keeps_other_launchers_and_data() {
        for sibling in ["Second.scummvm", "nested/Other.SVM", "Legacy.m3u"] {
            let temp = tempfile::tempdir().unwrap();
            let storage = StorageLocation::from_path(temp.path().to_owned(), StorageKind::Sd);
            let dir = storage.system_roms_dir("scummvm").join("Shared");
            fs::create_dir_all(dir.join("nested")).unwrap();
            fs::write(dir.join("First.svm"), "first").unwrap();
            fs::write(dir.join(sibling), "second").unwrap();
            fs::write(dir.join("data.bin"), "shared").unwrap();
            let path = "roms/scummvm/Shared/First.svm";
            let group = list_rom_group(&storage, "scummvm", path).unwrap();
            assert_eq!(group[0].kind, FileKind::Primary, "{sibling}");
            delete_rom_group(&storage, "scummvm", path).unwrap();
            assert!(dir.join(sibling).exists());
            assert!(dir.join("data.bin").exists());
        }
    }

    #[test]
    fn scummvm_shared_directory_playlist_only_groups_its_target() {
        let temp = tempfile::tempdir().unwrap();
        let storage = StorageLocation::from_path(temp.path().to_owned(), StorageKind::Sd);
        let root = storage.system_roms_dir("scummvm");
        let dir = root.join("Shared");
        fs::create_dir_all(&dir).unwrap();
        fs::write(root.join("First.m3u"), "Shared/First.svm").unwrap();
        fs::write(dir.join("First.svm"), "first").unwrap();
        fs::write(dir.join("Second.scummvm"), "second").unwrap();
        let system = systems::find_system("scummvm").unwrap();
        let mut raw = Vec::new();
        collect_raw_roms(&root, &storage.roms_dir(), system, &mut raw).unwrap();
        resolve_m3u_containers(&mut raw, &storage.roms_dir(), system);
        assert_eq!(raw.len(), 2);
        assert!(raw.iter().any(|rom| rom.rom_filename == "Second.scummvm"));
        delete_rom_group(&storage, "scummvm", "roms/scummvm/First.m3u").unwrap();
        assert!(dir.join("Second.scummvm").is_file());
    }

    #[test]
    fn scummvm_archive_is_preserved_beside_a_launcher() {
        let temp = tempfile::tempdir().unwrap();
        let storage = StorageLocation::from_path(temp.path().to_path_buf(), StorageKind::Sd);
        let dir = storage.system_roms_dir("scummvm").join("Games");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("other.svm"), "data").unwrap();
        fs::write(dir.join("scumm_monkey.ZSVM"), "archive").unwrap();
        fs::write(dir.join("old.m3u"), "other.svm").unwrap();
        let mut raw = vec![];
        collect_raw_roms(
            &dir,
            &storage.roms_dir(),
            systems::find_system("scummvm").unwrap(),
            &mut raw,
        )
        .unwrap();
        filter_scummvm_shortcuts(&mut raw, "[scummvm]");
        assert_eq!(raw.len(), 3);
        filter_scummvm_shortcuts(&mut raw, "[scummvm]\n[native_games]");
        assert_eq!(raw.len(), 2);
        assert!(raw.iter().all(|rom| !rom.is_m3u));
        let archive = "roms/scummvm/Games/scumm_monkey.ZSVM";
        assert!(!check_rename_allowed(&storage, "scummvm", archive).0);
        assert!(rename_rom(&storage, "scummvm", archive, "other.zsvm").is_err());
        fs::write(
            storage.system_roms_dir("scummvm").join("legacy.m3u"),
            "Games/other.svm",
        )
        .unwrap();
        delete_rom_group(&storage, "scummvm", "roms/scummvm/legacy.m3u").unwrap();
        assert!(storage.root.join(archive).is_file());
        fs::create_dir_all(dir.join("Archive")).unwrap();
        let moved = dir.join("Archive/scumm_monkey.ZSVM");
        fs::rename(storage.root.join(archive), &moved).unwrap();
        delete_rom_group(&storage, "scummvm", "roms/scummvm/Games/other.svm").unwrap();
        assert!(moved.is_file());
    }

    #[tokio::test]
    async fn gamecube_and_ps2_scan_registered_formats() {
        let temp = tempfile::tempdir().unwrap();
        let storage = StorageLocation::from_path(temp.path().to_path_buf(), StorageKind::Sd);
        for folder in ["nintendo_gc", "sony_ps2"] {
            let system = systems::find_system(folder).unwrap();
            let directory = storage.roms_dir().join(folder);
            fs::create_dir_all(&directory).unwrap();
            let mut expected = Vec::new();
            for extension in system
                .extensions
                .iter()
                .filter(|extension| **extension != "m3u")
            {
                let filename = format!("Game-{extension}.{}", extension.to_uppercase());
                fs::write(directory.join(&filename), b"test image").unwrap();
                expected.push(filename);
            }
            fs::write(directory.join("Unsupported.zip"), b"archive").unwrap();
            let roms = list_roms(&storage, folder, RegionPreference::default(), None)
                .await
                .unwrap();
            let mut actual: Vec<_> = roms.into_iter().map(|rom| rom.game.rom_filename).collect();
            actual.sort();
            expected.sort();
            assert_eq!(actual, expected, "discovery for {folder}");
        }
    }

    #[tokio::test]
    async fn ps2_playlist_hides_discs_and_sums_their_sizes() {
        let temp = tempfile::tempdir().unwrap();
        let storage = StorageLocation::from_path(temp.path().to_path_buf(), StorageKind::Sd);
        let directory = storage.roms_dir().join("sony_ps2");
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("Game (Disc 1).iso"), [0; 10]).unwrap();
        fs::write(directory.join("Game (Disc 2).chd"), [0; 20]).unwrap();
        let playlist = "Game (Disc 1).iso\nGame (Disc 2).chd\n";
        fs::write(directory.join("Game.m3u"), playlist).unwrap();
        let roms = list_roms(&storage, "sony_ps2", RegionPreference::default(), None)
            .await
            .unwrap();
        assert_eq!(roms.len(), 1);
        assert_eq!(roms[0].game.rom_filename, "Game.m3u");
        assert_eq!(roms[0].size_bytes, 30 + playlist.len() as u64);
    }

    fn rom_with_mtime(index: usize, mtime_nanos: Option<i128>) -> RomEntry {
        let filename = format!("Game {index}.nes");
        RomEntry {
            game: GameRef::from_parts(
                "nintendo_nes",
                filename.clone(),
                format!("/roms/nintendo_nes/{filename}"),
                None,
            ),
            size_bytes: 1,
            mtime_nanos,
            is_m3u: false,
            is_favorite: false,
            box_art_url: None,
            driver_status: None,
            rating: None,
            players: None,
        }
    }

    #[test]
    fn validate_rom_path_component_rejects_traversal() {
        // Plain names pass — including a substring `..` with no separator,
        // which can't traverse (e.g. a No-Intro `MASTER VER..` style name).
        assert!(validate_rom_path_component("game.nes", "filename").is_ok());
        assert!(validate_rom_path_component("MASTER VER..iso", "filename").is_ok());
        assert!(validate_rom_path_component("nintendo_nes", "system").is_ok());
        // Traversal and separators are rejected.
        assert!(validate_rom_path_component("..", "filename").is_err());
        assert!(validate_rom_path_component(".", "filename").is_err());
        assert!(validate_rom_path_component("", "filename").is_err());
        assert!(validate_rom_path_component("../etc/passwd", "filename").is_err());
        assert!(validate_rom_path_component("sub/dir", "filename").is_err());
        assert!(validate_rom_path_component("back\\slash", "filename").is_err());
    }

    #[test]
    fn rom_upload_dest_stays_within_system_dir() {
        let tmp = tempdir();
        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        // A valid destination lands under roms/<system>/.
        let dest = rom_upload_dest(&storage, "nintendo_nes", "Game.nes").unwrap();
        assert!(dest.starts_with(tmp.join("roms/nintendo_nes")));
        assert_eq!(dest.file_name().unwrap(), "Game.nes");
        // A traversal attempt in either component is refused before any write.
        assert!(rom_upload_dest(&storage, "nintendo_nes", "../../evil").is_err());
        assert!(rom_upload_dest(&storage, "..", "Game.nes").is_err());
    }

    #[test]
    fn is_rom_file_matches_extensions() {
        let sys = systems::find_system("nintendo_nes").unwrap();
        assert!(is_rom_file(Path::new("game.nes"), sys));
        assert!(is_rom_file(Path::new("game.NES"), sys));
        assert!(!is_rom_file(Path::new("game.txt"), sys));
        assert!(is_rom_file(Path::new("multi.m3u"), sys));
    }

    #[test]
    fn arcade_dc_filters_gdrom_chd_files() {
        let sys = systems::find_system("arcade_dc").unwrap();
        // ZIP ROMs are valid
        assert!(is_rom_file(Path::new("ikaruga.zip"), sys));
        // Standalone CHD (non-GD-ROM name) should be valid
        assert!(is_rom_file(Path::new("somegame.chd"), sys));
        // GD-ROM disc images should be filtered out
        assert!(!is_rom_file(Path::new("gdl-0010.chd"), sys));
        assert!(!is_rom_file(Path::new("gds-0009a.chd"), sys));
        assert!(!is_rom_file(Path::new("GDL-0010.chd"), sys));
        assert!(!is_rom_file(Path::new("GDS-0009A.CHD"), sys));
    }

    #[test]
    fn scan_mtime_stats_flags_large_uniform_distribution() {
        let roms: Vec<_> = (0..100)
            .map(|index| rom_with_mtime(index, Some(1_700_000_000_000_000_000)))
            .collect();
        let stats = scan_mtime_stats(&roms);
        assert_eq!(stats.unique_mtimes, 1);
        assert!(stats.is_suspicious());
    }

    #[test]
    fn scan_mtime_stats_accepts_small_uniform_distribution() {
        let roms: Vec<_> = (0..10)
            .map(|index| rom_with_mtime(index, Some(1_700_000_000_000_000_000)))
            .collect();
        assert!(!scan_mtime_stats(&roms).is_suspicious());
    }

    #[test]
    fn non_arcade_dc_chd_not_filtered() {
        // CHD files in other systems should NOT be filtered
        let sega_dc = systems::find_system("sega_dc").unwrap();
        assert!(is_rom_file(Path::new("game.chd"), sega_dc));
        assert!(is_rom_file(Path::new("gdl-0010.chd"), sega_dc));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn list_roms_missing_system_dir_is_empty() {
        let tmp = tempdir();
        fs::create_dir_all(tmp.join("roms")).unwrap();
        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let roms = list_roms(&storage, "nintendo_nes", RegionPreference::default(), None)
            .await
            .unwrap();
        assert!(roms.is_empty());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn list_roms_folds_arcade_chd_companion_size() {
        // Issue #93: system totals under-counted MAME CHD-based sets because
        // the companion directory's size was never folded into the zip's.
        let (_, storage) =
            zip_with_companion_dir("arcade_mame", "kinst.zip", 1000, &[("kinst.chd", 9000)]);
        let roms = list_roms(&storage, "arcade_mame", RegionPreference::default(), None)
            .await
            .unwrap();

        assert_eq!(roms.len(), 1, "the CHD dir must not become its own entry");
        assert_eq!(roms[0].game.rom_filename, "kinst.zip");
        assert_eq!(roms[0].size_bytes, 10000);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn list_roms_folds_multiple_arcade_chd_files_regardless_of_name() {
        // CHD filenames inside don't have to match the zip/dir name at all.
        let (_, storage) = zip_with_companion_dir(
            "arcade_mame",
            "redearth.zip",
            1000,
            &[("cap-wzd-3.chd", 3000), ("cap-wzd-5.chd", 4000)],
        );
        let roms = list_roms(&storage, "arcade_mame", RegionPreference::default(), None)
            .await
            .unwrap();

        assert_eq!(roms.len(), 1);
        assert_eq!(roms[0].size_bytes, 8000);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn list_roms_ignores_same_named_arcade_dir_without_chd_contents() {
        let (_, storage) =
            zip_with_companion_dir("arcade_mame", "kinst.zip", 500, &[("notes.txt", 2000)]);
        let roms = list_roms(&storage, "arcade_mame", RegionPreference::default(), None)
            .await
            .unwrap();

        assert_eq!(roms.len(), 1);
        assert_eq!(
            roms[0].size_bytes, 500,
            "must not fold in a same-named dir with no .chd inside"
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn list_roms_ignores_same_named_dir_for_non_arcade_system() {
        // Even a .chd inside doesn't make it a companion on a non-arcade
        // system — the convention is MAME's.
        let (_, storage) = zip_with_companion_dir("ibm_pc", "game.zip", 500, &[("game.chd", 200)]);
        let roms = list_roms(&storage, "ibm_pc", RegionPreference::default(), None)
            .await
            .unwrap();

        assert_eq!(roms.len(), 1);
        assert_eq!(
            roms[0].size_bytes, 500,
            "must not fold in the unrelated dir"
        );
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "current_thread")]
    async fn list_roms_errors_on_unreadable_nested_dir() {
        let tmp = tempdir();
        let system_dir = tmp.join("roms").join("nintendo_nes");
        let locked = system_dir.join("locked");
        fs::create_dir_all(&locked).unwrap();
        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);

        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let result = list_roms(&storage, "nintendo_nes", RegionPreference::default(), None).await;
        let _ = fs::set_permissions(&locked, fs::Permissions::from_mode(0o755));

        assert!(
            result.is_err(),
            "strict rescan must preserve old rows when a nested directory read fails"
        );
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "current_thread")]
    async fn list_roms_does_not_follow_directory_symlink_cycles() {
        let tmp = tempdir();
        let system_dir = tmp.join("roms").join("nintendo_nes");
        fs::create_dir_all(&system_dir).unwrap();
        fs::write(system_dir.join("Game.nes"), b"data").unwrap();
        symlink(&system_dir, system_dir.join("loop")).unwrap();
        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);

        let roms = list_roms(&storage, "nintendo_nes", RegionPreference::default(), None)
            .await
            .unwrap();

        assert_eq!(roms.len(), 1);
        assert_eq!(roms[0].game.rom_filename, "Game.nes");
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "current_thread")]
    async fn list_roms_errors_rather_than_dropping_a_rom_on_transient_stat_failure() {
        // A real ROM plus an entry whose fs::metadata() fails with a NON-NotFound
        // error (here a self-referential symlink -> ELOOP, standing in for a
        // transient NFS ESTALE/EIO on a single file). The scan must NOT silently
        // omit the failing entry and return Ok: a partial set looks authoritative
        // and the reconcile then deletes the missing games from library.db. It
        // must return Err so stored rows are preserved (the list_roms contract).
        let tmp = tempdir();
        let system_dir = tmp.join("roms").join("nintendo_nes");
        fs::create_dir_all(&system_dir).unwrap();
        fs::write(system_dir.join("Real.nes"), b"data").unwrap();
        // self-loop: metadata() follows the link and fails with ELOOP, not NotFound.
        symlink(system_dir.join("Bad.nes"), system_dir.join("Bad.nes")).unwrap();
        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);

        let result = list_roms(&storage, "nintendo_nes", RegionPreference::default(), None).await;
        assert!(
            result.is_err(),
            "scan must Err (preserve stored rows) on a non-NotFound stat failure, got Ok: {result:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn dir_total_size_does_not_follow_directory_symlink_cycles() {
        let tmp = tempdir();
        let game_dir = tmp.join("game");
        fs::create_dir_all(&game_dir).unwrap();
        fs::write(game_dir.join("data.bin"), [0u8; 7]).unwrap();
        symlink(&game_dir, game_dir.join("loop")).unwrap();

        assert_eq!(dir_total_size(&game_dir), 7);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn probe_returns_has_roms_when_populated() {
        let tmp = tempdir();
        let nes_dir = tmp.join("roms/nintendo_nes");
        fs::create_dir_all(&nes_dir).unwrap();
        fs::write(nes_dir.join("Game.nes"), b"data").unwrap();
        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);

        assert_eq!(
            probe_storage_ready(&storage).await,
            StorageProbe::HasVisibleEntries
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn probe_returns_stable_empty_for_truly_empty_library() {
        // roms_dir exists, no system folders inside — probe sees zero
        // dirents in every visible-system folder twice in a row and
        // stabilizes on StableEmpty so the gate can open.
        let tmp = tempdir();
        fs::create_dir_all(tmp.join("roms")).unwrap();
        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);

        assert_eq!(
            probe_storage_ready(&storage).await,
            StorageProbe::StableEmpty
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn probe_returns_not_ready_when_roms_dir_missing() {
        let tmp = tempdir();
        // roms/ deliberately not created.
        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);

        assert_eq!(probe_storage_ready(&storage).await, StorageProbe::NotReady);
    }

    #[test]
    fn parse_m3u_single_disc() {
        let tmp = tempdir();
        let m3u = tmp.join("game.m3u");
        fs::write(&m3u, "Game (1991)(Publisher).dim\r\n").unwrap();
        let refs = parse_m3u_references(&m3u);
        assert_eq!(refs, vec!["Game (1991)(Publisher).dim"]);
    }

    #[test]
    fn parse_m3u_multi_disc() {
        let tmp = tempdir();
        let m3u = tmp.join("game.m3u");
        fs::write(
            &m3u,
            "Game (Disk 1 of 3)(A).dim\r\nGame (Disk 2 of 3)(B).dim\r\nGame (Disk 3 of 3)(C).dim\r\n",
        )
        .unwrap();
        let refs = parse_m3u_references(&m3u);
        assert_eq!(refs.len(), 3);
        assert_eq!(refs[0], "Game (Disk 1 of 3)(A).dim");
        assert_eq!(refs[2], "Game (Disk 3 of 3)(C).dim");
    }

    #[test]
    fn parse_m3u_comments_and_blanks() {
        let tmp = tempdir();
        let m3u = tmp.join("game.m3u");
        fs::write(&m3u, "# comment\n\ndisc1.chd\n\n# another\ndisc2.chd\n").unwrap();
        let refs = parse_m3u_references(&m3u);
        assert_eq!(refs, vec!["disc1.chd", "disc2.chd"]);
    }

    #[test]
    fn parse_m3u_absolute_path() {
        let tmp = tempdir();
        let m3u = tmp.join("game.m3u");
        fs::write(
            &m3u,
            "/media/nfs/roms/scummvm/Grim Fandango (CD Spanish)/Grim Fandango (CD Spanish).svm\n",
        )
        .unwrap();
        let refs = parse_m3u_references(&m3u);
        assert_eq!(refs, vec!["Grim Fandango (CD Spanish).svm"]);
    }

    #[test]
    fn parse_m3u_windows_backslash_paths() {
        let tmp = tempdir();
        let m3u = tmp.join("game.m3u");
        // Windows-style M3U with backslash paths
        fs::write(&m3u, "subdir\\disc1.chd\r\nsubdir\\disc2.chd\r\n").unwrap();
        let refs = parse_m3u_references(&m3u);
        assert_eq!(refs, vec!["disc1.chd", "disc2.chd"]);
    }

    #[test]
    fn parse_m3u_mixed_path_separators() {
        let tmp = tempdir();
        let m3u = tmp.join("game.m3u");
        // Mix of forward slashes, backslashes, and bare filenames
        fs::write(&m3u, "disc1.chd\nsubdir/disc2.chd\nother\\disc3.chd\n").unwrap();
        let refs = parse_m3u_references(&m3u);
        assert_eq!(refs, vec!["disc1.chd", "disc2.chd", "disc3.chd"]);
    }

    #[test]
    fn parse_m3u_binary_stops_at_non_text() {
        let tmp = tempdir();
        let m3u = tmp.join("game.m3u");
        let mut content = b"Game.dim\r\n".to_vec();
        // Append binary data (like X68000 embedded disc image)
        content.extend_from_slice(&[0xe5; 1024]);
        fs::write(&m3u, &content).unwrap();
        let refs = parse_m3u_references(&m3u);
        assert_eq!(refs, vec!["Game.dim"]);
    }

    #[test]
    fn parse_m3u_nonexistent_file() {
        let refs = parse_m3u_references(Path::new("/nonexistent/path.m3u"));
        assert!(refs.is_empty());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn m3u_dedup_hides_disc_files() {
        let tmp = tempdir();
        let x68k_dir = tmp.join("roms/sharp_x68k");
        fs::create_dir_all(&x68k_dir).unwrap();

        // Create M3U referencing two disc files
        fs::write(
            x68k_dir.join("Game.m3u"),
            "Game (Disk 1).dim\nGame (Disk 2).dim\n",
        )
        .unwrap();
        // Create the disc files (100 bytes each)
        fs::write(x68k_dir.join("Game (Disk 1).dim"), [0u8; 100]).unwrap();
        fs::write(x68k_dir.join("Game (Disk 2).dim"), [0u8; 100]).unwrap();
        // Create a standalone file not referenced by any M3U
        fs::write(x68k_dir.join("Other.dim"), [0u8; 50]).unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let roms = list_roms(&storage, "sharp_x68k", RegionPreference::default(), None)
            .await
            .unwrap();

        // Should have 2 entries: Game.m3u and Other.dim (disc files hidden)
        assert_eq!(roms.len(), 2);

        let m3u_entry = roms.iter().find(|r| r.is_m3u).unwrap();
        assert_eq!(m3u_entry.game.rom_filename, "Game.m3u");
        // M3U size should be its own size + both disc files (200 bytes)
        let m3u_own_size = fs::metadata(x68k_dir.join("Game.m3u")).unwrap().len();
        assert_eq!(m3u_entry.size_bytes, m3u_own_size + 200);

        let other = roms
            .iter()
            .find(|r| r.game.rom_filename == "Other.dim")
            .unwrap();
        assert_eq!(other.size_bytes, 50);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn m3u_dedup_case_insensitive() {
        let tmp = tempdir();
        let x68k_dir = tmp.join("roms/sharp_x68k");
        fs::create_dir_all(&x68k_dir).unwrap();

        // M3U references "game.DIM" but file on disk is "game.dim"
        fs::write(x68k_dir.join("Multi.m3u"), "game.DIM\n").unwrap();
        fs::write(x68k_dir.join("game.dim"), [0u8; 100]).unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let roms = list_roms(&storage, "sharp_x68k", RegionPreference::default(), None)
            .await
            .unwrap();

        // Only the M3U should remain; the .dim should be hidden
        assert_eq!(roms.len(), 1);
        assert!(roms[0].is_m3u);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn m3u_container_consumes_resolved_path_not_same_basename_elsewhere() {
        let tmp = tempdir();
        let psx_dir = tmp.join("roms/sony_psx");
        let game_a = psx_dir.join("Game A");
        let game_b = psx_dir.join("Game B");
        fs::create_dir_all(&game_a).unwrap();
        fs::create_dir_all(&game_b).unwrap();

        fs::write(game_a.join("Game A.m3u"), "Disc 1.chd\n").unwrap();
        fs::write(game_a.join("Disc 1.chd"), [0u8; 100]).unwrap();
        fs::write(game_b.join("Disc 1.chd"), [0u8; 300]).unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let roms = list_roms(&storage, "sony_psx", RegionPreference::default(), None)
            .await
            .unwrap();

        assert_eq!(roms.len(), 2, "Expected M3U + unrelated same-name disc");
        let m3u = roms.iter().find(|r| r.is_m3u).unwrap();
        let m3u_own_size = fs::metadata(game_a.join("Game A.m3u")).unwrap().len();
        assert_eq!(m3u.size_bytes, m3u_own_size + 100);
        assert!(roms.iter().any(|rom| {
            rom.game
                .rom_path
                .ends_with("roms/sony_psx/Game B/Disc 1.chd")
        }));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn scummvm_m3u_dedup_hides_scummvm_in_subfolder() {
        let tmp = tempdir();
        let scummvm_dir = tmp.join("roms/scummvm");
        fs::create_dir_all(&scummvm_dir).unwrap();

        // ScummVM pattern: M3U at root references .svm in subfolder,
        // but subfolder also contains a .scummvm file (which IS in the system's
        // extensions list). The .scummvm file should be hidden by M3U dedup.
        let game_dir = scummvm_dir.join("Cool Game (CD)");
        fs::create_dir_all(&game_dir).unwrap();

        // M3U references a .svm file (absolute path style)
        fs::write(
            scummvm_dir.join("Cool Game (CD).m3u"),
            "/media/roms/scummvm/Cool Game (CD)/Cool Game (CD).svm\n",
        )
        .unwrap();
        // Subfolder has both .svm (not in extensions, won't be picked up) and
        // .scummvm (in extensions, will be picked up)
        fs::write(game_dir.join("Cool Game (CD).svm"), "scummvm-id").unwrap();
        fs::write(game_dir.join("Cool Game (CD).scummvm"), "scummvm-id").unwrap();
        fs::write(game_dir.join("GAME.DAT"), [0u8; 1000]).unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let roms = list_roms(&storage, "scummvm", RegionPreference::default(), None)
            .await
            .unwrap();

        // Should only have the M3U entry; the .scummvm should be hidden
        assert_eq!(roms.len(), 1, "Expected 1 ROM (M3U only), got: {roms:?}");
        assert!(roms[0].is_m3u);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn scummvm_m3u_dedup_count_is_accurate() {
        let tmp = tempdir();
        let scummvm_dir = tmp.join("roms/scummvm");
        fs::create_dir_all(&scummvm_dir).unwrap();

        // Two games: one with M3U wrapper + .scummvm in subfolder,
        // another with just M3U + .svm in subfolder (no .scummvm).
        let game1_dir = scummvm_dir.join("Game One (CD)");
        fs::create_dir_all(&game1_dir).unwrap();
        fs::write(
            scummvm_dir.join("Game One (CD).m3u"),
            "/roms/scummvm/Game One (CD)/Game One (CD).svm\n",
        )
        .unwrap();
        fs::write(game1_dir.join("Game One (CD).svm"), "id1").unwrap();
        fs::write(game1_dir.join("Game One (CD).scummvm"), "id1").unwrap();

        let game2_dir = scummvm_dir.join("Game Two (CD)");
        fs::create_dir_all(&game2_dir).unwrap();
        fs::write(
            scummvm_dir.join("Game Two (CD).m3u"),
            "/roms/scummvm/Game Two (CD)/Game Two (CD).scummvm\n",
        )
        .unwrap();
        fs::write(game2_dir.join("Game Two (CD).scummvm"), "id2").unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);

        let roms = list_roms(&storage, "scummvm", RegionPreference::default(), None)
            .await
            .unwrap();
        assert_eq!(roms.len(), 2, "Expected 2 ROMs (M3Us only), got: {roms:?}");
        assert!(roms.iter().all(|r| r.is_m3u));
    }

    #[test]
    fn scummvm_svm_extension_recognized() {
        let sys = systems::find_system("scummvm").unwrap();
        assert!(
            sys.extensions.contains(&"svm"),
            "ScummVM system should include 'svm' extension"
        );
        assert!(is_rom_file(Path::new("game.svm"), sys));
        assert!(is_rom_file(Path::new("game.SVM"), sys));
        assert!(is_rom_file(Path::new("game.scummvm"), sys));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn scummvm_svm_with_m3u_hides_svm() {
        let tmp = tempdir();
        let scummvm_dir = tmp.join("roms/scummvm");
        let game_dir = scummvm_dir.join("My Game (CD)");
        fs::create_dir_all(&game_dir).unwrap();

        // M3U references .svm in subfolder (absolute Pi-side path)
        fs::write(
            scummvm_dir.join("My Game (CD).m3u"),
            "/media/nfs/roms/scummvm/My Game (CD)/My Game (CD).svm\n",
        )
        .unwrap();
        fs::write(game_dir.join("My Game (CD).svm"), "scummvm-id").unwrap();
        fs::write(game_dir.join("DATA.PAK"), [0u8; 5000]).unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);

        let roms = list_roms(&storage, "scummvm", RegionPreference::default(), None)
            .await
            .unwrap();
        assert_eq!(roms.len(), 1, "Expected 1 ROM (M3U only), got: {roms:?}");
        assert!(roms[0].is_m3u);
        assert_eq!(roms[0].game.rom_filename, "My Game (CD).m3u");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn scummvm_orphan_m3u_hidden() {
        let tmp = tempdir();
        let scummvm_dir = tmp.join("roms/scummvm");
        fs::create_dir_all(&scummvm_dir).unwrap();

        // M3U references a .svm that does NOT exist on disk — this is a stub
        fs::write(
            scummvm_dir.join("Missing Game.m3u"),
            "/media/nfs/roms/scummvm/Missing Game/Missing Game.svm\n",
        )
        .unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);

        let roms = list_roms(&storage, "scummvm", RegionPreference::default(), None)
            .await
            .unwrap();
        assert_eq!(roms.len(), 0, "Orphan M3U should be hidden, got: {roms:?}");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn scummvm_svm_without_m3u_shown() {
        let tmp = tempdir();
        let scummvm_dir = tmp.join("roms/scummvm");
        let game_dir = scummvm_dir.join("Standalone Game");
        fs::create_dir_all(&game_dir).unwrap();

        // .svm file with no M3U wrapper — should be shown as-is
        fs::write(game_dir.join("Standalone Game.svm"), [0u8; 9]).unwrap();
        fs::write(game_dir.join("DATA.PAK"), [0u8; 2000]).unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);

        let roms = list_roms(&storage, "scummvm", RegionPreference::default(), None)
            .await
            .unwrap();
        assert_eq!(
            roms.len(),
            1,
            "Standalone .svm should appear, got: {roms:?}"
        );
        assert_eq!(roms[0].game.rom_filename, "Standalone Game.svm");
        assert!(!roms[0].is_m3u);
        // Issue #102: the official RePlayOS ScummVM pack ships games as a bare
        // .svm with no M3U wrapper — the reported size must cover the whole
        // game folder (marker + data), not just the tiny marker file.
        assert_eq!(
            roms[0].size_bytes, 2009,
            "size must include the folder's data files, not just the .svm marker"
        );
    }

    #[test]
    fn delete_standalone_scummvm_removes_whole_folder() {
        // Issue #104: deleting a standalone (no-M3U) ScummVM game must remove
        // the whole folder, not just the .svm marker file.
        let tmp = tempdir();
        let scummvm_dir = tmp.join("roms/scummvm");
        let game_dir = scummvm_dir.join("Standalone Game");
        fs::create_dir_all(&game_dir).unwrap();
        fs::write(game_dir.join("Standalone Game.svm"), [0u8; 9]).unwrap();
        fs::write(game_dir.join("DATA.PAK"), [0u8; 2000]).unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let report = delete_rom_group(
            &storage,
            "scummvm",
            "roms/scummvm/Standalone Game/Standalone Game.svm",
        )
        .unwrap();

        assert!(report.errors.is_empty());
        assert_eq!(report.bytes_freed, 2009);
        assert!(!game_dir.exists(), "whole game folder must be removed");
    }

    #[test]
    fn list_rom_group_standalone_scummvm_at_system_root_is_unaffected() {
        // Guard: a bare .svm directly under roms/scummvm/ (no per-game
        // subfolder — not the pack's convention) must not be treated as if
        // the entire scummvm/ folder were "the game".
        let tmp = tempdir();
        let scummvm_dir = tmp.join("roms/scummvm");
        fs::create_dir_all(&scummvm_dir).unwrap();
        fs::write(scummvm_dir.join("Loose Game.svm"), [0u8; 9]).unwrap();
        fs::write(scummvm_dir.join("Other Game.svm"), [0u8; 500]).unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let group = list_rom_group(&storage, "scummvm", "roms/scummvm/Loose Game.svm").unwrap();

        assert_eq!(group.len(), 1);
        assert_eq!(group[0].kind, FileKind::Primary);
        assert_eq!(group[0].size_bytes, 9, "must not fold in sibling files");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn psx_m3u_multi_disc_not_affected() {
        // Ensure PSX multi-disc M3U behavior is preserved:
        // M3U shown, disc .chd files hidden.
        let tmp = tempdir();
        let psx_dir = tmp.join("roms/sony_psx");
        fs::create_dir_all(&psx_dir).unwrap();

        // Multi-disc PSX game with M3U
        fs::write(
            psx_dir.join("Final Fantasy VII.m3u"),
            "Final Fantasy VII (Disc 1).chd\nFinal Fantasy VII (Disc 2).chd\nFinal Fantasy VII (Disc 3).chd\n",
        )
        .unwrap();
        fs::write(psx_dir.join("Final Fantasy VII (Disc 1).chd"), [0u8; 500]).unwrap();
        fs::write(psx_dir.join("Final Fantasy VII (Disc 2).chd"), [0u8; 500]).unwrap();
        fs::write(psx_dir.join("Final Fantasy VII (Disc 3).chd"), [0u8; 500]).unwrap();

        // Single-disc PSX game (no M3U)
        fs::write(psx_dir.join("Crash Bandicoot.chd"), [0u8; 300]).unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);

        // list_roms: M3U + standalone game
        let roms = list_roms(&storage, "sony_psx", RegionPreference::default(), None)
            .await
            .unwrap();
        assert_eq!(roms.len(), 2, "Expected 2 ROMs, got: {roms:?}");

        let m3u = roms.iter().find(|r| r.is_m3u).unwrap();
        assert_eq!(m3u.game.rom_filename, "Final Fantasy VII.m3u");
        // M3U size should include disc file sizes
        let m3u_own_size = fs::metadata(psx_dir.join("Final Fantasy VII.m3u"))
            .unwrap()
            .len();
        assert_eq!(m3u.size_bytes, m3u_own_size + 1500);

        let standalone = roms.iter().find(|r| !r.is_m3u).unwrap();
        assert_eq!(standalone.game.rom_filename, "Crash Bandicoot.chd");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn x68k_m3u_multi_disc_not_affected() {
        // Ensure X68000 multi-disc M3U behavior is preserved.
        let tmp = tempdir();
        let x68k_dir = tmp.join("roms/sharp_x68k");
        fs::create_dir_all(&x68k_dir).unwrap();

        fs::write(
            x68k_dir.join("Game.m3u"),
            "Game (Disk 1).dim\nGame (Disk 2).dim\n",
        )
        .unwrap();
        fs::write(x68k_dir.join("Game (Disk 1).dim"), [0u8; 100]).unwrap();
        fs::write(x68k_dir.join("Game (Disk 2).dim"), [0u8; 100]).unwrap();
        fs::write(x68k_dir.join("Other.dim"), [0u8; 50]).unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);

        let roms = list_roms(&storage, "sharp_x68k", RegionPreference::default(), None)
            .await
            .unwrap();
        assert_eq!(
            roms.len(),
            2,
            "Expected 2 ROMs (M3U + standalone), got: {roms:?}"
        );
        assert!(
            roms.iter()
                .any(|r| r.is_m3u && r.game.rom_filename == "Game.m3u")
        );
        assert!(roms.iter().any(|r| r.game.rom_filename == "Other.dim"));
    }

    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNTER: AtomicU32 = AtomicU32::new(0);

    fn tempdir() -> PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("replay-test-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Fixture for the CHD-companion tests: `roms/<system>/<zip>` plus,
    /// when `dir_files` is non-empty, a same-named directory holding those
    /// files. Returns the system dir and the storage rooted at the tempdir.
    fn zip_with_companion_dir(
        system: &str,
        zip: &str,
        zip_size: usize,
        dir_files: &[(&str, usize)],
    ) -> (PathBuf, StorageLocation) {
        let tmp = tempdir();
        let system_dir = tmp.join("roms").join(system);
        fs::create_dir_all(&system_dir).unwrap();
        fs::write(system_dir.join(zip), vec![0u8; zip_size]).unwrap();
        if !dir_files.is_empty() {
            let dir = system_dir.join(zip.strip_suffix(".zip").unwrap());
            fs::create_dir_all(&dir).unwrap();
            for (name, size) in dir_files {
                fs::write(dir.join(name), vec![0u8; *size]).unwrap();
            }
        }
        let storage = StorageLocation::from_path(tmp, crate::storage::StorageKind::Sd);
        (system_dir, storage)
    }

    // --- parse_cue_file_references ---

    #[test]
    fn parse_cue_simple_bin() {
        let tmp = tempdir();
        let cue = tmp.join("game.cue");
        fs::write(
            &cue,
            "FILE \"GAME.BIN\" BINARY\n  TRACK 01 MODE1/2352\n    INDEX 01 00:00:00\n",
        )
        .unwrap();
        let refs = parse_cue_file_references(&cue);
        assert_eq!(refs, vec!["GAME.BIN"]);
    }

    #[test]
    fn parse_cue_multiple_bins() {
        let tmp = tempdir();
        let cue = tmp.join("game.cue");
        fs::write(
            &cue,
            "FILE \"Track 01.bin\" BINARY\n  TRACK 01 MODE1/2352\n    INDEX 01 00:00:00\n\
             FILE \"Track 02.bin\" BINARY\n  TRACK 02 AUDIO\n    INDEX 01 00:00:00\n",
        )
        .unwrap();
        let refs = parse_cue_file_references(&cue);
        assert_eq!(refs, vec!["Track 01.bin", "Track 02.bin"]);
    }

    #[test]
    fn parse_cue_nonexistent() {
        let refs = parse_cue_file_references(Path::new("/nonexistent/game.cue"));
        assert!(refs.is_empty());
    }

    #[test]
    fn parse_gdi_tracks() {
        let tmp = tempdir();
        let gdi = tmp.join("game.gdi");
        fs::write(
            &gdi,
            "3\n1 0 4 2352 track01.bin 0\n2 450 0 2352 track02.raw 0\n3 45150 4 2352 track03.bin 0\n",
        )
        .unwrap();

        let refs = parse_gdi_file_references(&gdi);
        assert_eq!(refs, vec!["track01.bin", "track02.raw", "track03.bin"]);
    }

    // --- is_binary_m3u ---

    #[test]
    fn detect_binary_m3u() {
        let tmp = tempdir();
        let m3u = tmp.join("game.m3u");
        let mut content = b"Game.dim\r\n".to_vec();
        content.extend_from_slice(&[0xe5; 256]);
        fs::write(&m3u, &content).unwrap();
        assert!(is_binary_m3u(&m3u));
    }

    #[test]
    fn detect_text_m3u() {
        let tmp = tempdir();
        let m3u = tmp.join("game.m3u");
        fs::write(&m3u, "Disc1.chd\nDisc2.chd\n").unwrap();
        assert!(!is_binary_m3u(&m3u));
    }

    // --- parse_disc_pattern ---

    #[test]
    fn parse_disc_pattern_standard() {
        let (base, num) = parse_disc_pattern("Panzer Dragoon Saga (USA) (Disc 1).chd").unwrap();
        assert_eq!(num, 1);
        assert_eq!(base, "Panzer Dragoon Saga (USA).chd");
    }

    #[test]
    fn parse_disc_pattern_disk_variant() {
        let (base, num) = parse_disc_pattern("Game (1989)(System Sacom)(Disk 2 of 4).dim").unwrap();
        assert_eq!(num, 2);
        assert_eq!(base, "Game (1989)(System Sacom).dim");
    }

    #[test]
    fn parse_disc_pattern_no_match() {
        assert!(parse_disc_pattern("Sonic The Hedgehog (USA).md").is_none());
    }

    #[test]
    fn parse_disc_pattern_side_a() {
        let (base, num) = parse_disc_pattern("Arkanoid (1987)(Imagine)(GB)(Side A).dsk").unwrap();
        assert_eq!(num, 1);
        assert_eq!(base, "Arkanoid (1987)(Imagine)(GB).dsk");
    }

    #[test]
    fn parse_disc_pattern_side_b() {
        let (base, num) = parse_disc_pattern("Arkanoid (1987)(Imagine)(GB)(Side B).dsk").unwrap();
        assert_eq!(num, 2);
        assert_eq!(base, "Arkanoid (1987)(Imagine)(GB).dsk");
    }

    #[test]
    fn parse_disc_pattern_side_c() {
        let (base, num) = parse_disc_pattern("Game (1990)(Publisher)(Side C).dsk").unwrap();
        assert_eq!(num, 3);
        assert_eq!(base, "Game (1990)(Publisher).dsk");
    }

    #[test]
    fn parse_disc_pattern_tape() {
        let (base, num) =
            parse_disc_pattern("UROK (2019)(RetroWorks)(es)(Tape 1 of 3).cdt").unwrap();
        assert_eq!(num, 1);
        assert_eq!(base, "UROK (2019)(RetroWorks)(es).cdt");
    }

    #[test]
    fn parse_disc_pattern_tape_2() {
        let (base, num) =
            parse_disc_pattern("UROK (2019)(RetroWorks)(es)(Tape 2 of 3).cdt").unwrap();
        assert_eq!(num, 2);
        assert_eq!(base, "UROK (2019)(RetroWorks)(es).cdt");
    }

    #[test]
    fn parse_disc_pattern_part() {
        let (base, num) =
            parse_disc_pattern("Cero Absoluto (2016)(ESP Soft)(es)(Part 1 of 2).cdt").unwrap();
        assert_eq!(num, 1);
        assert_eq!(base, "Cero Absoluto (2016)(ESP Soft)(es).cdt");
    }

    #[test]
    fn parse_disc_pattern_part_2() {
        let (base, num) =
            parse_disc_pattern("Cero Absoluto (2016)(ESP Soft)(es)(Part 2 of 2).cdt").unwrap();
        assert_eq!(num, 2);
        assert_eq!(base, "Cero Absoluto (2016)(ESP Soft)(es).cdt");
    }

    // --- detect_disc_set ---

    #[test]
    fn detect_multi_disc_set() {
        let tmp = tempdir();
        let saturn_dir = tmp.join("roms/sega_st");
        fs::create_dir_all(&saturn_dir).unwrap();

        fs::write(saturn_dir.join("PDS (USA) (Disc 1).chd"), [0u8; 100]).unwrap();
        fs::write(saturn_dir.join("PDS (USA) (Disc 2).chd"), [0u8; 100]).unwrap();
        fs::write(saturn_dir.join("PDS (USA) (Disc 3).chd"), [0u8; 100]).unwrap();
        fs::write(saturn_dir.join("PDS (USA) (Disc 4).chd"), [0u8; 100]).unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let info = detect_disc_set(&storage, "sega_st", "PDS (USA) (Disc 1).chd").unwrap();

        assert_eq!(info.disc_number, 1);
        assert_eq!(info.total_discs, 4);
        assert_eq!(info.siblings.len(), 4);
    }

    #[test]
    fn detect_single_disc_returns_none() {
        let tmp = tempdir();
        let saturn_dir = tmp.join("roms/sega_st");
        fs::create_dir_all(&saturn_dir).unwrap();

        fs::write(saturn_dir.join("Game (Disc 1).chd"), [0u8; 100]).unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        assert!(detect_disc_set(&storage, "sega_st", "Game (Disc 1).chd").is_none());
    }

    // --- list_rom_group ---

    #[test]
    fn group_single_file() {
        let tmp = tempdir();
        let nes_dir = tmp.join("roms/nintendo_nes");
        fs::create_dir_all(&nes_dir).unwrap();
        fs::write(nes_dir.join("Sonic.nes"), [0u8; 256]).unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let group =
            list_rom_group(&storage, "nintendo_nes", "roms/nintendo_nes/Sonic.nes").unwrap();

        assert_eq!(group.len(), 1);
        assert_eq!(group[0].kind, FileKind::Primary);
        assert_eq!(group[0].size_bytes, 256);
    }

    #[test]
    fn group_m3u_with_disc_files() {
        let tmp = tempdir();
        let psx_dir = tmp.join("roms/sony_psx");
        fs::create_dir_all(&psx_dir).unwrap();

        fs::write(
            psx_dir.join("FF7.m3u"),
            "FF7 (Disc 1).chd\nFF7 (Disc 2).chd\nFF7 (Disc 3).chd\n",
        )
        .unwrap();
        fs::write(psx_dir.join("FF7 (Disc 1).chd"), [0u8; 500]).unwrap();
        fs::write(psx_dir.join("FF7 (Disc 2).chd"), [0u8; 600]).unwrap();
        fs::write(psx_dir.join("FF7 (Disc 3).chd"), [0u8; 700]).unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let group = list_rom_group(&storage, "sony_psx", "roms/sony_psx/FF7.m3u").unwrap();

        // Should have: 1 primary (M3U) + 3 disc files
        assert_eq!(group.len(), 4);
        assert_eq!(
            group.iter().filter(|g| g.kind == FileKind::Primary).count(),
            1
        );
        assert_eq!(group.iter().filter(|g| g.kind == FileKind::Disc).count(), 3);
        let total_size: u64 = group.iter().map(|g| g.size_bytes).sum();
        assert!(total_size > 1800); // At least the disc file sizes
    }

    #[test]
    fn group_m3u_with_sbi_companions() {
        let tmp = tempdir();
        let psx_dir = tmp.join("roms/sony_psx");
        fs::create_dir_all(&psx_dir).unwrap();

        fs::write(psx_dir.join("FF8.m3u"), "FF8 (Disc 1).chd\n").unwrap();
        fs::write(psx_dir.join("FF8 (Disc 1).chd"), [0u8; 500]).unwrap();
        fs::write(psx_dir.join("FF8 (Disc 1).sbi"), [0u8; 50]).unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let group = list_rom_group(&storage, "sony_psx", "roms/sony_psx/FF8.m3u").unwrap();

        // M3U + disc CHD + SBI companion
        assert_eq!(group.len(), 3);
        assert!(group.iter().any(|g| g.kind == FileKind::Companion));
    }

    #[test]
    fn group_cue_with_bin() {
        let tmp = tempdir();
        let saturn_dir = tmp.join("roms/sega_st/Game");
        fs::create_dir_all(&saturn_dir).unwrap();

        fs::write(
            saturn_dir.join("Game.cue"),
            "FILE \"GAME.BIN\" BINARY\n  TRACK 01 MODE1/2352\n",
        )
        .unwrap();
        fs::write(saturn_dir.join("GAME.BIN"), [0u8; 1000]).unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let group = list_rom_group(&storage, "sega_st", "roms/sega_st/Game/Game.cue").unwrap();

        assert_eq!(group.len(), 2);
        assert!(group.iter().any(|g| g.kind == FileKind::Primary));
        assert!(group.iter().any(|g| g.kind == FileKind::Disc));
    }

    #[test]
    fn group_gdi_with_tracks() {
        let tmp = tempdir();
        let dc_dir = tmp.join("roms/sega_dc/Game");
        fs::create_dir_all(&dc_dir).unwrap();

        fs::write(
            dc_dir.join("Game.gdi"),
            "3\n1 0 4 2352 track01.bin 0\n2 450 0 2352 track02.raw 0\n3 45150 4 2352 track03.bin 0\n",
        )
        .unwrap();
        fs::write(dc_dir.join("track01.bin"), [0u8; 100]).unwrap();
        fs::write(dc_dir.join("track02.raw"), [0u8; 200]).unwrap();
        fs::write(dc_dir.join("track03.bin"), [0u8; 300]).unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let group = list_rom_group(&storage, "sega_dc", "roms/sega_dc/Game/Game.gdi").unwrap();

        assert_eq!(group.len(), 4);
        assert!(group.iter().any(|g| g.kind == FileKind::Primary));
        assert_eq!(
            group
                .iter()
                .filter(|g| g.kind == FileKind::Disc)
                .map(|g| g.size_bytes)
                .sum::<u64>(),
            600
        );
        assert_eq!(group.iter().filter(|g| g.kind == FileKind::Disc).count(), 3);
    }

    #[test]
    fn group_chd_with_sbi() {
        let tmp = tempdir();
        let psx_dir = tmp.join("roms/sony_psx");
        fs::create_dir_all(&psx_dir).unwrap();

        fs::write(psx_dir.join("Game.chd"), [0u8; 500]).unwrap();
        fs::write(psx_dir.join("Game.sbi"), [0u8; 30]).unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let group = list_rom_group(&storage, "sony_psx", "roms/sony_psx/Game.chd").unwrap();

        assert_eq!(group.len(), 2);
        assert!(group.iter().any(|g| g.kind == FileKind::Primary));
        assert!(group.iter().any(|g| g.kind == FileKind::Companion));
    }

    #[test]
    fn group_scummvm_m3u_includes_game_dir() {
        let tmp = tempdir();
        let scummvm_dir = tmp.join("roms/scummvm");
        let game_dir = scummvm_dir.join("Cool Game (CD)");
        fs::create_dir_all(&game_dir).unwrap();

        fs::write(
            scummvm_dir.join("Cool Game (CD).m3u"),
            format!(
                "{}/Cool Game (CD)/Cool Game (CD).svm\n",
                scummvm_dir.display()
            ),
        )
        .unwrap();
        fs::write(game_dir.join("Cool Game (CD).svm"), "scummvm-id").unwrap();
        fs::write(game_dir.join("DATA.PAK"), [0u8; 5000]).unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let group = list_rom_group(&storage, "scummvm", "roms/scummvm/Cool Game (CD).m3u").unwrap();

        // Primary M3U + DataDir
        assert_eq!(group.len(), 2);
        assert!(group.iter().any(|g| g.kind == FileKind::Primary));
        assert!(group.iter().any(|g| g.kind == FileKind::DataDir));
        // DataDir should include size of both files in the game directory
        let dir_entry = group.iter().find(|g| g.kind == FileKind::DataDir).unwrap();
        assert!(dir_entry.size_bytes >= 5000);
    }

    // --- delete_rom_group ---

    #[test]
    fn delete_single_file_group() {
        let tmp = tempdir();
        let nes_dir = tmp.join("roms/nintendo_nes");
        fs::create_dir_all(&nes_dir).unwrap();
        fs::write(nes_dir.join("Game.nes"), [0u8; 256]).unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let report =
            delete_rom_group(&storage, "nintendo_nes", "roms/nintendo_nes/Game.nes").unwrap();

        assert_eq!(report.deleted.len(), 1);
        assert_eq!(report.bytes_freed, 256);
        assert!(report.errors.is_empty());
        assert!(!nes_dir.join("Game.nes").exists());
    }

    #[test]
    fn delete_m3u_with_discs() {
        let tmp = tempdir();
        let psx_dir = tmp.join("roms/sony_psx");
        fs::create_dir_all(&psx_dir).unwrap();

        fs::write(
            psx_dir.join("Game.m3u"),
            "Game (Disc 1).chd\nGame (Disc 2).chd\n",
        )
        .unwrap();
        fs::write(psx_dir.join("Game (Disc 1).chd"), [0u8; 500]).unwrap();
        fs::write(psx_dir.join("Game (Disc 2).chd"), [0u8; 600]).unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let report = delete_rom_group(&storage, "sony_psx", "roms/sony_psx/Game.m3u").unwrap();

        assert!(report.errors.is_empty());
        assert!(!psx_dir.join("Game.m3u").exists());
        assert!(!psx_dir.join("Game (Disc 1).chd").exists());
        assert!(!psx_dir.join("Game (Disc 2).chd").exists());
    }

    #[test]
    fn delete_cue_bin_in_subdir() {
        let tmp = tempdir();
        let saturn_dir = tmp.join("roms/sega_st/Game");
        fs::create_dir_all(&saturn_dir).unwrap();

        fs::write(saturn_dir.join("Game.cue"), "FILE \"GAME.BIN\" BINARY\n").unwrap();
        fs::write(saturn_dir.join("GAME.BIN"), [0u8; 1000]).unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let report = delete_rom_group(&storage, "sega_st", "roms/sega_st/Game/Game.cue").unwrap();

        assert!(report.errors.is_empty());
        assert!(!saturn_dir.join("Game.cue").exists());
        assert!(!saturn_dir.join("GAME.BIN").exists());
        // Empty subdirectory should be cleaned up.
        assert!(!saturn_dir.exists());
    }

    #[test]
    fn delete_scummvm_with_game_dir() {
        let tmp = tempdir();
        let scummvm_dir = tmp.join("roms/scummvm");
        let game_dir = scummvm_dir.join("Cool Game");
        fs::create_dir_all(&game_dir).unwrap();

        fs::write(
            scummvm_dir.join("Cool Game.m3u"),
            format!("{}/Cool Game/Cool Game.svm\n", scummvm_dir.display()),
        )
        .unwrap();
        fs::write(game_dir.join("Cool Game.svm"), "scummvm-id").unwrap();
        fs::write(game_dir.join("DATA.PAK"), [0u8; 5000]).unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let report = delete_rom_group(&storage, "scummvm", "roms/scummvm/Cool Game.m3u").unwrap();

        assert!(report.errors.is_empty());
        assert!(!scummvm_dir.join("Cool Game.m3u").exists());
        assert!(!game_dir.exists());
    }

    #[test]
    fn delete_arcade_mame_zip_removes_chd_companion_dir() {
        // Issue #84: MAME CHD-based sets (e.g. Killer Instinct) store the
        // disc image in a directory sharing the zip's exact basename.
        let (mame_dir, storage) =
            zip_with_companion_dir("arcade_mame", "kinst.zip", 1000, &[("kinst.chd", 9000)]);
        let report =
            delete_rom_group(&storage, "arcade_mame", "roms/arcade_mame/kinst.zip").unwrap();

        assert!(report.errors.is_empty());
        assert_eq!(report.bytes_freed, 10000);
        assert!(!mame_dir.join("kinst.zip").exists());
        assert!(!mame_dir.join("kinst").exists());
    }

    #[test]
    fn delete_arcade_mame_zip_removes_multi_chd_companion_dir() {
        // Some sets (e.g. R-Type Delta/Raycrisis, Mace, Red Earth) ship more
        // than one CHD per set, with filenames that don't match the zip name.
        let (mame_dir, storage) = zip_with_companion_dir(
            "arcade_mame",
            "raycris.zip",
            1000,
            &[("raycris.chd", 4000), ("raycrisj.chd", 5000)],
        );
        let report =
            delete_rom_group(&storage, "arcade_mame", "roms/arcade_mame/raycris.zip").unwrap();

        assert!(report.errors.is_empty());
        assert_eq!(report.bytes_freed, 10000);
        assert!(!mame_dir.join("raycris").exists());
    }

    #[test]
    fn delete_arcade_zip_without_companion_dir_is_unaffected() {
        // No companion directory: behaves exactly like a plain single-file delete.
        let (_, storage) = zip_with_companion_dir("arcade_mame", "pacman.zip", 500, &[]);
        let report =
            delete_rom_group(&storage, "arcade_mame", "roms/arcade_mame/pacman.zip").unwrap();

        assert!(report.errors.is_empty());
        assert_eq!(report.deleted.len(), 1);
        assert_eq!(report.bytes_freed, 500);
    }

    #[test]
    fn delete_arcade_zip_ignores_same_named_dir_without_chd_contents() {
        // A same-named directory next to an arcade ZIP isn't necessarily a
        // CHD companion — it could be unrelated user content (notes, artwork,
        // extracted files). Only a directory that actually contains a .chd
        // may be folded into the ROM and deleted alongside it.
        let (mame_dir, storage) =
            zip_with_companion_dir("arcade_mame", "kinst.zip", 500, &[("notes.txt", 2000)]);
        let report =
            delete_rom_group(&storage, "arcade_mame", "roms/arcade_mame/kinst.zip").unwrap();

        assert!(report.errors.is_empty());
        assert_eq!(
            report.bytes_freed, 500,
            "must not fold in the non-CHD dir's size"
        );
        assert!(!mame_dir.join("kinst.zip").exists());
        assert!(
            mame_dir.join("kinst").exists(),
            "non-CHD sibling dir must survive delete"
        );
    }

    #[test]
    fn delete_non_arcade_zip_ignores_same_named_sibling_dir() {
        // The companion-dir convention is MAME-specific; a non-arcade system's
        // zip must never treat a coincidentally same-named directory as part
        // of the ROM (e.g. ibm_pc, which also uses bare .zip files) — even
        // when that directory happens to contain a .chd.
        let (pc_dir, storage) =
            zip_with_companion_dir("ibm_pc", "game.zip", 500, &[("game.chd", 200)]);
        let report = delete_rom_group(&storage, "ibm_pc", "roms/ibm_pc/game.zip").unwrap();

        assert!(report.errors.is_empty());
        assert_eq!(report.bytes_freed, 500);
        assert!(
            pc_dir.join("game").exists(),
            "unrelated sibling dir must survive"
        );
    }

    // --- check_rename_allowed ---

    #[test]
    fn rename_allowed_for_single_file() {
        let tmp = tempdir();
        let nes_dir = tmp.join("roms/nintendo_nes");
        fs::create_dir_all(&nes_dir).unwrap();
        fs::write(nes_dir.join("Game.nes"), [0u8; 10]).unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let (allowed, reason) =
            check_rename_allowed(&storage, "nintendo_nes", "roms/nintendo_nes/Game.nes");
        assert!(allowed);
        assert!(reason.is_none());
    }

    #[test]
    fn rename_blocked_for_cue() {
        let tmp = tempdir();
        let dir = tmp.join("roms/sega_st");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("Game.cue"), "FILE \"G.BIN\" BINARY\n").unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let (allowed, reason) = check_rename_allowed(&storage, "sega_st", "roms/sega_st/Game.cue");
        assert!(!allowed);
        assert!(reason.is_some());
    }

    #[test]
    fn rename_blocked_for_scummvm_m3u() {
        let tmp = tempdir();
        let dir = tmp.join("roms/scummvm");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("Game.m3u"), "/path/to/Game.svm\n").unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let (allowed, reason) = check_rename_allowed(&storage, "scummvm", "roms/scummvm/Game.m3u");
        assert!(!allowed);
        assert!(reason.is_some());
    }

    #[test]
    fn rename_blocked_for_binary_m3u() {
        let tmp = tempdir();
        let dir = tmp.join("roms/sharp_x68k");
        fs::create_dir_all(&dir).unwrap();

        let mut content = b"Game.dim\r\n".to_vec();
        content.extend_from_slice(&[0xe5; 256]);
        fs::write(dir.join("Game.m3u"), &content).unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let (allowed, reason) =
            check_rename_allowed(&storage, "sharp_x68k", "roms/sharp_x68k/Game.m3u");
        assert!(!allowed);
        assert!(reason.is_some());
    }

    #[test]
    fn rename_blocked_for_arcade_zip_with_chd_companion() {
        // The emulator core matches an arcade ROM to its driver by filename,
        // not content, so a rename would break the game regardless of
        // whether the companion CHD directory is kept in sync.
        let (_, storage) =
            zip_with_companion_dir("arcade_mame", "kinst.zip", 500, &[("kinst.chd", 500)]);
        let (allowed, reason) =
            check_rename_allowed(&storage, "arcade_mame", "roms/arcade_mame/kinst.zip");
        assert!(!allowed);
        assert!(reason.is_some());
    }

    #[test]
    fn rename_allowed_for_arcade_zip_without_chd_companion() {
        let (_, storage) = zip_with_companion_dir("arcade_mame", "pacman.zip", 500, &[]);
        let (allowed, reason) =
            check_rename_allowed(&storage, "arcade_mame", "roms/arcade_mame/pacman.zip");
        assert!(allowed);
        assert!(reason.is_none());
    }

    #[test]
    fn rename_allowed_for_non_arcade_zip_with_same_named_chd_dir() {
        // The companion convention is arcade-only: a non-arcade zip with a
        // coincidentally same-named dir (even one holding a .chd) renames
        // freely, and the dir stays put.
        let (pc_dir, storage) =
            zip_with_companion_dir("ibm_pc", "game.zip", 500, &[("game.chd", 200)]);
        let (allowed, reason) = check_rename_allowed(&storage, "ibm_pc", "roms/ibm_pc/game.zip");
        assert!(allowed);
        assert!(reason.is_none());

        rename_rom(&storage, "ibm_pc", "roms/ibm_pc/game.zip", "game2.zip").unwrap();
        assert!(pc_dir.join("game").exists(), "unrelated dir must not move");
        assert!(!pc_dir.join("game2").exists());
    }

    #[test]
    fn rename_moves_chd_companion_dir_as_a_defensive_fallback() {
        // check_rename_allowed steers the UI away from renaming these games,
        // but rename_rom() itself still keeps the companion dir in sync as a
        // safety net for any caller that renames anyway (e.g. a direct API
        // call), so the size/delete fixes don't regress even in that case.
        let (mame_dir, storage) =
            zip_with_companion_dir("arcade_mame", "kinst.zip", 500, &[("kinst.chd", 9000)]);
        rename_rom(
            &storage,
            "arcade_mame",
            "roms/arcade_mame/kinst.zip",
            "kinst2.zip",
        )
        .unwrap();

        assert!(!mame_dir.join("kinst").exists());
        assert!(mame_dir.join("kinst2").join("kinst.chd").exists());
    }

    #[test]
    fn rename_fails_before_moving_anything_when_companion_destination_exists() {
        // Preflight check: if the target companion directory is already
        // taken, the rename must fail up front rather than leave the
        // primary file renamed with a stale, orphaned companion directory.
        let (mame_dir, storage) =
            zip_with_companion_dir("arcade_mame", "kinst.zip", 500, &[("kinst.chd", 9000)]);
        // Pre-existing directory occupying the rename's target companion path.
        fs::create_dir_all(mame_dir.join("kinst2")).unwrap();

        let result = rename_rom(
            &storage,
            "arcade_mame",
            "roms/arcade_mame/kinst.zip",
            "kinst2.zip",
        );

        assert!(result.is_err());
        assert!(
            mame_dir.join("kinst.zip").exists(),
            "primary file must not have moved"
        );
        assert!(
            mame_dir.join("kinst").exists(),
            "companion dir must not have moved"
        );
    }

    #[test]
    fn rename_allowed_for_text_m3u() {
        let tmp = tempdir();
        let dir = tmp.join("roms/sony_psx");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("Game.m3u"), "Game (Disc 1).chd\n").unwrap();

        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let (allowed, _) = check_rename_allowed(&storage, "sony_psx", "roms/sony_psx/Game.m3u");
        assert!(allowed);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn write_rom_creates_system_dir() {
        let tmp = tempdir();
        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let system_dir = tmp.join("roms/nintendo_nes");
        assert!(!system_dir.exists());

        let dest = write_rom(&storage, "nintendo_nes", "game.nes", b"NES\x1a payload")
            .await
            .unwrap();

        assert_eq!(dest, system_dir.join("game.nes"));
        assert!(system_dir.is_dir());
        assert_eq!(fs::read(&dest).unwrap(), b"NES\x1a payload");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn write_rom_overwrites_existing_file() {
        let tmp = tempdir();
        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        write_rom(&storage, "sega_smd", "rom.bin", b"old")
            .await
            .unwrap();
        let dest = write_rom(&storage, "sega_smd", "rom.bin", b"newer payload")
            .await
            .unwrap();
        assert_eq!(fs::read(dest).unwrap(), b"newer payload");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn upload_staging_commit_replaces_atomically() {
        let tmp = tempdir();
        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let dest = tmp.join("roms/nintendo_nes/game.nes");

        let mut staging = RomUploadStaging::create(&storage, "nintendo_nes", "game.nes").unwrap();
        // Before commit, nothing exists at the destination.
        assert!(!dest.exists());
        staging.write_all(b"NES\x1a").await.unwrap();
        staging.write_all(b" payload").await.unwrap();
        let committed = staging.commit().await.unwrap();

        assert_eq!(committed, dest);
        assert_eq!(fs::read(&dest).unwrap(), b"NES\x1a payload");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn upload_staging_drop_without_commit_preserves_existing_rom() {
        // Regression: a failed/oversized/aborted replacement upload must NOT
        // destroy the user's existing ROM. Staging that is dropped without a
        // commit leaves the destination untouched and cleans up its temp file.
        let tmp = tempdir();
        let storage = StorageLocation::from_path(tmp.clone(), crate::storage::StorageKind::Sd);
        let dest = write_rom(&storage, "nintendo_nes", "game.nes", b"ORIGINAL ROM")
            .await
            .unwrap();
        let system_dir = dest.parent().unwrap().to_path_buf();

        {
            let mut staging =
                RomUploadStaging::create(&storage, "nintendo_nes", "game.nes").unwrap();
            // Simulate a partial transfer that then fails: write, never commit.
            staging
                .write_all(b"partial junk that should vanish")
                .await
                .unwrap();
            // staging dropped here without commit (as the handler does on error)
        }

        // The original ROM is intact...
        assert_eq!(fs::read(&dest).unwrap(), b"ORIGINAL ROM");
        // ...and no temp file leaked into the system directory.
        let leftovers: Vec<_> = fs::read_dir(&system_dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(
            leftovers,
            vec![std::ffi::OsString::from("game.nes")],
            "only the original ROM should remain, got: {leftovers:?}"
        );
    }
}
