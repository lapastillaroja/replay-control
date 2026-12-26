//! LaunchBox metadata XML parser and importer.
//!
//! Streams the ~460 MB XML file (`launchbox-metadata.xml`) and extracts game
//! metadata, matching entries to ROMs on disk via normalized title comparison.

use crate::http::{download_to_file_with, shared_client};
use crate::library_db::LAUNCHBOX_XML;
use reqwest::header::{CONTENT_LENGTH, ETAG};
use std::collections::HashMap;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::time::Duration;

use quick_xml::Reader;
use quick_xml::XmlVersion;
use quick_xml::events::{BytesRef, Event};

use crate::library_db::DatePrecision;
use replay_control_core::error::{Error, Result};
use replay_control_core::systems::launchbox_platform_map;

/// Build the LaunchBox platform → system folder mapping from the centralized
/// system definitions in `systems.rs`. Adding a new system with
/// `launchbox_platforms` automatically enables LaunchBox import for it.
pub(crate) fn platform_map() -> HashMap<&'static str, Vec<&'static str>> {
    launchbox_platform_map()
}

/// Parsed game entry from LaunchBox XML.
pub(crate) struct LbGame {
    pub(crate) name: String,
    pub(crate) database_id: String,
    pub(crate) overview: String,
    pub(crate) rating: Option<f64>,
    pub(crate) rating_count: Option<u32>,
    pub(crate) publisher: String,
    pub(crate) developer: String,
    pub(crate) genre: String,
    pub(crate) max_players: Option<u8>,
    pub(crate) release_date: Option<String>,
    pub(crate) release_precision: Option<DatePrecision>,
    pub(crate) cooperative: bool,
    pub(crate) video_url: String,
}

/// Parse a LaunchBox `ReleaseDate` ISO 8601 datetime string.
///
/// LaunchBox stores dates like `1991-08-23T00:00:00-05:00`. We extract the
/// `YYYY-MM-DD` prefix. If the date is `YYYY-01-01`, we treat it as year-only
/// (year-only approximations are commonly stored this way). Otherwise we emit
/// day-precision.
fn parse_launchbox_release_date(text: &str) -> Option<(String, DatePrecision)> {
    let date_portion = text.get(..10).unwrap_or(text);
    if date_portion.len() < 10 || date_portion.as_bytes().get(4) != Some(&b'-') {
        // Fall back to year-only if format isn't recognizable.
        return text.get(..4).and_then(|y| {
            y.parse::<u16>()
                .ok()
                .map(|_| (y.to_string(), DatePrecision::Year))
        });
    }
    // Validate the shape YYYY-MM-DD.
    let bytes = date_portion.as_bytes();
    if bytes[7] != b'-' || !bytes[..4].iter().all(|b| b.is_ascii_digit()) {
        return text
            .get(..4)
            .and_then(|y| y.parse::<u16>().ok())
            .map(|y| (format!("{y:04}"), DatePrecision::Year));
    }
    // `-01-01` heuristic: likely a year-only approximation.
    if &date_portion[5..] == "01-01" {
        return Some((date_portion[..4].to_string(), DatePrecision::Year));
    }
    Some((date_portion.to_string(), DatePrecision::Day))
}

/// Normalize a game title for fuzzy matching against LaunchBox metadata.
/// Re-export of the canonical implementation in `replay_control_core::title_utils`,
/// kept under this name for back-compat with the existing import-side callers.
pub use replay_control_core::title_utils::normalize_title_for_metadata as normalize_title;

/// Stream-parse the LaunchBox XML, calling `on_game` for each game entry
/// whose platform maps to one of our systems.
///
/// When a platform maps to multiple system folders, `on_game` is called once
/// per folder so the caller can match against all of them.
/// Result of a single-pass XML parse: game metadata + alternate names + DatabaseID→Name map.
pub struct ParseResult {
    /// Alternate names grouped by DatabaseID.
    pub alternate_names: Vec<LbAlternateName>,
    /// DatabaseID → primary game name mapping (for including primary name in alias groups).
    pub game_names: HashMap<String, String>,
}

/// Resolve a quick-xml general entity reference (e.g. `&amp;`, `&#x27;`) to its
/// decoded text.
///
/// quick-xml 0.40 reports entity references inside character data as standalone
/// `Event::GeneralRef` events; a parser that only handles `Event::Text` drops
/// the entity entirely (and, with `trim_text`, its bordering spaces). The five
/// predefined named entities are the only named refs LaunchBox metadata uses,
/// so a static-string match avoids an allocation on the common path.
fn resolve_general_ref(e: &BytesRef) -> String {
    // Numeric character references (&#NN; / &#xNN;).
    if let Ok(Some(ch)) = e.resolve_char_ref() {
        return ch.to_string();
    }
    match e.as_ref() {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        _ => "",
    }
    .to_string()
}

