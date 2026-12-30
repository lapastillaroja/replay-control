//! Catalog artwork is keyed by URL so variants share downloads and a new URL
//! never overwrites an image that is still being served.
use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::path::Path;
use std::time::Duration;

use image::{ImageFormat, ImageReader, Limits};
use replay_control_core::{
    error::{Error, Result},
    resource_kind,
};
use ring::digest::{SHA256, digest};
use tokio::sync::Semaphore;

use super::{ThumbnailKind, ThumbnailSource, is_real_image_file, system_media_dir};
use crate::enrichment::{EnrichmentResult, format_box_art_url};
use crate::http;
use crate::library_db::{BoxArtGenreRating, LibraryGameResource, ThumbnailDownloadJob};

static DECODERS: Semaphore = Semaphore::const_new(2);
const PREFIX: &str = "rc-community-";
const MAX_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct CommunityImage {
    url: String,
    stem: String,
}

impl CommunityImage {
    pub(crate) fn new(url: String) -> Self {
        let hash = digest(&SHA256, url.as_bytes());
        let stem = format!(
            "{PREFIX}{:032x}",
            u128::from_be_bytes(hash.as_ref()[..16].try_into().unwrap())
        );
        Self { url, stem }
    }

    pub fn url(&self) -> &str {
        &self.url
    }
    pub fn stem(&self) -> &str {
        &self.stem
    }

    pub fn relative_path(&self, kind: ThumbnailKind) -> String {
        format!("{}/{}.png", kind.media_dir(), self.stem)
    }

    pub(super) async fn download(&self) -> Result<Vec<u8>> {
        if !self.url.starts_with("https://") {
            return Err(Error::Other("Community artwork requires HTTPS".into()));
        }
        http::assert_safe_download_url(&self.url).await?;
        download_image(http::ssrf_guarded_client(), &self.url).await
    }
}

async fn download_image(client: &reqwest::Client, url: &str) -> Result<Vec<u8>> {
    let tmp = tempfile::NamedTempFile::new().map_err(|e| Error::Other(e.to_string()))?;
    http::download_to_file_with(
        client,
        url,
        tmp.path(),
        Duration::from_secs(20),
        MAX_BYTES,
        |_, _| {},
    )
    .await?;
    let permit = DECODERS
        .acquire()
        .await
        .map_err(|e| Error::Other(e.to_string()))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let data = std::fs::read(tmp.path()).map_err(|e| Error::io(tmp.path(), e))?;
        normalize(&data).map_err(|e| Error::Other(format!("Invalid community artwork: {e}")))
    })
    .await
    .map_err(|e| Error::Other(e.to_string()))?
}

