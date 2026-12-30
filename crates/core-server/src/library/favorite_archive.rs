//! Only RePlayOS markers are portable. Never follow symlinks or extract arbitrary ZIP members.
use crate::storage::StorageLocation;
use replay_control_core::favorites::{
    FavoriteImportSummary as Summary, MAX_FAVORITE_MARKER_CONTENT_BYTES,
};
use std::{
    collections::HashSet,
    fs,
    io::{self, Cursor, Read, Write},
    path::Path,
};
use tempfile::NamedTempFile;
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

pub const MAX_COUNT: usize = 10_000;
const MAX_TOTAL: usize = 16 * 1024 * 1024;
const MAX_MARKER: u64 = MAX_FAVORITE_MARKER_CONTENT_BYTES as u64;
pub const MAX_ZIP: u64 = 12 * 1024 * 1024;

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

fn safe(path: &str) -> bool {
    path.len() <= 1024
        && path.as_bytes().get(1) != Some(&b':')
        && path.split('/').count() <= 20
        && path.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && !part.contains('\\')
                && !part.chars().any(char::is_control)
        })
}

fn marker(path: &str, bytes: &[u8]) -> io::Result<String> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| invalid())?
        .trim_end_matches(['\n', '\r']);
    let rom = text.strip_prefix('/').unwrap_or(text);
    let relative = rom.strip_prefix("roms/").ok_or_else(invalid)?;
    let (system, file) = relative.split_once('/').ok_or_else(invalid)?;
    let expected = format!(
        "{system}@{}.fav",
        file.rsplit('/').next().ok_or_else(invalid)?
    );
    if !safe(path) || !safe(rom) || path.rsplit('/').next() != Some(&expected) {
        return Err(invalid());
    }
    Ok(rom.to_owned())
}

fn visit_markers(
    storage: &StorageLocation,
    mut visit: impl FnMut(&Path, &str) -> io::Result<()>,
) -> io::Result<()> {
    let root = storage.favorites_dir();
    if root.is_symlink() {
        return Err(invalid());
    }
    let mut dirs = Vec::new();
    if root.try_exists()? {
        dirs.push(root.clone());
    }
    while let Some(dir) = dirs.pop() {
        for item in fs::read_dir(dir)? {
            let item = item?;
            let path = item.path();
            let rel = path
                .strip_prefix(&root)
                .map_err(|_| invalid())?
                .to_str()
                .ok_or_else(invalid)?;
            let kind = item.file_type()?;
            if kind.is_symlink() {
                return Err(invalid());
            }
            if kind.is_dir() {
                if item.file_name().to_string_lossy().starts_with(['.', '_']) {
                    continue;
                }
                if !safe(rel) {
                    return Err(invalid());
                }
                dirs.push(path);
            } else if kind.is_file() && rel.ends_with(".fav") {
                visit(&path, rel)?;
            }
        }
    }
    Ok(())
}

pub fn export(storage: &StorageLocation) -> io::Result<Vec<u8>> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let mut total = 0;
    let mut count = 0;
    visit_markers(storage, |path, rel| {
        let mut data = Vec::new();
        fs::File::open(path)?
            .take(MAX_MARKER + 1)
            .read_to_end(&mut data)?;
        total += data.len();
        count += 1;
        if data.len() as u64 > MAX_MARKER || total > MAX_TOTAL || count > MAX_COUNT {
            return Err(invalid());
        }
        marker(rel, &data)?;
        zip.start_file(rel, SimpleFileOptions::default())?;
        zip.write_all(&data)?;
        Ok(())
    })?;
    let bytes = zip.finish()?.into_inner();
    if bytes.len() as u64 > MAX_ZIP {
        return Err(invalid());
    }
    Ok(bytes)
}

fn missing(summary: &mut Summary, name: &str) {
    summary.missing += 1;
    if summary.missing_games.len() < 10 {
        summary.missing_games.push(name.to_owned());
    }
}

/// Loose markers identify games by name. Only the local index supplies paths.
pub fn import_markers(
    storage: &StorageLocation,
    markers: Vec<(String, Option<String>)>,
    invalid_count: usize,
    commit: bool,
) -> io::Result<Summary> {
    let mut seen = HashSet::new();
    visit_markers(storage, |path, _| {
        seen.insert(path.file_name().ok_or_else(invalid)?.to_owned());
        Ok(())
    })?;
    let mut summary = Summary {
        invalid: invalid_count,
        ..Summary::default()
    };
    let mut files = Vec::new();
    for (name, path) in markers {
        if !seen.insert(name.clone().into()) {
            summary.duplicate += 1;
        } else if let Some(path) = path
            && let Ok(rom) = marker(&name, path.as_bytes())
            && storage.root.join(rom).is_file()
        {
            files.push((name, path.into_bytes()));
        } else {
            missing(&mut summary, &name);
        }
    }
    finish(storage, files, summary, commit)
}

fn check_dirs(root: &Path, relative: &str, create: bool) -> io::Result<()> {
    let mut current = root.to_path_buf();
    for part in relative
        .split('/')
        .collect::<Vec<_>>()
        .split_last()
        .ok_or_else(invalid)?
        .1
    {
        current.push(part);
        if current.is_symlink() {
            return Err(invalid());
        }
        if !current.try_exists()? && create {
            fs::create_dir(&current)?;
        }
    }
    Ok(())
}