pub(crate) fn parse_xml<R: BufRead>(
    reader: R,
    platforms: &HashMap<&str, Vec<&str>>,
    mut on_game: impl FnMut(&LbGame, &str),
) -> Result<ParseResult> {
    let mut xml = Reader::from_reader(reader);
    // No `trim_text`: quick-xml splits character data at entity references, and
    // trimming each chunk would drop the spaces bordering an entity (see
    // `resolve_general_ref`). LaunchBox element content is tight, so field
    // values stay clean; numeric fields trim defensively before parsing.

    let mut buf = Vec::with_capacity(4096);

    // State tracking for which element type we're inside.
    #[derive(PartialEq)]
    enum Context {
        None,
        Game,
        AlternateName,
    }
    let mut ctx = Context::None;
    let mut current_tag = String::new();

    // Game fields.
    let mut name = String::new();
    let mut database_id = String::new();
    let mut platform = String::new();
    let mut overview = String::new();
    let mut rating: Option<f64> = None;
    let mut rating_count: Option<u32> = None;
    let mut publisher = String::new();
    let mut developer = String::new();
    let mut genre = String::new();
    let mut max_players: Option<u8> = None;
    let mut release_date: Option<String> = None;
    let mut release_precision: Option<DatePrecision> = None;
    let mut cooperative = false;
    let mut video_url = String::new();

    // AlternateName fields.
    let mut alt_name = String::new();
    let mut alt_db_id = String::new();
    let mut alt_region = String::new();

    // Collected results.
    let mut alternate_names = Vec::new();
    let mut game_names = HashMap::new();

    loop {
        match xml.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let qname = e.name();
                let tag = qname.as_ref();
                match tag {
                    "Game" => {
                        ctx = Context::Game;
                        name.clear();
                        database_id.clear();
                        platform.clear();
                        overview.clear();
                        rating = None;
                        rating_count = None;
                        publisher.clear();
                        developer.clear();
                        genre.clear();
                        max_players = None;
                        release_date = None;
                        release_precision = None;
                        cooperative = false;
                        video_url.clear();
                    }
                    "GameAlternateName" => {
                        ctx = Context::AlternateName;
                        alt_name.clear();
                        alt_db_id.clear();
                        alt_region.clear();
                    }
                    _ => {
                        if ctx != Context::None {
                            current_tag = tag.to_string();
                        }
                    }
                }
            }
            Ok(Event::Text(ref e)) => {
                let text = e.xml_content(XmlVersion::Implicit1_0);
                match ctx {
                    Context::Game => match current_tag.as_str() {
                        "Name" => name.push_str(&text),
                        "DatabaseID" => database_id.push_str(&text),
                        "Platform" => platform.push_str(&text),
                        "Overview" => overview.push_str(&text),
                        "CommunityRating" => {
                            rating = text.trim().parse::<f64>().ok();
                        }
                        "CommunityRatingCount" => {
                            rating_count = text.trim().parse::<u32>().ok();
                        }
                        "Publisher" => publisher.push_str(&text),
                        "Developer" => developer.push_str(&text),
                        "Genres" => genre.push_str(&text),
                        "MaxPlayers" => {
                            if let Ok(n) = text.trim().parse::<u8>()
                                && (1..=8).contains(&n)
                            {
                                max_players = Some(n);
                            }
                        }
                        "ReleaseDate" if text.len() >= 4 => {
                            if let Some((date, precision)) = parse_launchbox_release_date(&text) {
                                release_date = Some(date);
                                release_precision = Some(precision);
                            }
                        }
                        "Cooperative" => {
                            cooperative = text.trim().eq_ignore_ascii_case("true");
                        }
                        "VideoURL" => video_url.push_str(&text),
                        _ => {}
                    },
                    Context::AlternateName => match current_tag.as_str() {
                        "AlternateName" => alt_name.push_str(&text),
                        "DatabaseID" => alt_db_id.push_str(&text),
                        "Region" => alt_region.push_str(&text),
                        _ => {}
                    },
                    Context::None => {}
                }
            }
            // Entity references (`&amp;`, `&#x27;`, ...) arrive as their own event;
            // append the decoded text to the same field the surrounding text goes
            // to. Only the free-text fields can contain entities.
            Ok(Event::GeneralRef(ref e)) => {
                let text = resolve_general_ref(e);
                match ctx {
                    Context::Game => match current_tag.as_str() {
                        "Name" => name.push_str(&text),
                        "Platform" => platform.push_str(&text),
                        "Overview" => overview.push_str(&text),
                        "Publisher" => publisher.push_str(&text),
                        "Developer" => developer.push_str(&text),
                        "Genres" => genre.push_str(&text),
                        "VideoURL" => video_url.push_str(&text),
                        _ => {}
                    },
                    Context::AlternateName => match current_tag.as_str() {
                        "AlternateName" => alt_name.push_str(&text),
                        "Region" => alt_region.push_str(&text),
                        _ => {}
                    },
                    Context::None => {}
                }
            }
            Ok(Event::End(ref e)) => {
                let qname = e.name();
                let tag = qname.as_ref();
                match tag {
                    "Game" if ctx == Context::Game => {
                        ctx = Context::None;
                        // Collect DatabaseID → Name mapping for all games.
                        if !name.is_empty() && !database_id.is_empty() {
                            game_names.insert(database_id.clone(), name.clone());
                        }
                        // Callback for games matching our platforms.
                        if let Some(system_folders) = platforms.get(platform.as_str()) {
                            let game = LbGame {
                                name: std::mem::take(&mut name),
                                database_id: database_id.clone(),
                                overview: std::mem::take(&mut overview),
                                rating,
                                rating_count,
                                publisher: std::mem::take(&mut publisher),
                                developer: std::mem::take(&mut developer),
                                genre: std::mem::take(&mut genre),
                                max_players,
                                release_date: release_date.take(),
                                release_precision: release_precision.take(),
                                cooperative,
                                video_url: std::mem::take(&mut video_url),
                            };
                            for folder in system_folders {
                                on_game(&game, folder);
                            }
                        }
                    }
                    "GameAlternateName" if ctx == Context::AlternateName => {
                        ctx = Context::None;
                        if !alt_name.is_empty() && !alt_db_id.is_empty() {
                            alternate_names.push(LbAlternateName {
                                database_id: std::mem::take(&mut alt_db_id),
                                alternate_name: std::mem::take(&mut alt_name),
                                region: std::mem::take(&mut alt_region),
                            });
                        }
                    }
                    _ => {}
                }
                current_tag.clear();
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                tracing::warn!("XML parse error at position {}: {e}", xml.error_position());
            }
            _ => {}
        }
        buf.clear();
    }

    tracing::info!(
        "LaunchBox alternate names: {} entries parsed, {} game names collected",
        alternate_names.len(),
        game_names.len()
    );

    Ok(ParseResult {
        alternate_names,
        game_names,
    })
}

