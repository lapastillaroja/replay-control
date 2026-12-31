//! Native side of update handling: signed release discovery, asset download,
//! and the `/var/tmp/replay-control-update/` state files.
//!
//! Pure types (`AvailableUpdate`, `UpdateChannel`, `UpdateState`, `is_newer`,
//! directory constants) live in `replay_control_core::update`; this module
//! adds the HTTP + filesystem side that needs reqwest and std::fs.

use std::path::Path;
use std::time::Duration;

use pgp::composed::{Deserializable, DetachedSignature, SignedPublicKey};
use semver::Version;
use serde::Deserialize;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio_stream::StreamExt;

pub use replay_control_core::update::{
    AvailableUpdate, ChangelogEntry, UPDATE_DIR, UPDATE_LOCK, UpdateChannel, UpdateCheck,
    UpdateState, can_install_update, is_newer, newer_version, validate_version,
};

use crate::http::shared_client;
use crate::settings::SettingsStore;

#[derive(Debug)]
pub struct PackageAssets {
    pub release: AvailableUpdate,
    pub url: String,
    checksums_url: String,
    signature_url: String,
}

const PACKAGES: &str = "https://packages.replaycontrol.com";
type UpdateError = Box<dyn std::error::Error + Send + Sync>;

pub fn packages_url() -> String {
    std::env::var("REPLAY_PACKAGES_URL").unwrap_or_else(|_| PACKAGES.to_owned())
}

/// Nuke the update temp directory (idempotent).
pub fn nuke_update_dir() {
    let _ = std::fs::remove_dir_all(UPDATE_DIR);
}

/// Read `available.json` from the update temp directory.
pub fn read_available_update(store: &SettingsStore, active: bool) -> Option<AvailableUpdate> {
    let update = read_available_in(Path::new(UPDATE_DIR))?;
    let settings = store.load();
    let channel = UpdateChannel::from_str_value(settings.update_channel()).effective(active);
    cached_update(update, channel, settings.skipped_version())
}

fn cached_update(
    update: AvailableUpdate,
    channel: UpdateChannel,
    skipped: Option<&str>,
) -> Option<AvailableUpdate> {
    let version = newer_version(env!("CARGO_PKG_VERSION"), &update.version)?;
    (channel.accepts(&update)
        && update.prerelease != version.pre.is_empty()
        && skipped != Some(update.version.as_str())
        && update.tag.strip_prefix('v').unwrap_or(&update.tag) == update.version)
        .then_some(update)
}

fn read_available_in(dir: &Path) -> Option<AvailableUpdate> {
    let path = dir.join("available.json");
    let data = std::fs::read_to_string(&path).ok()?;
    serde_json::from_str(&data).ok()
}

/// Write `available.json` to the update temp directory, creating the dir if missing.
pub fn write_available_update(update: &AvailableUpdate) -> std::io::Result<()> {
    write_available_in(Path::new(UPDATE_DIR), update)
}

fn write_available_in(dir: &Path, update: &AvailableUpdate) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join("available.json");
    let json = serde_json::to_string(update).map_err(std::io::Error::other)?;
    std::fs::write(path, json)
}

#[derive(Deserialize)]
struct SignedCatalog {
    payload: String,
    signature: String,
}

#[derive(Deserialize)]
struct Catalog {
    schema: u32,
    releases: Vec<Release>,
}

#[derive(Clone, Deserialize)]
struct Release {
    version: String,
    audience: String,
    published_at: String,
    notes: String,
}

impl Release {
    fn update(&self) -> Option<AvailableUpdate> {
        let version = Version::parse(&self.version).ok()?;
        let insiders = match self.audience.as_str() {
            "public" => false,
            "insiders" => true,
            _ => return None,
        };
        let tag = format!("v{version}");
        Some(AvailableUpdate {
            version: self.version.clone(),
            release_notes_url: format!(
                "https://github.com/lapastillaroja/replay-control/releases/tag/{tag}"
            ),
            tag,
            prerelease: !version.pre.is_empty(),
            insiders,
            published_at: self.published_at.clone(),
        })
    }
}

