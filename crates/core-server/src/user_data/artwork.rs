use super::playlists;
use image::{ImageFormat, ImageReader, Limits};
use std::{
    fs,
    io::{self, Cursor},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

pub const MAX_BYTES: u64 = 8 * 1024 * 1024;

pub fn location(rc: &Path, id: &str) -> io::Result<PathBuf> {
    playlists::id(id).map_err(|_| io::ErrorKind::InvalidInput)?;
    let mut path = rc.to_path_buf();
    for part in ["uploads", "playlists"] {
        path.push(part);
        if path.is_symlink() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
    }
    path.push(format!("{id}.webp"));
    if path.is_symlink() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(path)
}

pub fn replace(rc: &Path, id: &str, data: Vec<u8>) -> io::Result<()> {
    let path = location(rc, id)?;
    if data.len() as u64 > MAX_BYTES {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut reader = ImageReader::new(Cursor::new(data)).with_guessed_format()?;
    if !matches!(
        reader.format(),
        Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)
    ) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().map_err(|_| io::ErrorKind::InvalidData)?;
    let folder = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(folder)?;
    let mut tmp = NamedTempFile::new_in(folder)?;
    image
        .thumbnail(768, 768)
        .write_to(tmp.as_file_mut(), ImageFormat::WebP)
        .map_err(io::Error::other)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::DynamicImage;
    use uuid::Uuid;
    #[test]
    fn bounded_replacement_is_atomic() {
        let dir = tempfile::tempdir().unwrap();
        let id = Uuid::now_v7().to_string();
        let mut data = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(480, 960)
            .write_to(&mut data, ImageFormat::Png)
            .unwrap();
        replace(dir.path(), &id, data.into_inner()).unwrap();
        let path = location(dir.path(), &id).unwrap();
        let saved = fs::read(&path).unwrap();
        assert_eq!(image::image_dimensions(&path).unwrap(), (384, 768));
        assert!(replace(dir.path(), &id, b"not a picture".to_vec()).is_err());
        assert_eq!(fs::read(path).unwrap(), saved);
        assert!(location(dir.path(), "../test").is_err());
    }
}