/// A parsed alternate name entry from LaunchBox XML.
pub struct LbAlternateName {
    pub database_id: String,
    pub alternate_name: String,
    pub region: String,
}

/// The LaunchBox metadata download URL.
const METADATA_URL: &str = "https://gamesdb.launchbox-app.com/Metadata.zip";

/// Result of a HEAD request: content length and ETag, either may be absent.
#[derive(Default)]
pub struct HeadHeaders {
    pub content_length: Option<u64>,
    pub etag: Option<String>,
}

/// HEAD request. Returns `None` fields on failure or missing headers.
async fn fetch_head_headers(url: &str) -> HeadHeaders {
    let Ok(response) = shared_client()
        .head(url)
        .timeout(Duration::from_secs(10))
        .send()
        .await
    else {
        return HeadHeaders::default();
    };
    if !response.status().is_success() {
        return HeadHeaders::default();
    }
    let headers = response.headers();
    HeadHeaders {
        content_length: headers
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok()?.parse().ok()),
        etag: headers
            .get(ETAG)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned),
    }
}

pub async fn fetch_upstream_head() -> HeadHeaders {
    fetch_head_headers(METADATA_URL).await
}

pub async fn download_metadata(
    dest_dir: &Path,
    content_length: Option<u64>,
    on_progress: impl FnMut(u64, Option<u64>),
) -> Result<PathBuf> {
    download_from(METADATA_URL, dest_dir, content_length, on_progress).await
}

async fn download_from(
    url: &str,
    dest_dir: &Path,
    content_length: Option<u64>,
    mut on_progress: impl FnMut(u64, Option<u64>),
) -> Result<PathBuf> {
    tokio::fs::create_dir_all(dest_dir)
        .await
        .map_err(|e| Error::io(dest_dir, e))?;
    let zip_path = tempfile::NamedTempFile::new_in(dest_dir)
        .map_err(|e| Error::io(dest_dir, e))?
        .into_temp_path();
    download_to_file_with(
        shared_client(),
        url,
        &zip_path,
        Duration::from_secs(1800),
        1024 * 1024 * 1024,
        |bytes, total| on_progress(bytes, total.or(content_length)),
    )
    .await?;

    let xml_path = dest_dir.join(LAUNCHBOX_XML);
    tokio::task::spawn_blocking(move || {
        extract_metadata_xml(&zip_path, &xml_path)?;
        Ok(xml_path)
    })
    .await
    .map_err(|e| Error::Other(format!("LaunchBox extraction task failed: {e}")))?
}