fn verify_catalog(bytes: &[u8], certificate: &[u8]) -> Result<Vec<Release>, UpdateError> {
    let signed: SignedCatalog = serde_json::from_slice(bytes)?;
    let (key, _) = SignedPublicKey::from_armor_single(certificate)?;
    key.verify_bindings()?;
    let (signature, _) = DetachedSignature::from_armor_single(signed.signature.as_bytes())?;
    if !key.public_subkeys.iter().any(|sub| {
        signature
            .verify(&sub.key, signed.payload.as_bytes())
            .is_ok()
    }) {
        return Err("Invalid release catalog signature".into());
    }
    let catalog: Catalog = serde_json::from_str(&signed.payload)?;
    if catalog.schema != 1 {
        return Err("Unsupported release catalog schema".into());
    }
    Ok(catalog.releases)
}

async fn recent_releases(base_url: &str) -> Result<Vec<Release>, UpdateError> {
    let bytes = fetch_bounded(
        &format!("{base_url}/updates/releases.json"),
        4 * 1024 * 1024,
    )
    .await?;
    let certificate = if base_url != PACKAGES
        && let Ok(path) = std::env::var("REPLAY_TEST_CATALOG_KEY")
    {
        tokio::fs::read(path).await?
    } else {
        include_bytes!("../../../packaging/replay-control.asc").to_vec()
    };
    tokio::task::spawn_blocking(move || verify_catalog(&bytes, &certificate)).await?
}

/// True when a link/image URL uses a scheme safe to emit into the app DOM.
///
/// Allowlist: `http`, `https`, `mailto`, and same-origin relative URLs (no
/// scheme). Anything else — notably `javascript:`, `data:`, `vbscript:`,
/// `file:` — is rejected, as are protocol-relative `//host` URLs (which the
/// browser resolves to an off-origin link). The scheme is matched after
/// stripping leading/embedded whitespace and control characters, which browsers
/// ignore (so `java\tscript:` can't slip through).
fn link_scheme_is_safe(url: &str) -> bool {
    // Protocol-relative ("//host/…") would render as a live off-origin link;
    // treat it as unsafe rather than as a same-origin relative path.
    if url.trim_start().starts_with("//") {
        return false;
    }
    let mut scheme = String::new();
    for ch in url.chars() {
        match ch {
            // Path/query/fragment delimiter before any ':' => relative URL.
            '/' | '?' | '#' => return true,
            ':' => {
                let normalized: String = scheme
                    .chars()
                    .filter(|c| !c.is_whitespace() && !c.is_control())
                    .collect();
                return matches!(
                    normalized.to_ascii_lowercase().as_str(),
                    "http" | "https" | "mailto"
                );
            }
            _ => scheme.push(ch),
        }
    }
    // No ':' at all => relative URL.
    true
}

/// Render GitHub-flavored release notes (markdown) to a safe HTML subset.
///
/// Raw HTML in the source is dropped rather than passed through, and link/image
/// URLs are restricted to safe schemes (see [`link_scheme_is_safe`]), so a
/// release body can only produce headings, lists, emphasis, safe links, and code
/// — never `<script>`, arbitrary markup, or a `javascript:` link. The notes come
/// from our own GitHub releases (a trusted author), so this is defense-in-depth,
/// but `notes_html` is rendered via `inner_html` for every viewer, so we don't
/// rely on the author being the only writer.
pub fn render_release_notes(markdown: &str) -> String {
    use pulldown_cmark::{Event, Options, Parser, Tag, html};

    let mut options = Options::empty();
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TABLES);

    let events = Parser::new_ext(markdown, options)
        .filter(|event| !matches!(event, Event::Html(_) | Event::InlineHtml(_)))
        .map(|event| match event {
            // Neutralize unsafe link/image schemes by blanking the destination
            // ("#"), keeping the visible link text/alt intact.
            Event::Start(Tag::Link { dest_url, .. }) if !link_scheme_is_safe(&dest_url) => {
                Event::Start(Tag::Link {
                    link_type: pulldown_cmark::LinkType::Inline,
                    dest_url: "#".into(),
                    title: "".into(),
                    id: "".into(),
                })
            }
            Event::Start(Tag::Image {
                dest_url,
                title,
                id,
                ..
            }) if !link_scheme_is_safe(&dest_url) => Event::Start(Tag::Image {
                link_type: pulldown_cmark::LinkType::Inline,
                dest_url: "".into(),
                title,
                id,
            }),
            other => other,
        });

    let mut out = String::new();
    html::push_html(&mut out, events);
    out
}