pub fn import(storage: &StorageLocation, data: Vec<u8>, commit: bool) -> io::Result<Summary> {
    if data.len() as u64 > MAX_ZIP {
        return Err(invalid());
    }
    let mut zip = ZipArchive::new(Cursor::new(data))?;
    if zip.len() > MAX_COUNT {
        return Err(invalid());
    }
    let root = storage.favorites_dir();
    if root.is_symlink() {
        return Err(invalid());
    }
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    let mut summary = Summary::default();
    let mut total = 0;
    for index in 0..zip.len() {
        let mut file = zip.by_index(index)?;
        let name = file.name()?.into_owned();
        if !file.is_file()
            || file.is_symlink()
            || file.size() > MAX_MARKER
            || !seen.insert(name.clone())
        {
            return Err(invalid());
        }
        let mut bytes = Vec::new();
        file.by_ref().take(MAX_MARKER + 1).read_to_end(&mut bytes)?;
        total += bytes.len();
        if bytes.len() as u64 > MAX_MARKER || total > MAX_TOTAL {
            return Err(invalid());
        }
        let rom = marker(&name, &bytes)?;
        check_dirs(&root, &name, false)?;
        let target = root.join(&name);
        if target.is_symlink() {
            summary.conflict += 1;
        } else if target.try_exists()? {
            let metadata = target.metadata()?;
            if metadata.is_file()
                && metadata.len() == bytes.len() as u64
                && fs::read(target)? == bytes
            {
                summary.duplicate += 1;
            } else {
                summary.conflict += 1;
            }
        } else if !storage.root.join(rom).is_file() {
            missing(&mut summary, &name);
        } else {
            files.push((name, bytes));
        }
    }
    finish(storage, files, summary, commit)
}

fn finish(
    storage: &StorageLocation,
    files: Vec<(String, Vec<u8>)>,
    mut summary: Summary,
    commit: bool,
) -> io::Result<Summary> {
    let root = storage.favorites_dir();
    summary.ready = files.len();
    if commit && !files.is_empty() {
        storage
            .prepare_marker_dir(&root)
            .map_err(io::Error::other)?;
        for (name, bytes) in files {
            check_dirs(&root, &name, true)?;
            let path = root.join(name);
            let mut temp = NamedTempFile::new_in(path.parent().ok_or_else(invalid)?)?;
            temp.write_all(&bytes)?;
            temp.persist_noclobber(path)?;
        }
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::favorites::{add_favorite, list_favorites};
    use crate::storage::StorageKind;

    #[test]
    fn roundtrip_across_layouts_without_overwrite() {
        for (base, favs) in [("library", "favorites"), ("roms", "_favorites")] {
            let root = tempfile::tempdir().unwrap();
            let storage = StorageLocation::from_path(root.path().into(), StorageKind::Usb);
            let markers = root.path().join(base).join(favs);
            fs::create_dir_all(markers.join("Family/Top")).unwrap();
            fs::create_dir_all(root.path().join(base).join(if base == "library" {
                "recent"
            } else {
                "_recent"
            }))
            .unwrap();
            let storage = storage.clone().resolve_library(&storage).unwrap();
            let file = markers.join("Family/Top/nes@Test.nes.fav");
            fs::write(&file, "/roms/nes/Test.nes").unwrap();
            fs::write(markers.join("other.zip"), "not a marker").unwrap();
            let data = export(&storage).unwrap();
            assert_eq!(ZipArchive::new(Cursor::new(&data)).unwrap().len(), 1);
            fs::remove_file(&file).unwrap();
            assert_eq!(import(&storage, data.clone(), true).unwrap().missing, 1);
            fs::create_dir_all(storage.roms_dir().join("nes")).unwrap();
            fs::write(storage.roms_dir().join("nes/Test.nes"), []).unwrap();
            assert_eq!(import(&storage, data.clone(), false).unwrap().ready, 1);
            assert!(!file.exists());
            assert_eq!(import(&storage, data.clone(), true).unwrap().ready, 1);
            assert_eq!(import(&storage, data.clone(), true).unwrap().duplicate, 1);
            fs::write(&file, "roms/nes/other/Test.nes").unwrap();
            assert_eq!(import(&storage, data, true).unwrap().conflict, 1);
            assert_eq!(
                fs::read_to_string(&file).unwrap(),
                "roms/nes/other/Test.nes"
            );
        }
    }

    #[tokio::test]
    async fn visible_linux_names_roundtrip_and_invalid_markers_fail_export() {
        let dir = tempfile::tempdir().unwrap();
        let storage = StorageLocation::from_path(dir.path().into(), StorageKind::Sd);
        let system = "sega_smd";
        let rom = "roms/sega_smd/Game: Title.md";
        fs::create_dir_all(storage.roms_dir().join(system)).unwrap();
        fs::write(dir.path().join(rom), []).unwrap();
        let fav = add_favorite(&storage, system, rom, false).await.unwrap();
        let root = storage.favorites_dir();
        let folder = root.join("Kids: Arcade");
        fs::create_dir(&folder).unwrap();
        let path = folder.join(&fav.marker_filename);
        fs::rename(root.join(&fav.marker_filename), &path).unwrap();
        assert_eq!(list_favorites(&storage).await.unwrap().len(), 1);
        let zip = export(&storage).unwrap();
        fs::remove_file(&path).unwrap();
        assert_eq!(import(&storage, zip, true).unwrap().ready, 1);
        assert_eq!(fs::read_to_string(&path).unwrap(), rom);
        fs::write(&path, "unexpected").unwrap();
        assert!(export(&storage).is_err());
    }

    #[test]
    fn rejects_unsafe_or_unrelated_entries() {
        for path in [
            "C:/nes@Test.nes.fav",
            "../nes@Test.nes.fav",
            "/nes@Test.nes.fav",
            "Folder\\nes@Test.nes.fav",
            "nes@Other.nes.fav",
            "nes@Test.nes",
        ] {
            assert!(marker(path, b"roms/nes/Test.nes").is_err());
        }
        assert!(marker("nes@Test.nes.fav", b"roms/nes/../Test.nes").is_err());
    }
}