/// Extract the exact LaunchBox XML member to a temporary file beside the
/// destination, then atomically replace the destination after a complete read.
/// Reading the member to EOF also makes the ZIP crate validate its CRC.
fn extract_metadata_xml(zip_path: &Path, xml_path: &Path) -> Result<()> {
    use std::io::Write;

    let archive_file = std::fs::File::open(zip_path).map_err(|e| Error::io(zip_path, e))?;
    let mut archive = zip::ZipArchive::new(archive_file)
        .map_err(|e| Error::Other(format!("Invalid metadata ZIP: {e}")))?;
    let mut entry = archive
        .by_name("Metadata.xml")
        .map_err(|e| Error::Other(format!("Metadata.xml not found in archive: {e}")))?;
    if entry.is_dir() {
        return Err(Error::Other(
            "Metadata.xml in archive is not a file".to_string(),
        ));
    }

    let parent = xml_path
        .parent()
        .ok_or_else(|| Error::Other("Metadata destination has no parent directory".to_string()))?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)
        .map_err(|e| Error::Other(format!("Cannot create temporary metadata XML: {e}")))?;
    std::io::copy(&mut entry, &mut temporary)
        .map_err(|e| Error::Other(format!("Failed to extract Metadata.xml: {e}")))?;
    temporary
        .flush()
        .map_err(|e| Error::Other(format!("Failed to flush metadata XML: {e}")))?;
    temporary
        .as_file()
        .sync_all()
        .map_err(|e| Error::Other(format!("Failed to sync metadata XML: {e}")))?;
    temporary
        .persist(xml_path)
        .map_err(|e| Error::Other(format!("Failed to install metadata XML: {}", e.error)))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_metadata_zip(path: &Path, contents: &[u8]) {
        use std::io::Write;
        use zip::write::SimpleFileOptions;

        let file = std::fs::File::create(path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        writer.start_file("Metadata.xml", options).unwrap();
        writer.write_all(contents).unwrap();
        writer.finish().unwrap();
    }

    #[tokio::test]
    async fn streams_metadata_with_progress_and_preserves_etag_case() {
        let mut server = mockito::Server::new_async().await;
        let dir = tempfile::tempdir().unwrap();
        let zip = dir.path().join("source.zip");
        write_metadata_zip(&zip, b"<LaunchBox/>");
        let body = std::fs::read(zip).unwrap();
        let size = body.len() as u64;
        let head = server
            .mock("HEAD", "/metadata")
            .with_header("ETag", r#""AbCd""#)
            .with_header("Content-Length", &size.to_string())
            .create_async()
            .await;
        let get = server
            .mock("GET", "/metadata")
            .with_body(body)
            .create_async()
            .await;
        let url = format!("{}/metadata", server.url());
        let headers = fetch_head_headers(&url).await;
        assert_eq!(headers.etag.as_deref(), Some(r#""AbCd""#));
        assert_eq!(headers.content_length, Some(size));
        let mut events = Vec::new();
        let out = dir.path().join("download");
        let xml = download_from(&url, &out, None, |n, total| events.push((n, total)))
            .await
            .unwrap();
        assert_eq!(events.first(), Some(&(0, Some(size))));
        assert_eq!(events.last(), Some(&(size, Some(size))));
        assert_eq!(std::fs::read(xml).unwrap(), b"<LaunchBox/>");
        assert_eq!(std::fs::read_dir(out).unwrap().count(), 1);
        head.assert_async().await;
        get.assert_async().await;
    }

    #[tokio::test]
    async fn failed_refresh_keeps_metadata_and_discards_temporary_download() {
        let mut server = mockito::Server::new_async().await;
        let _head = server
            .mock("HEAD", "/metadata")
            .with_status(503)
            .with_header("ETag", "error-page")
            .create_async()
            .await;
        let _get = server
            .mock("GET", "/metadata")
            .with_status(503)
            .create_async()
            .await;
        let url = format!("{}/metadata", server.url());
        let dir = tempfile::tempdir().unwrap();
        let xml = dir.path().join(LAUNCHBOX_XML);
        std::fs::write(&xml, b"old").unwrap();
        assert!(fetch_head_headers(&url).await.etag.is_none());
        assert!(
            download_from(&url, dir.path(), None, |_, _| {})
                .await
                .is_err()
        );
        assert_eq!(std::fs::read(xml).unwrap(), b"old");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn metadata_zip_extracts_in_process_and_replaces_existing_xml() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("Metadata.zip");
        let xml_path = dir.path().join("launchbox-metadata.xml");
        std::fs::write(&xml_path, b"old metadata").unwrap();
        write_metadata_zip(&zip_path, b"<LaunchBox>new metadata</LaunchBox>");

        extract_metadata_xml(&zip_path, &xml_path).unwrap();

        assert_eq!(
            std::fs::read(&xml_path).unwrap(),
            b"<LaunchBox>new metadata</LaunchBox>"
        );
    }

    #[test]
    fn invalid_metadata_zip_preserves_existing_xml() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("Metadata.zip");
        let xml_path = dir.path().join("launchbox-metadata.xml");
        std::fs::write(&zip_path, b"not a ZIP archive").unwrap();
        std::fs::write(&xml_path, b"known good metadata").unwrap();

        assert!(extract_metadata_xml(&zip_path, &xml_path).is_err());
        assert_eq!(std::fs::read(&xml_path).unwrap(), b"known good metadata");
    }

    #[test]
    fn normalize_title_basic() {
        assert_eq!(normalize_title("Super Mario World"), "supermarioworld");
    }

    #[test]
    fn normalize_title_strips_tags() {
        assert_eq!(
            normalize_title("Sonic The Hedgehog (USA)"),
            "sonicthehedgehog"
        );
        assert_eq!(normalize_title("Game [!] (Europe)"), "game");
    }

    #[test]
    fn normalize_title_reorders_article() {
        assert_eq!(normalize_title("Legend of Zelda, The"), "thelegendofzelda");
        assert_eq!(
            normalize_title("Legend of Zelda, The - A Link to the Past"),
            "thelegendofzeldaalinktothepast"
        );
    }

    #[test]
    fn normalize_title_strips_tosec_version() {
        // TOSEC-named Dreamcast ROMs: "(...)"-wrapped metadata is stripped,
        // but the bare version string "v1.000" must also be removed.
        assert_eq!(
            normalize_title("The House of the Dead 2 v1.000 (1999)(Sega)(PAL)(M6)[!]"),
            "thehouseofthedead2"
        );
        assert_eq!(
            normalize_title("Metropolis Street Racer v1.009 (2000)(Sega)(PAL)(M5)[!]"),
            "metropolisstreetracer"
        );
    }

    #[test]
    fn normalize_title_preserves_v_in_words() {
        // "vs" and "v" in normal words should NOT be stripped
        assert_eq!(normalize_title("Alien vs Predator"), "alienvspredator");
        assert_eq!(normalize_title("Marvel"), "marvel");
    }

    #[test]
    fn normalize_title_version_with_multiple_dots() {
        assert_eq!(normalize_title("Game v1.2.3"), "game");
    }

    #[test]
    fn normalize_title_version_at_end_only() {
        // "v2 Special Edition" has non-version text after — should NOT strip
        assert_eq!(
            normalize_title("Game v2 Special Edition"),
            "gamev2specialedition"
        );
    }

    #[test]
    fn parse_xml_preserves_xml_entities_in_text_fields() {
        // quick-xml 0.40 emits entity references inside text as standalone
        // `Event::GeneralRef` events; a parser that only handles `Event::Text`
        // drops the entity (and, under `trim_text`, its bordering spaces),
        // mangling "Dungeons & Dragons" into "DungeonsDragons".
        let xml = r#"<?xml version="1.0"?>
<LaunchBox>
<Game>
<Name>Dungeons &amp; Dragons: Shadow over Mystara</Name>
<DatabaseID>1</DatabaseID>
<Platform>Arcade</Platform>
<Publisher>Capcom &amp; Co</Publisher>
</Game>
</LaunchBox>"#;
        let mut platforms: HashMap<&str, Vec<&str>> = HashMap::new();
        platforms.insert("Arcade", vec!["arcade_mame"]);

        let mut games: Vec<(String, String)> = Vec::new();
        parse_xml(xml.as_bytes(), &platforms, |g, _folder| {
            games.push((g.name.clone(), g.publisher.clone()));
        })
        .unwrap();

        assert_eq!(games.len(), 1);
        assert_eq!(games[0].0, "Dungeons & Dragons: Shadow over Mystara");
        assert_eq!(games[0].1, "Capcom & Co");
    }
}