fn parse_changelog_entry(entry: &Release, current_version: &str) -> Option<ChangelogEntry> {
    let release = entry.update()?;
    newer_version(current_version, &release.version)?;
    Some(ChangelogEntry {
        version: release.version,
        tag: release.tag,
        prerelease: release.prerelease,
        insiders: release.insiders,
        published_at: release.published_at,
        notes_html: render_release_notes(&entry.notes),
        release_url: release.release_notes_url,
    })
}

/// Fetch the changelog: every release newer than `current_version`, newest
/// first, with notes rendered to HTML. Includes prereleases regardless of
/// channel — the client decides whether to show them (a stable-channel user
/// reveals betas with a toggle; a beta-channel user sees them by default).
pub async fn fetch_changelog(current_version: &str) -> Result<Vec<ChangelogEntry>, UpdateError> {
    let releases = recent_releases(&packages_url()).await?;
    Ok(changelog(current_version, &releases))
}

fn changelog(current_version: &str, releases: &[Release]) -> Vec<ChangelogEntry> {
    let mut entries: Vec<ChangelogEntry> = releases
        .iter()
        .filter_map(|json| parse_changelog_entry(json, current_version))
        .collect();

    // Newest first. Both versions parse (filtered above), so default to Equal.
    entries.sort_by(|a, b| {
        let va = Version::parse(&a.version);
        let vb = Version::parse(&b.version);
        match (va, vb) {
            (Ok(va), Ok(vb)) => vb.cmp(&va),
            _ => std::cmp::Ordering::Equal,
        }
    });

    entries
}

pub async fn check_update(
    current_version: &str,
    channel: &UpdateChannel,
    skipped_version: Option<&str>,
) -> Result<UpdateCheck, UpdateError> {
    let releases = recent_releases(&packages_url()).await?;
    select_update(current_version, &releases, channel, skipped_version)
}

fn select_update(
    current_version: &str,
    releases: &[Release],
    channel: &UpdateChannel,
    skipped_version: Option<&str>,
) -> Result<UpdateCheck, UpdateError> {
    let current = Version::parse(current_version)?;
    let mut best = None;
    let mut newest_beta = None;
    let mut newest_final = current.clone();
    for release in releases.iter().filter_map(Release::update) {
        let version = Version::parse(&release.version)?;
        if version <= current || (release.insiders && !channel.early_access()) {
            continue;
        }
        if release.prerelease {
            newest_beta = newest_beta.max(Some(version.clone()));
        } else {
            newest_final = newest_final.max(version.clone());
        }
        if channel.accepts(&release)
            && best
                .as_ref()
                .is_none_or(|(previous, _)| version > *previous)
        {
            best = Some((version, release));
        }
    }
    Ok(UpdateCheck {
        beta_available: newest_beta.is_some_and(|beta| beta > newest_final),
        installable: best
            .map(|(_, release)| release)
            .filter(|release| skipped_version != Some(release.version.as_str())),
    })
}

pub async fn resolve_package_assets(
    tag: &str,
    package_name: &str,
) -> Result<PackageAssets, UpdateError> {
    let base = packages_url();
    let releases = recent_releases(&base).await?;
    package_assets(&base, &releases, tag, package_name)
}

fn package_assets(
    base: &str,
    releases: &[Release],
    tag: &str,
    package_name: &str,
) -> Result<PackageAssets, UpdateError> {
    let release = releases
        .iter()
        .filter_map(Release::update)
        .find(|r| r.tag == tag)
        .ok_or("Release missing from the signed catalog")?;
    let root = format!("{base}/releases/{}", release.version);
    Ok(PackageAssets {
        release,
        url: format!("{root}/{package_name}"),
        checksums_url: format!("{root}/checksums.sha256"),
        signature_url: format!("{root}/checksums.sha256.asc"),
    })
}

