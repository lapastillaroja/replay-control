use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, ErrorCode, MAIN_DB, OpenFlags, backup::NO_PROGRESS};
use tempfile::{Builder, NamedTempFile};

use super::db::{USER_DATA_DB_FILE, UserDataDb};
use crate::sqlite::has_invalid_sqlite_header;
use crate::storage::{RC_DIR, StorageKind, StorageLocation};
use crate::storage_id::StorageId;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Only confirmed damage should offer Reset. A locked or missing mount must be retried.
fn is_corrupt(path: &Path) -> Result<bool> {
    if !path.try_exists()? {
        return Ok(false);
    }
    if has_invalid_sqlite_header(path) {
        return Ok(true);
    }
    let check = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .and_then(|db| db.query_row("PRAGMA quick_check", [], |row| row.get::<_, String>(0)));
    match check {
        Ok(result) => Ok(result != "ok"),
        Err(e)
            if matches!(
                e.sqlite_error_code(),
                Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
            ) =>
        {
            Ok(true)
        }
        Err(e) => Err(e.into()),
    }
}

/// None means confirmed corruption. Propagate transient errors for retry.
pub fn open_checked(path: &Path) -> Result<Option<Connection>> {
    if is_corrupt(path)? {
        return Ok(None);
    }
    let (conn, damaged) = UserDataDb::open_at(path)?;
    Ok((!damaged).then_some(conn))
}

fn snapshot(source: &Path, target: &Path) -> Result<()> {
    let db = Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.backup(MAIN_DB, target, NO_PROGRESS)?;
    if is_corrupt(target)? {
        return Err("User database failed integrity check".into());
    }
    Ok(())
}

pub fn backup(path: &Path) -> Result<()> {
    backup_from(path, path)
}

fn backup_from(source: &Path, path: &Path) -> Result<()> {
    let temp = NamedTempFile::new_in(path.parent().ok_or("Missing database directory")?)?;
    snapshot(source, temp.path())?;
    temp.persist(path.with_extension("db.bak"))?;
    Ok(())
}

fn directory(path: &Path) -> io::Result<()> {
    match fs::create_dir(path) {
        Err(e)
            if e.kind() == io::ErrorKind::AlreadyExists && fs::symlink_metadata(path)?.is_dir() =>
        {
            Ok(())
        }
        result => result,
    }
}

// Only the two levels owned by RC (system/filename or playlists/filename).
fn copy_files(source: &Path, target: &Path) -> Result<()> {
    if !source.try_exists()? {
        return Ok(());
    }
    if !fs::symlink_metadata(source)?.is_dir() {
        return Err(format!("Expected a directory at {}", source.display()).into());
    }
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let dest = target.join(entry.file_name());
        for file in fs::read_dir(entry.path())? {
            let file = file?;
            if file.file_type()?.is_file() && file.path().extension().is_none_or(|ext| ext != "tmp")
            {
                fs::create_dir_all(&dest)?;
                fs::copy(file.path(), dest.join(file.file_name()))?;
            }
        }
    }
    Ok(())
}

fn stage_user_data(storage: &StorageLocation, stage: &Path, first: bool) -> Result<()> {
    let db = stage.join(USER_DATA_DB_FILE);
    let legacy = UserDataDb::db_path(&storage.root);
    if first && legacy.try_exists()? {
        if !fs::symlink_metadata(&legacy)?.is_file() {
            return Err("Invalid legacy database file".into());
        }
        for name in ["manuals", "uploads"] {
            copy_files(&storage.rc_dir().join(name), &stage.join(name))?;
        }
        if is_corrupt(&legacy)? {
            fs::copy(&legacy, &db)?;
            let backup = legacy.with_extension("db.bak");
            if backup.try_exists()?
                && fs::symlink_metadata(&backup)?.is_file()
                && let Err(error) = backup_from(&backup, &db)
            {
                tracing::warn!("Could not verify legacy backup: {error}");
            }
            return Ok(());
        }
        snapshot(&legacy, &db)?;
    }
    UserDataDb::open_at(&db)?;
    Ok(())
}