pub(super) fn is_community_stem(stem: &str) -> bool {
    stem.strip_prefix(PREFIX)
        .is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn normalize(data: &[u8]) -> image::ImageResult<Vec<u8>> {
    let mut reader = ImageReader::new(Cursor::new(data)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode()?;
    let mut buf = Cursor::new(Vec::new());
    let image = if image.width().max(image.height()) > 1280 {
        image.thumbnail(1280, 1280)
    } else {
        image
    };
    image.write_to(&mut buf, ImageFormat::Png)?;
    Ok(buf.into_inner())
}

pub(crate) fn image_kind(source: &str, resource_type: &str) -> Option<ThumbnailKind> {
    if source != resource_kind::COMMUNITY_SOURCE {
        return None;
    }
    match resource_type {
        resource_kind::BOXART => Some(ThumbnailKind::Boxart),
        resource_kind::TITLE_IMAGE => Some(ThumbnailKind::Title),
        resource_kind::SCREENSHOT => Some(ThumbnailKind::Snap),
        _ => None,
    }
}

pub fn image_for(row: &LibraryGameResource) -> Option<(ThumbnailKind, CommunityImage)> {
    let kind = image_kind(&row.source, &row.resource_type)?;
    Some((kind, CommunityImage::new(row.url.clone())))
}

/// Keep the first match per ROM and image kind (own game before parent).
/// Filter before writing library resources so detail reads see the same choice.
pub fn plan(
    root: &Path,
    system: &str,
    result: &mut EnrichmentResult,
    jobs: &mut Vec<ThumbnailDownloadJob>,
) {
    let base = system_media_dir(root, system);
    let mut selected: HashMap<ThumbnailKind, HashSet<String>> = HashMap::new();
    let mut cached = HashMap::new();
    let mut pending = Vec::new();
    result.resource_rows.retain(|row| {
        let Some((kind, image)) = image_for(row) else {
            return true;
        };
        if !selected
            .entry(kind)
            .or_default()
            .insert(row.rom_filename.clone())
        {
            return false;
        }
        let relative = image.relative_path(kind);
        if is_real_image_file(&base.join(&relative)) {
            if kind == ThumbnailKind::Boxart {
                cached.insert(
                    row.rom_filename.clone(),
                    format_box_art_url(system, &relative),
                );
            }
        } else {
            pending.push(ThumbnailDownloadJob {
                system: system.to_owned(),
                rom_filename: row.rom_filename.clone(),
                kind,
                source: ThumbnailSource::Community(image),
            });
        }
        true
    });
    if selected.is_empty() {
        return;
    }
    jobs.retain(|job| {
        !selected
            .get(&job.kind)
            .is_some_and(|roms| roms.contains(&job.rom_filename))
    });
    jobs.extend(pending);
    for entry in &mut result.enrichments {
        if let Some(url) = cached.remove(&entry.rom_filename) {
            entry.box_art_url = Some(url);
        }
    }
    result.enrichments.extend(
        cached
            .into_iter()
            .map(|(rom_filename, url)| BoxArtGenreRating {
                rom_filename,
                box_art_url: Some(url),
                ..Default::default()
            }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog_pool::CatalogGameResourceRow;
    use crate::enrichment::{EnrichSystemInput, build_image_index, enrich_system};
    use crate::library_db::{GameEntry, LibraryDb};
    use crate::thumbnail_manifest::{ManifestMatch, save_thumbnail};
    use crate::thumbnails::find_orphaned_thumbnails;
    use image::DynamicImage;
    use replay_control_core::playlist::GameKey;
    use tempfile::tempdir;

    const SYSTEM: &str = "native_games";
    const ROM: &str = "Samurai Gunn.zgm";

    fn resource(kind: &str, name: &str) -> CatalogGameResourceRow {
        CatalogGameResourceRow {
            source: "community".into(),
            resource_type: kind.into(),
            url: format!("https://example.org/{name}"),
            resource_id: name.into(),
            title: "Samurai GUNN".into(),
            languages: String::new(),
            mime_type: "image/*".into(),
        }
    }

    #[tokio::test]
    async fn community_artwork_survives_rebuild_and_respects_user_selection() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let mut db = LibraryDb::open(root).unwrap();
        let entry = GameEntry {
            system: SYSTEM.into(),
            rom_filename: ROM.into(),
            rom_path: format!("/roms/{SYSTEM}/{ROM}"),
            normalized_title: "samuraigunn".into(),
            ..Default::default()
        };
        let catalog = HashMap::from([
            (
                "samuraigunn".into(),
                vec![
                    resource("boxart", "cover.jpg"),
                    resource("snap", "z.png"),
                    resource("snap", "a.png"),
                    resource("title", "title.png"),
                ],
            ),
            ("absent".into(), vec![resource("boxart", "absent.jpg")]),
        ]);
        let scan = |db: &rusqlite::Connection| {
            let mut result = enrich_system(EnrichSystemInput {
                conn: db,
                system: SYSTEM,
                index: &build_image_index(SYSTEM, root, vec![]),
                arcade_lookup: &Default::default(),
                launchbox_rows: &Default::default(),
                alt_to_primary: &Default::default(),
                provider_resources: &Default::default(),
                catalog_resources: &catalog,
                catalog_detail_metadata: &Default::default(),
            });
            let mut jobs = vec![ThumbnailDownloadJob {
                system: SYSTEM.into(),
                rom_filename: ROM.into(),
                kind: ThumbnailKind::Boxart,
                source: ThumbnailSource::Libretro(ManifestMatch {
                    filename: "lower".into(),
                    repo_url_name: "repo".into(),
                    branch: "master".into(),
                    is_symlink: false,
                }),
            }];
            plan(root, SYSTEM, &mut result, &mut jobs);
            (result, jobs)
        };
        LibraryDb::save_system_entries(&mut db, SYSTEM, std::slice::from_ref(&entry), None)
            .unwrap();
        let (result, jobs) = scan(&db);
        assert_eq!(jobs.len(), 3);
        assert_eq!(result.resource_rows.len(), 3);
        assert!(
            result
                .resource_rows
                .iter()
                .any(|r| r.url.ends_with("/z.png"))
        );
        LibraryDb::replace_detail_metadata_and_resources_for_system(
            &mut db,
            SYSTEM,
            &[],
            &result.resource_rows,
        )
        .unwrap();
        LibraryDb::reconcile_thumbnail_jobs(&mut db, SYSTEM, jobs).unwrap();
        drop(db);
        let mut db = LibraryDb::open(root).unwrap();
        let pending = LibraryDb::load_pending_thumbnail_jobs(&db, 10).unwrap();
        assert_eq!(pending.len(), 3);
        let mut jpeg = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(300, 450)
            .write_to(&mut jpeg, ImageFormat::Jpeg)
            .unwrap();
        let mut paths = Vec::new();
        for job in pending {
            let ThumbnailSource::Community(image) = job.source else {
                panic!("Unexpected Libretro job")
            };
            let png = normalize(jpeg.get_ref()).unwrap();
            let path = save_thumbnail(root, SYSTEM, job.kind, image.stem(), png)
                .await
                .unwrap();
            assert_eq!(image::image_dimensions(&path).unwrap(), (300, 450));
            let url = format_box_art_url(SYSTEM, &image.relative_path(job.kind));
            LibraryDb::complete_thumbnail_jobs_for_key(
                &mut db,
                SYSTEM,
                job.kind,
                image.stem(),
                &url,
            )
            .unwrap();
            paths.push(path);
        }
        let cover = LibraryDb::load_single_entry(&db, SYSTEM, ROM)
            .unwrap()
            .unwrap()
            .box_art_url
            .unwrap();
        assert!(cover.starts_with("/media/native_games/boxart/rc-community-"));
        assert!(find_orphaned_thumbnails(root, &db).unwrap().is_empty());
        let mut fresh = LibraryDb::open_at(&root.join("rebuilt.db")).unwrap();
        LibraryDb::save_system_entries(&mut fresh, SYSTEM, &[entry], None).unwrap();
        let (result, jobs) = scan(&fresh);
        assert!(jobs.is_empty());
        assert_eq!(result.enrichments[0].box_art_url.as_ref(), Some(&cover));
        LibraryDb::update_box_art_genre_rating(&mut fresh, SYSTEM, &result.enrichments).unwrap();
        let key = GameKey {
            system: SYSTEM.into(),
            filename: ROM.into(),
        };
        LibraryDb::replace_active_covers(&mut fresh, &[(key, "boxart/custom.png".into())]).unwrap();
        assert!(
            LibraryDb::load_single_entry(&fresh, SYSTEM, ROM)
                .unwrap()
                .unwrap()
                .box_art_url
                .unwrap()
                .ends_with("/custom.png")
        );
        LibraryDb::replace_active_covers(&mut fresh, &[]).unwrap();
        assert_eq!(
            LibraryDb::load_single_entry(&fresh, SYSTEM, ROM)
                .unwrap()
                .unwrap()
                .box_art_url,
            Some(cover)
        );
        std::fs::remove_file(&paths[0]).unwrap();
        let (_, jobs) = scan(&fresh);
        assert_eq!(jobs.len(), 1);
        let old = jobs[0].source.filename().to_owned();
        let mut new = jobs.clone();
        new[0].source = ThumbnailSource::community("https://example.org/new.jpg".into());
        LibraryDb::reconcile_thumbnail_jobs(&mut fresh, SYSTEM, jobs).unwrap();
        LibraryDb::reconcile_thumbnail_jobs(&mut fresh, SYSTEM, new).unwrap();
        assert_eq!(
            LibraryDb::complete_thumbnail_jobs_for_key(
                &mut fresh,
                SYSTEM,
                ThumbnailKind::Boxart,
                &old,
                "/stale"
            )
            .unwrap(),
            0
        );
        assert_eq!(
            LibraryDb::load_pending_thumbnail_jobs(&fresh, 10)
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn http_download_decodes_jpeg_and_rejects_oversized_body() {
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };

        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/cover", server.local_addr().unwrap());
        let task = tokio::spawn(async move {
            let mut data = Cursor::new(Vec::new());
            DynamicImage::new_rgb8(180, 240)
                .write_to(&mut data, ImageFormat::Jpeg)
                .unwrap();
            let bytes = data.into_inner();
            for size in [bytes.len() as u64, MAX_BYTES + 1] {
                let (mut stream, _) = server.accept().await.unwrap();
                let mut request = [0u8; 2048];
                assert!(stream.read(&mut request).await.unwrap() > 0);
                stream
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n"
                        )
                        .as_bytes(),
                    )
                    .await
                    .unwrap();
                if size <= MAX_BYTES {
                    stream.write_all(&bytes).await.unwrap();
                }
            }
        });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let bytes = download_image(&client, &url).await.unwrap();
        assert_eq!(image::guess_format(&bytes).unwrap(), ImageFormat::Png);
        assert!(
            download_image(&client, &url)
                .await
                .unwrap_err()
                .to_string()
                .contains("size limit")
        );
        task.await.unwrap();
    }

    #[tokio::test]
    async fn rejects_unsafe_sources_and_invalid_images() {
        for url in [
            "file:///tmp/image",
            "http://example.org/image",
            "https://127.0.0.1/image",
        ] {
            assert!(CommunityImage::new(url.into()).download().await.is_err());
        }
        assert!(normalize(&[0u8; 512]).is_err());
        let mut buf = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(1, 4097)
            .write_to(&mut buf, ImageFormat::Png)
            .unwrap();
        assert!(normalize(buf.get_ref()).is_err());
    }
}