async fn fetch_bounded(url: &str, limit: usize) -> Result<Vec<u8>, UpdateError> {
    let mut response = shared_client()
        .get(url)
        .timeout(Duration::from_secs(60))
        .send()
        .await?
        .error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if bytes.len() + chunk.len() > limit {
            return Err("Update metadata exceeds the size limit".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

#[derive(Clone, Copy)]
pub enum PackageManager {
    Apt,
    Dnf,
}

impl PackageAssets {
    pub async fn verified_checksum(
        &self,
        manager: PackageManager,
        name: &str,
    ) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
        const KEYRING: &str = "/usr/share/replay-control/replay-control.gpg";
        if !Path::new(KEYRING).is_file() {
            return Err("Update signing key missing. Reinstall the official package.".into());
        }
        let work = tempfile::tempdir()?;
        let manifest = work.path().join("checksums.sha256");
        let signature = work.path().join("checksums.sha256.asc");
        let (bytes, sig) = tokio::try_join!(
            fetch_bounded(&self.checksums_url, 64 * 1024),
            fetch_bounded(&self.signature_url, 64 * 1024)
        )?;
        tokio::fs::write(&manifest, &bytes).await?;
        tokio::fs::write(&signature, sig).await?;
        let mut verifier = match manager {
            PackageManager::Apt => {
                let mut cmd = Command::new("/usr/bin/sqv");
                cmd.args(["--keyring", KEYRING, "--signature-file"]);
                cmd
            }
            PackageManager::Dnf => {
                let mut cmd = Command::new("/usr/bin/gpgv");
                cmd.args(["--keyring", KEYRING]);
                cmd
            }
        };
        let result = verifier
            .arg(signature)
            .arg(manifest)
            .kill_on_drop(true)
            .output()
            .await?;
        if !result.status.success() {
            return Err("Release manifest signature verification failed".into());
        }
        parse_checksums(std::str::from_utf8(&bytes)?)
            .remove(name)
            .ok_or_else(|| "Package missing from checksums.sha256".into())
    }
}

fn parse_checksums(text: &str) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // `<hex>  <filename>` — split on whitespace; the filename may have a
        // leading `*` (binary-mode marker) which we strip.
        if let Some((hex, name)) = line.split_once(char::is_whitespace) {
            let name = name.trim().trim_start_matches('*');
            if !hex.is_empty() && !name.is_empty() {
                map.insert(name.to_string(), hex.trim().to_ascii_lowercase());
            }
        }
    }
    map
}

/// Verify that the file at `path` hashes to `expected_hex` (SHA-256, lowercase
/// hex). Reads the file in chunks so a large package never lands in memory.
pub async fn verify_sha256(
    path: &Path,
    expected_hex: &str,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut file = tokio::fs::File::open(path).await?;
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = tokio::io::AsyncReadExt::read(&mut file, &mut buf).await?;
        if n == 0 {
            break;
        }
        ctx.update(&buf[..n]);
    }
    let digest = ctx.finish();
    let actual: String = digest.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    if actual != expected_hex.to_ascii_lowercase() {
        return Err(format!(
            "checksum mismatch for {}: expected {expected_hex}, got {actual}",
            path.display()
        )
        .into());
    }
    Ok(())
}