/// The receipt belongs to this host and ROM collection. A later switch to a
/// new location must never resurrect the original, pre-upgrade database.
pub fn prepare(
    storage: &StorageLocation,
    id: &StorageId,
    host_dir: &Path,
    still_selected: impl Fn() -> bool,
) -> Result<PathBuf> {
    if storage.kind == StorageKind::Folder {
        return Ok(UserDataDb::db_path(&storage.root));
    }
    let root = storage.data_root().join(RC_DIR);
    directory(&root)?;
    let parent = root.join("storages");
    directory(&parent)?;
    let dest = parent.join(id.hex());
    let path = dest.join(USER_DATA_DB_FILE);
    let receipt = host_dir.join("user-data-migrated");
    let first = !receipt.try_exists()?;
    if !dest.try_exists()? {
        let staged = Builder::new().prefix(".migrate-").tempdir_in(&parent)?;
        stage_user_data(storage, staged.path(), first)?;
        if !still_selected() {
            return Err("Storage changed during user data migration".into());
        }
        if let Err(e) = fs::rename(staged.path(), &dest)
            && !dest.try_exists()?
        {
            return Err(e.into());
        }
    }
    if !fs::symlink_metadata(&dest)?.is_dir() || !fs::symlink_metadata(&path)?.is_file() {
        return Err(format!("Invalid user data location: {}", dest.display()).into());
    }
    if first && still_selected() {
        fs::create_dir_all(host_dir)?;
        fs::write(receipt, b"1\n")?;
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use tempfile::tempdir;

    fn prepare(storage: &StorageLocation, id: &StorageId, host_dir: &Path) -> Result<PathBuf> {
        super::prepare(storage, id, host_dir, || true)
    }

    #[test]
    fn unavailable_directory_is_an_open_error_without_a_reset_prompt() {
        let tmp = tempdir().unwrap();
        let blocked = tmp.path().join("blocked");
        fs::write(&blocked, b"unavailable").unwrap();
        assert!(open_checked(&blocked.join(USER_DATA_DB_FILE)).is_err());
    }

    #[test]
    fn cancelled_migration_never_publishes_staged_data() {
        let tmp = tempdir().unwrap();
        let roms = device(tmp.path(), StorageKind::Nfs);
        let id = StorageId::from_crc("nfs", 1);
        let host = tmp.path().join("host");
        write(&UserDataDb::db_path(tmp.path()), "source");
        assert!(super::prepare(&roms, &id, &host, || false).is_err());
        assert!(!host.join("user-data-migrated").exists());
        assert!(!roms.rc_dir().join("storages").join(id.hex()).exists());
    }

    fn device(root: &Path, kind: StorageKind) -> StorageLocation {
        fs::create_dir_all(root).unwrap();
        StorageLocation::from_path(root.into(), kind)
    }

    fn value(path: &Path) -> Option<String> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        UserDataDb::get_override(&db, "nes", "game").unwrap()
    }

    fn write(path: &Path, value: &str) {
        let (db, _) = UserDataDb::open_at(path).unwrap();
        UserDataDb::set_override(&db, "nes", "game", value).unwrap();
    }

    #[test]
    fn local_sd_is_private_per_host_and_collection_even_without_marker_directories() {
        let tmp = tempdir().unwrap();
        let root = tmp.path();
        for kind in [StorageKind::Usb, StorageKind::Nvme, StorageKind::Nfs] {
            let roms = device(&root.join(kind.as_str()), kind);
            let id = StorageId::from_filesystem_id(kind.as_str(), kind.as_str());
            let legacy = UserDataDb::db_path(&roms.root);
            write(&legacy, "original");
            let shared = roms.clone().resolve_library(&roms).unwrap();
            for name in ["pi-1", "pi-2"] {
                let host = root.join(name).join(id.as_str());
                let sd = device(&root.join(name).join("sd"), StorageKind::Sd);
                let local = roms.clone().resolve_library(&sd).unwrap();
                assert_ne!(local.library_key(), shared.library_key());
                let private = prepare(&local, &id, &host).unwrap();
                assert_eq!(
                    private,
                    sd.rc_dir()
                        .join("storages")
                        .join(id.hex())
                        .join(USER_DATA_DB_FILE)
                );
                assert_eq!(value(&private).as_deref(), Some("original"));
                write(&private, name);
                let remote = prepare(&shared, &id, &host).unwrap();
                if name == "pi-1" {
                    assert_eq!(value(&remote), None);
                    write(&remote, "shared");
                }
                assert_eq!(value(&remote).as_deref(), Some("shared"));
                assert_eq!(
                    value(&prepare(&local, &id, &host).unwrap()).as_deref(),
                    Some(name)
                );
                assert_eq!(value(&legacy).as_deref(), Some("original"));
            }
        }
    }

    #[test]
    fn sd_modes_share_one_directory_and_standalone_keeps_its_path() {
        let tmp = tempdir().unwrap();
        let sd = device(tmp.path(), StorageKind::Sd);
        let id = StorageId::from_crc("sd", 0x1234);
        let host = tmp.path().join("host");
        let direct = prepare(&sd, &id, &host).unwrap();
        assert!(direct.ends_with("storages/00001234/user_data.db"));
        let local = sd.clone().resolve_library(&sd).unwrap();
        assert_eq!(direct, prepare(&local, &id, &host).unwrap());
        let standalone = device(tmp.path(), StorageKind::Folder);
        assert_eq!(
            prepare(&standalone, &id, &host).unwrap(),
            sd.rc_dir().join(USER_DATA_DB_FILE)
        );
    }

    #[test]
    fn migration_preserves_wal_manuals_and_artwork_and_never_overwrites() {
        let tmp = tempdir().unwrap();
        let roms = device(tmp.path(), StorageKind::Usb);
        let id = StorageId::from_crc("usb", 42);
        let host = tmp.path().join("host");
        let legacy = UserDataDb::db_path(tmp.path());
        let (db, _) = UserDataDb::open_at(&legacy).unwrap();
        db.execute_batch("PRAGMA journal_mode=WAL;").unwrap();
        UserDataDb::set_override(&db, "nes", "game", "wal").unwrap();
        for asset in [
            "manuals/nes/guide.pdf",
            "uploads/playlists/test.webp",
            "media/nes/shared.png",
        ] {
            let path = roms.rc_dir().join(asset);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"asset").unwrap();
        }
        let path = prepare(&roms, &id, &host).unwrap();
        let dir = path.parent().unwrap();
        assert_eq!(value(&path).as_deref(), Some("wal"));
        assert!(!dir.join("media").exists());
        for asset in ["manuals/nes/guide.pdf", "uploads/playlists/test.webp"] {
            assert_eq!(fs::read(dir.join(asset)).unwrap(), b"asset");
            fs::remove_file(dir.join(asset)).unwrap();
            assert!(roms.rc_dir().join(asset).exists());
        }
        write(&path, "changed");
        backup(&path).unwrap();
        assert_eq!(
            value(&path.with_extension("db.bak")).as_deref(),
            Some("changed")
        );
        assert_eq!(
            value(&prepare(&roms, &id, &host).unwrap()).as_deref(),
            Some("changed")
        );
        assert!(!dir.join("manuals/nes/guide.pdf").exists());
    }

    #[test]
    fn damaged_table_preserves_restorable_backup_without_touching_original() {
        let tmp = tempdir().unwrap();
        let roms = device(tmp.path(), StorageKind::Usb);
        let legacy = UserDataDb::db_path(tmp.path());
        write(&legacy, "good");
        backup(&legacy).unwrap();
        let mut bytes = fs::read(&legacy).unwrap();
        let page_size = u16::from_be_bytes([bytes[16], bytes[17]]) as usize;
        bytes[page_size] = 0xff;
        fs::write(&legacy, &bytes).unwrap();
        assert!(!has_invalid_sqlite_header(&legacy));
        let id = StorageId::from_crc("usb", 5);
        let path = prepare(&roms, &id, &tmp.path().join("host")).unwrap();
        assert!(is_corrupt(&path).unwrap());
        assert_eq!(
            value(&path.with_extension("db.bak")).as_deref(),
            Some("good")
        );
        assert_eq!(fs::read(legacy).unwrap(), bytes);
    }

    #[test]
    fn damaged_header_keeps_recovery_available_after_migration() {
        let tmp = tempdir().unwrap();
        let roms = device(tmp.path(), StorageKind::Nvme);
        let id = StorageId::from_crc("nvme", 1234);
        let host = tmp.path().join("host");
        let legacy = UserDataDb::db_path(tmp.path());
        fs::create_dir_all(roms.rc_dir()).unwrap();
        fs::write(&legacy, b"broken database").unwrap();
        write(&legacy.with_extension("db.bak"), "good backup");
        let migrated = prepare(&roms, &id, &host).unwrap();
        assert!(has_invalid_sqlite_header(&migrated));
        assert_eq!(
            value(&migrated.with_extension("db.bak")).as_deref(),
            Some("good backup")
        );
        assert_eq!(fs::read(&legacy).unwrap(), b"broken database");
    }

    #[test]
    fn failed_migration_is_retryable_and_does_not_follow_symlinks() {
        let tmp = tempdir().unwrap();
        let roms = device(tmp.path(), StorageKind::Nvme);
        let id = StorageId::from_crc("nvme", 1234);
        let host = tmp.path().join("host");
        let legacy = UserDataDb::db_path(tmp.path());
        write(&legacy, "healthy");
        let manuals = roms.rc_dir().join("manuals");
        symlink(tmp.path(), &manuals).unwrap();
        assert!(prepare(&roms, &id, &host).is_err());
        assert!(!host.join("user-data-migrated").exists());
        assert!(!roms.rc_dir().join("storages").join(id.hex()).exists());
        fs::remove_file(manuals).unwrap();
        assert_eq!(
            value(&prepare(&roms, &id, &host).unwrap()).as_deref(),
            Some("healthy")
        );
    }
}