/// Download a file from a URL to a local path, reporting progress via callback.
/// Progress callback is throttled to at most once per 250ms.
pub async fn download_asset(
    url: &str,
    dest: &Path,
    progress_cb: &(dyn Fn(u64, u64) + Send + Sync),
) -> Result<u64, Box<dyn std::error::Error + Send + Sync>> {
    let resp = shared_client()
        .get(url)
        .timeout(Duration::from_secs(300))
        .send()
        .await?
        .error_for_status()?;

    let mut file = tokio::fs::File::create(dest).await?;
    let total = resp.content_length().unwrap_or_default();
    let mut stream = resp.bytes_stream();
    let mut downloaded = 0u64;
    let mut last_report = std::time::Instant::now();

    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        file.write_all(&chunk).await?;
        downloaded += chunk.len() as u64;

        if last_report.elapsed() >= Duration::from_millis(250) {
            progress_cb(downloaded, total);
            last_report = std::time::Instant::now();
        }
    }

    progress_cb(downloaded, total);
    file.flush().await?;
    Ok(downloaded)
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── checksums ────────────────────────────────────────────────────

    #[test]
    fn parse_checksums_reads_sha256sum_format() {
        let text = "\
abc123  replay-control_2.0.0_arm64.deb
DEF456 *replay-control_2.0.0_amd64.deb
# a comment

";
        let map = parse_checksums(text);
        assert_eq!(map.len(), 2);
        assert_eq!(
            map.get("replay-control_2.0.0_arm64.deb")
                .map(String::as_str),
            Some("abc123")
        );
        // Binary-mode `*` marker stripped; hex lowercased.
        assert_eq!(
            map.get("replay-control_2.0.0_amd64.deb")
                .map(String::as_str),
            Some("def456")
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn verify_sha256_matches_and_rejects() {
        let dir = std::env::temp_dir().join(format!("replay-checksum-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("payload.bin");
        std::fs::write(&path, b"hello world").unwrap();
        // Known SHA-256 of "hello world".
        let good = "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9";
        assert!(verify_sha256(&path, good).await.is_ok());
        assert!(verify_sha256(&path, &good.to_uppercase()).await.is_ok());
        assert!(verify_sha256(&path, "deadbeef").await.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ── available.json roundtrip ────────────────────────────────────

    fn sample_update(version: &str) -> AvailableUpdate {
        AvailableUpdate {
            version: version.to_string(),
            tag: format!("v{version}"),
            prerelease: version.contains('-'),
            insiders: false,
            release_notes_url: format!("https://example.com/{version}"),
            published_at: "2026-04-01T00:00:00Z".to_string(),
        }
    }

    #[test]
    fn cached_offer_respects_channel_and_skip_after_restart() {
        let current = Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
        let next = format!("{}.0.0", current.major + 1);
        let stable = sample_update(&next);
        assert!(cached_update(stable.clone(), UpdateChannel::Stable, None).is_some());
        assert!(cached_update(stable.clone(), UpdateChannel::Beta, Some(&next)).is_none());

        let mut early = stable;
        early.insiders = true;
        assert!(cached_update(early.clone(), UpdateChannel::Beta, None).is_none());
        assert!(cached_update(early, UpdateChannel::Insiders, None).is_some());
        let beta = sample_update(&format!("{next}-beta.1"));
        assert!(cached_update(beta.clone(), UpdateChannel::Stable, None).is_none());
        assert!(cached_update(beta, UpdateChannel::Beta, None).is_some());
    }

    #[test]
    fn write_then_read_available_roundtrips() {
        let tmp = tempfile::tempdir().unwrap();
        let want = sample_update("0.5.0");
        write_available_in(tmp.path(), &want).unwrap();
        let got = read_available_in(tmp.path()).unwrap();
        assert_eq!(got.version, want.version);
        assert_eq!(got.tag, want.tag);
    }

    #[test]
    fn write_creates_missing_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let nested = tmp.path().join("does/not/exist/yet");
        assert!(!nested.exists());
        write_available_in(&nested, &sample_update("0.1.0")).unwrap();
        assert!(nested.join("available.json").exists());
    }

    #[test]
    fn read_missing_file_returns_none() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(read_available_in(tmp.path()).is_none());
    }

    #[test]
    fn catalog_authenticates_the_exact_payload_and_signer() {
        let key = include_bytes!("../tests/fixtures/catalog/test.asc");
        let bytes = include_str!("../tests/fixtures/catalog/releases.json");
        let entries = verify_catalog(bytes.as_bytes(), key).unwrap();
        assert_eq!(entries.len(), 5);
        assert_eq!(entries.iter().filter_map(Release::update).count(), 4);
        let tampered = bytes.replace("insiders", "public");
        assert!(verify_catalog(tampered.as_bytes(), key).is_err());
        let production = include_bytes!("../../../packaging/replay-control.asc");
        assert!(verify_catalog(bytes.as_bytes(), production).is_err());
    }

    fn release(tag: &str, audience: &str) -> Release {
        Release {
            version: tag.trim_start_matches('v').into(),
            audience: audience.into(),
            notes: format!("### {tag}\n\n- Did a thing\n- Fixed a bug"),
            published_at: "2026-04-01T00:00:00Z".into(),
        }
    }

    #[test]
    fn resolve_only_catalog_packages() {
        let entries = [release("v2.0.0", "public")];
        let assets = package_assets(PACKAGES, &entries, "v2.0.0", "example.deb").unwrap();
        assert_eq!(
            assets.url,
            "https://packages.replaycontrol.com/releases/2.0.0/example.deb"
        );
        assert!(
            assets
                .signature_url
                .ends_with("/2.0.0/checksums.sha256.asc")
        );
        assert!(package_assets(PACKAGES, &entries, "v2.0.1", "example.deb").is_err());
        let mut invalid = release("v2.0.0", "public");
        invalid.version = "../bad".into();
        assert!(invalid.update().is_none());
    }

    #[test]
    fn audience_and_beta_participation_are_independent() {
        let early_beta = release("v2.4.0-beta.1", "insiders");
        let invite = release("v2.5.0-beta.1", "testers");
        let entries = [
            invite,
            early_beta,
            release("v2.3.0-beta.1", "public"),
            release("v2.2.0", "insiders"),
            release("v2.1.0", "public"),
        ];
        for (channel, expected) in [
            (UpdateChannel::Stable, "2.1.0"),
            (UpdateChannel::Insiders, "2.2.0"),
            (UpdateChannel::Beta, "2.3.0-beta.1"),
            (UpdateChannel::InsidersBeta, "2.4.0-beta.1"),
            (UpdateChannel::InsidersBeta.effective(false), "2.3.0-beta.1"),
        ] {
            let result = select_update("2.0.0", &entries, &channel, None).unwrap();
            assert!(result.beta_available);
            assert_eq!(result.installable.unwrap().version, expected);
        }
        let notes = changelog("2.0.0", &entries);
        assert_eq!(notes.len(), 4);
        assert!(notes[2].insiders && !notes[2].prerelease);
    }

    #[test]
    fn promotion_ends_campaign_without_updating_same_version() {
        let entries = [
            release("v2.1.0-beta.2", "public"),
            release("v2.1.0", "public"),
        ];
        for (current, expected) in [("2.0.0", true), ("2.1.0", false), ("2.2.0", false)] {
            let result = select_update(current, &entries, &UpdateChannel::Stable, None).unwrap();
            assert!(!result.beta_available);
            assert_eq!(result.installable.is_some(), expected);
        }
    }

    #[test]
    fn tester_build_can_leave_for_a_public_beta_or_finished_release() {
        let invited = release("v2.0.0-beta.3", "testers");
        let public_beta = release("v2.0.0-beta.2", "public");
        for (finished, channel, expected) in [
            (false, UpdateChannel::Beta, Some("2.0.0-beta.2")),
            (false, UpdateChannel::Stable, None),
            (true, UpdateChannel::Beta, Some("2.0.0")),
            (true, UpdateChannel::Stable, Some("2.0.0")),
        ] {
            let mut releases = vec![invited.clone(), public_beta.clone()];
            if finished {
                releases.push(release("v2.0.0", "public"));
            }
            let result = select_update("2.0.0-beta.1", &releases, &channel, None).unwrap();
            assert_eq!(
                result.installable.as_ref().map(|r| r.version.as_str()),
                expected
            );
        }
    }

    #[test]
    fn highest_version_wins_across_major_releases_on_each_channel() {
        let entries = [
            release("v2.0.0", "public"),
            release("v2.1.0-beta.1", "public"),
            release("v1.3.3-beta.1", "public"),
            release("v1.3.2", "public"),
            release("v1.3.1", "public"),
        ];
        for (channel, expected) in [
            (UpdateChannel::Stable, "2.0.0"),
            (UpdateChannel::Beta, "2.1.0-beta.1"),
        ] {
            let update = select_update("1.3.1", &entries, &channel, None).unwrap();
            assert_eq!(update.installable.unwrap().version, expected);
        }
        let notes = changelog("1.3.1", &entries);
        assert_eq!(
            notes.iter().map(|n| n.version.as_str()).collect::<Vec<_>>(),
            ["2.1.0-beta.1", "2.0.0", "1.3.3-beta.1", "1.3.2"]
        );
    }

    #[test]
    fn stable_channel_does_not_offer_next_major_beta() {
        let entries = [release("v2.0.0-beta.1", "public")];
        let result = select_update("1.3.1", &entries, &UpdateChannel::Stable, None).unwrap();
        assert!(result.installable.is_none());
    }

    #[test]
    fn check_finds_newer_stable() {
        let entries = [release("v0.3.0", "public")];
        let result = select_update("0.1.0", &entries, &UpdateChannel::Stable, None).unwrap();
        assert_eq!(result.installable.unwrap().version, "0.3.0");
    }

    #[test]
    fn check_no_update_when_current() {
        let entries = [release("v0.1.0", "public")];
        let result = select_update("0.1.0", &entries, &UpdateChannel::Stable, None).unwrap();
        assert!(result.installable.is_none());
    }

    #[test]
    fn check_no_update_when_newer_current() {
        let entries = [release("v0.1.0", "public")];
        let result = select_update("0.2.0", &entries, &UpdateChannel::Stable, None).unwrap();
        assert!(result.installable.is_none());
    }

    #[test]
    fn check_skipped_version_ignored() {
        let entries = [release("v0.3.0", "public")];
        let result =
            select_update("0.1.0", &entries, &UpdateChannel::Stable, Some("0.3.0")).unwrap();
        assert!(result.installable.is_none());
    }

    #[test]
    fn check_skipped_version_superseded() {
        let entries = [release("v0.3.0", "public")];
        let result =
            select_update("0.1.0", &entries, &UpdateChannel::Stable, Some("0.2.0")).unwrap();
        assert_eq!(result.installable.unwrap().version, "0.3.0");
    }

    #[test]
    fn check_beta_channel_finds_prerelease() {
        let entries = [
            release("v0.2.0-beta.1", "public"),
            release("v0.1.0", "public"),
        ];
        let result = select_update("0.1.0", &entries, &UpdateChannel::Beta, None).unwrap();
        assert_eq!(result.installable.unwrap().version, "0.2.0-beta.1");
    }

    #[test]
    fn check_beta_channel_prefers_newest() {
        let entries = [
            release("v0.3.0-beta.2", "public"),
            release("v0.3.0-beta.1", "public"),
            release("v0.2.0", "public"),
            release("v0.1.0", "public"),
        ];
        let result = select_update("0.1.0", &entries, &UpdateChannel::Beta, None).unwrap();
        assert_eq!(result.installable.unwrap().version, "0.3.0-beta.2");
    }

    #[test]
    fn check_beta_channel_skips_newer_unknown() {
        let unknown = release("v0.4.0-beta.1", "unknown");
        let entries = [unknown, release("v0.3.0-beta.1", "public")];
        let result = select_update("0.2.0", &entries, &UpdateChannel::Beta, None).unwrap();
        assert_eq!(result.installable.unwrap().version, "0.3.0-beta.1");
    }

    #[test]
    fn check_beta_prerelease_not_newer_than_current() {
        let entries = [
            release("v0.1.0-beta.4", "public"),
            release("v0.1.0", "public"),
        ];
        let result = select_update("0.1.0", &entries, &UpdateChannel::Beta, None).unwrap();
        assert!(result.installable.is_none());
    }

    #[test]
    fn check_stable_no_releases_returns_none() {
        let entries = [];
        let result = select_update("0.1.0", &entries, &UpdateChannel::Stable, None).unwrap();
        assert!(result.installable.is_none());
    }

    // ── render_release_notes ────────────────────────────────────────

    #[test]
    fn render_release_notes_renders_markdown() {
        let html = render_release_notes("### Heading\n\n- one\n- two\n\n**bold** and `code`");
        assert!(html.contains("<h3>Heading</h3>"));
        assert!(html.contains("<li>one</li>"));
        assert!(html.contains("<strong>bold</strong>"));
        assert!(html.contains("<code>code</code>"));
    }

    #[test]
    fn render_release_notes_drops_raw_html() {
        let html =
            render_release_notes("Safe text\n\n<script>alert(1)</script>\n\n<img src=x onerror=y>");
        assert!(html.contains("Safe text"));
        assert!(!html.contains("<script"));
        assert!(!html.contains("onerror"));
    }

    #[test]
    fn render_release_notes_keeps_links() {
        let html = render_release_notes("[notes](https://example.com/v1)");
        assert!(html.contains(r#"href="https://example.com/v1""#));
    }

    #[test]
    fn render_release_notes_blocks_unsafe_link_schemes() {
        // Security invariant: no unsafe scheme ever lands in an href. A link that
        // parses gets its dest blanked to "#"; one that doesn't parse (e.g. a tab
        // inside the URL) stays inert text — either way, never a clickable href.
        for md in [
            "[x](javascript:alert(1))",
            "[x](JavaScript:alert(1))",
            "[x](java\tscript:alert(1))",
            "[x](data:text/plain,hello)",
            "[x](vbscript:msgbox(1))",
        ] {
            let lower = render_release_notes(md).to_ascii_lowercase();
            assert!(
                !lower.contains(r#"href="java"#)
                    && !lower.contains(r#"href="data:"#)
                    && !lower.contains(r#"href="vbscript"#),
                "unsafe scheme leaked into href for {md:?}: {lower}"
            );
        }
        // A link that DOES parse keeps its text but is blanked to "#".
        let html = render_release_notes("[click me](javascript:alert(1))");
        assert!(
            html.contains(r##"href="#""##),
            "expected blanked href: {html}"
        );
        assert!(
            html.contains("click me"),
            "link text should survive: {html}"
        );
    }

    #[test]
    fn render_release_notes_keeps_relative_and_mailto_links() {
        assert!(render_release_notes("[a](/docs/x)").contains(r#"href="/docs/x""#));
        assert!(render_release_notes("[a](mailto:x@y.z)").contains(r#"href="mailto:x@y.z""#));
    }

    #[test]
    fn link_scheme_is_safe_allowlist() {
        assert!(link_scheme_is_safe("https://example.com"));
        assert!(link_scheme_is_safe("http://example.com"));
        assert!(link_scheme_is_safe("mailto:a@b.c"));
        assert!(link_scheme_is_safe("/relative/path"));
        assert!(link_scheme_is_safe("#anchor"));
        assert!(link_scheme_is_safe("relative"));
        assert!(!link_scheme_is_safe("javascript:alert(1)"));
        assert!(!link_scheme_is_safe(" JAVASCRIPT:alert(1)"));
        assert!(!link_scheme_is_safe("data:text/html,x"));
        assert!(!link_scheme_is_safe("vbscript:x"));
        assert!(!link_scheme_is_safe("file:///etc/passwd"));
        // Protocol-relative resolves off-origin in the browser — reject it.
        assert!(!link_scheme_is_safe("//evil.com/x"));
        assert!(!link_scheme_is_safe("  //evil.com/x"));
    }

    // ── fetch_changelog ─────────────────────────────────────────────

    #[test]
    fn fetch_changelog_filters_newer_and_sorts_desc() {
        let entries = [
            release("v0.3.0", "public"),
            release("v0.2.0-beta.1", "public"),
            release("v0.1.0", "public"),
            release("v0.0.9", "public"),
        ];
        let entries = changelog("0.1.0", &entries);
        let versions: Vec<&str> = entries.iter().map(|e| e.version.as_str()).collect();
        // Only releases newer than 0.1.0, newest first; 0.1.0 and 0.0.9 dropped.
        assert_eq!(versions, vec!["0.3.0", "0.2.0-beta.1"]);
        assert!(entries[0].notes_html.contains("<li>"));
        assert!(entries[1].prerelease);
    }

    #[test]
    fn fetch_changelog_skips_unknown_releases() {
        let unknown = release("v0.4.0", "unknown");
        let entries = [unknown, release("v0.3.0", "public")];
        let entries = changelog("0.1.0", &entries);
        let versions: Vec<&str> = entries.iter().map(|e| e.version.as_str()).collect();
        assert_eq!(versions, vec!["0.3.0"]);
    }

    #[test]
    fn fetch_changelog_empty_when_up_to_date() {
        let entries = [release("v1.0.0", "public")];
        let entries = changelog("1.0.0", &entries);
        assert!(entries.is_empty());
    }

    #[test]
    fn check_beta_with_no_stable_finds_prerelease() {
        let entries = [release("v0.2.0-beta.1", "public")];
        let result = select_update("0.1.0", &entries, &UpdateChannel::Beta, None).unwrap();
        assert_eq!(result.installable.unwrap().version, "0.2.0-beta.1");
    }
}
