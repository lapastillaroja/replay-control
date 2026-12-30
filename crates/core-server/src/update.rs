//! Native side of update handling: GitHub release polling, asset download,
//! and the `/var/tmp/replay-control-update/` state files.
//!
//! Pure types (`AvailableUpdate`, `UpdateChannel`, `UpdateState`, `is_newer`,
//! directory constants) live in `replay_control_core::update`; this module
//! adds the HTTP + filesystem side that needs reqwest and std::fs.

use std::path::Path;
use std::time::Duration;

use semver::Version;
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
    pub size: u64,
    checksums_url: String,
    signature_url: String,
}

/// GitHub API base URL. Overridable via `REPLAY_GITHUB_API_URL` for testing.
pub fn github_api_base_url() -> String {
    std::env::var("REPLAY_GITHUB_API_URL").unwrap_or_else(|_| "https://api.github.com".to_string())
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

/// HTTP GET with optional Authorization for the GitHub API.
pub async fn github_get(
    url: &str,
    api_key: Option<&str>,
) -> Result<serde_json::Value, Box<dyn std::error::Error + Send + Sync>> {
    let mut req = shared_client()
        .get(url)
        .header("Accept", "application/vnd.github+json");

    if let Some(key) = api_key {
        req = req.header("Authorization", format!("Bearer {key}"));
    }

    let resp = req.send().await?.error_for_status()?;
    Ok(resp.json().await?)
}

/// Parse a GitHub release JSON object into an AvailableUpdate.
pub fn parse_release(json: &serde_json::Value) -> Option<AvailableUpdate> {
    // Repository-authorized tokens can see drafts before CI attaches assets.
    // A draft must never be offered as an installable update.
    if json.get("draft").and_then(|value| value.as_bool()) == Some(true) {
        return None;
    }
    let tag = json.get("tag_name")?.as_str()?;
    let version = tag.strip_prefix('v').unwrap_or(tag);

    let parsed = Version::parse(version).ok()?;
    let prerelease = !parsed.pre.is_empty();
    let flagged = json["prerelease"].as_bool().unwrap_or(false);
    let title = json["name"].as_str().unwrap_or_default();
    if title.starts_with("[Testers]") {
        return None;
    }
    let insiders = title.starts_with("[Insiders]") || (flagged && !prerelease);
    let html_url = json
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let published_at = json
        .get("published_at")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    Some(AvailableUpdate {
        version: version.to_string(),
        tag: tag.to_string(),
        prerelease,
        insiders,
        release_notes_url: html_url,
        published_at,
    })
}

async fn recent_releases(
    base_url: &str,
    repo: &str,
    api_key: Option<&str>,
) -> Result<Vec<serde_json::Value>, Box<dyn std::error::Error + Send + Sync>> {
    let url = format!("{base_url}/repos/{repo}/releases?per_page=100");
    match github_get(&url, api_key).await? {
        serde_json::Value::Array(releases) => Ok(releases),
        _ => Err("Expected a GitHub release list".into()),
    }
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

/// Parse a GitHub release JSON object into a `ChangelogEntry`, rendering its
/// markdown body to safe HTML. Returns `None` for releases without a valid
/// semver tag, drafts, or releases not newer than `current_version` — the
/// version filter runs *before* the markdown render so discarded releases
/// never pay the rendering cost.
fn parse_changelog_entry(
    json: &serde_json::Value,
    current_version: &str,
) -> Option<ChangelogEntry> {
    let release = parse_release(json)?;
    newer_version(current_version, &release.version)?;
    Some(ChangelogEntry {
        version: release.version,
        tag: release.tag,
        prerelease: release.prerelease,
        insiders: release.insiders,
        published_at: release.published_at,
        notes_html: render_release_notes(json["body"].as_str().unwrap_or_default()),
        release_url: release.release_notes_url,
    })
}

/// Fetch the changelog: every release newer than `current_version`, newest
/// first, with notes rendered to HTML. Includes prereleases regardless of
/// channel — the client decides whether to show them (a stable-channel user
/// reveals betas with a toggle; a beta-channel user sees them by default).
pub async fn fetch_changelog(
    current_version: &str,
    base_url: &str,
    repo: &str,
    api_key: Option<&str>,
) -> Result<Vec<ChangelogEntry>, Box<dyn std::error::Error + Send + Sync>> {
    let releases = recent_releases(base_url, repo, api_key).await?;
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

    Ok(entries)
}

/// Check GitHub for a newer release than the running version.
pub async fn check_github_update(
    current_version: &str,
    base_url: &str,
    repo: &str,
    channel: &UpdateChannel,
    skipped_version: Option<&str>,
    github_api_key: Option<&str>,
) -> Result<UpdateCheck, Box<dyn std::error::Error + Send + Sync>> {
    let current = Version::parse(current_version)?;
    let releases = recent_releases(base_url, repo, github_api_key).await?;
    let mut best = None;
    let mut newest_beta = None;
    let mut newest_final = current.clone();
    for release in releases.iter().filter_map(parse_release) {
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
    base_url: &str,
    repo: &str,
    tag: &str,
    package_name: &str,
    api_key: Option<&str>,
) -> Result<PackageAssets, Box<dyn std::error::Error + Send + Sync>> {
    let url = format!("{base_url}/repos/{repo}/releases/tags/{tag}");
    let release = github_get(&url, api_key).await?;
    let metadata = parse_release(&release)
        .filter(|r| r.tag == tag)
        .ok_or("Unavailable release or mismatched tag")?;
    let assets = release["assets"]
        .as_array()
        .ok_or("No assets found in release")?;
    let find = |name: &str| assets.iter().find(|asset| asset["name"] == name);
    let package = find(package_name)
        .ok_or_else(|| format!("Release {tag} has no {package_name}. Try another release."))?;
    let url = package["browser_download_url"]
        .as_str()
        .ok_or("Missing package download URL")?;
    let checksums_url = find("checksums.sha256")
        .and_then(|asset| asset["browser_download_url"].as_str())
        .ok_or("Release has no checksum manifest; package update cannot be verified")?;
    let signature_url = find("checksums.sha256.asc")
        .and_then(|asset| asset["browser_download_url"].as_str())
        .ok_or("Release has no checksum signature; package update cannot be verified")?;
    Ok(PackageAssets {
        release: metadata,
        signature_url: signature_url.into(),
        url: url.into(),
        size: package["size"].as_u64().unwrap_or_default(),
        checksums_url: checksums_url.into(),
    })
}

#[derive(Clone, Copy)]
pub enum PackageManager {
    Apt,
    Dnf,
}

async fn manifest_asset(url: &str) -> Result<Vec<u8>, Box<dyn std::error::Error + Send + Sync>> {
    let mut response = shared_client()
        .get(url)
        .timeout(Duration::from_secs(60))
        .send()
        .await?
        .error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if bytes.len() + chunk.len() > 64 * 1024 {
            return Err("Release manifest or signature exceeds 64 KiB".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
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
            manifest_asset(&self.checksums_url),
            manifest_asset(&self.signature_url)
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
    progress_cb: &(dyn Fn(u64) + Send + Sync),
) -> Result<u64, Box<dyn std::error::Error + Send + Sync>> {
    let resp = shared_client()
        .get(url)
        .timeout(Duration::from_secs(300))
        .send()
        .await?
        .error_for_status()?;

    let mut file = tokio::fs::File::create(dest).await?;
    let mut stream = resp.bytes_stream();
    let mut downloaded = 0u64;
    let mut last_report = std::time::Instant::now();

    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        file.write_all(&chunk).await?;
        downloaded += chunk.len() as u64;

        if last_report.elapsed() >= Duration::from_millis(250) {
            progress_cb(downloaded);
            last_report = std::time::Instant::now();
        }
    }

    progress_cb(downloaded);
    file.flush().await?;
    Ok(downloaded)
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPO: &str = "lapastillaroja/replay-control";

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

    fn make_release_json(tag: &str, prerelease: bool) -> serde_json::Value {
        serde_json::json!({
            "tag_name": tag,
            "prerelease": prerelease,
            "html_url": format!("https://github.com/test/releases/tag/{tag}"),
            "published_at": "2026-04-01T00:00:00Z",
            "body": format!("### {tag}\n\n- Did a thing\n- Fixed a bug"),
            "assets": []
        })
    }

    struct GhMocks {
        server: mockito::ServerGuard,
        _releases: mockito::Mock,
    }

    async fn mock_github(releases: serde_json::Value) -> GhMocks {
        let mut server = mockito::Server::new_async().await;
        let m_releases = server
            .mock(
                "GET",
                mockito::Matcher::Regex(format!("^/repos/{REPO}/releases(\\?.*)?$")),
            )
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(releases.to_string())
            .create_async()
            .await;
        GhMocks {
            server,
            _releases: m_releases,
        }
    }

    // ── parse_release ───────────────────────────────────────────────

    #[test]
    fn parse_release_valid() {
        let json = make_release_json("v0.3.0", false);
        let update = parse_release(&json).unwrap();
        assert_eq!(update.version, "0.3.0");
        assert_eq!(update.tag, "v0.3.0");
        assert!(!update.prerelease);
    }

    #[test]
    fn parse_release_prerelease() {
        let json = make_release_json("v0.3.0-beta.1", true);
        let update = parse_release(&json).unwrap();
        assert_eq!(update.version, "0.3.0-beta.1");
        assert!(update.prerelease);
    }

    #[test]
    fn parse_release_skips_draft() {
        let mut json = make_release_json("v0.3.0-beta.1", true);
        json["draft"] = serde_json::json!(true);
        assert!(parse_release(&json).is_none());
    }

    #[test]
    fn parse_release_no_v_prefix() {
        let json = serde_json::json!({
            "tag_name": "1.0.0",
            "prerelease": false,
            "html_url": "https://example.com",
            "published_at": "2026-01-01T00:00:00Z",
            "assets": []
        });
        let update = parse_release(&json).unwrap();
        assert_eq!(update.version, "1.0.0");
        assert_eq!(update.tag, "1.0.0");
    }

    #[test]
    fn parse_release_invalid_semver() {
        let json = serde_json::json!({
            "tag_name": "not-semver",
            "prerelease": false,
            "html_url": "",
            "published_at": "",
            "assets": []
        });
        assert!(parse_release(&json).is_none());
    }

    #[test]
    fn parse_release_missing_tag() {
        let json = serde_json::json!({"prerelease": false});
        assert!(parse_release(&json).is_none());
    }

    #[test]
    fn parse_release_no_assets() {
        let json = serde_json::json!({
            "tag_name": "v1.0.0",
            "prerelease": false,
            "html_url": "",
            "published_at": ""
        });
        let update = parse_release(&json).unwrap();
        assert_eq!(update.version, "1.0.0");
    }

    fn mock_release_endpoint(server: &mut mockito::ServerGuard, body: serde_json::Value) {
        let path = format!("/repos/{REPO}/releases/tags/v0.5.0");
        server
            .mock("GET", path.as_str())
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(body.to_string())
            .create();
    }

    #[tokio::test]
    async fn resolves_only_the_requested_package_and_requires_checksums() {
        let mut server = mockito::Server::new_async().await;
        let mut release = make_release_json("v0.5.0", false);
        let deb = "replay-control_0.5.0_arm64.deb";
        let rpm = "replay-control-0.5.0-1.x86_64.rpm";
        for name in [rpm, deb, "checksums.sha256", "checksums.sha256.asc"] {
            release["assets"].as_array_mut().unwrap().push(serde_json::json!({
                "name": name, "size": 321, "browser_download_url": format!("https://example.com/{name}")
            }));
        }
        mock_release_endpoint(&mut server, release.clone());
        for name in [deb, rpm] {
            let assets = resolve_package_assets(&server.url(), REPO, "v0.5.0", name, None)
                .await
                .unwrap();
            assert_eq!(assets.url, format!("https://example.com/{name}"));
            assert_eq!(assets.size, 321);
            assert_eq!(assets.checksums_url, "https://example.com/checksums.sha256");
        }
        assert!(
            resolve_package_assets(&server.url(), REPO, "v0.5.0", "other.deb", None)
                .await
                .is_err()
        );
        release["assets"].as_array_mut().unwrap().pop();
        server.reset();
        mock_release_endpoint(&mut server, release.clone());
        let err = resolve_package_assets(&server.url(), REPO, "v0.5.0", deb, None)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("checksum signature"));
        release["assets"].as_array_mut().unwrap().pop();
        server.reset();
        mock_release_endpoint(&mut server, release);
        let err = resolve_package_assets(&server.url(), REPO, "v0.5.0", deb, None)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("checksum manifest"));
    }

    // ── check_github_update ─────────────────────────────────────────

    #[tokio::test]
    async fn audience_and_beta_participation_are_independent() {
        let mut early_beta = make_release_json("v2.4.0-beta.1", true);
        early_beta["name"] = "[Insiders] v2.4.0-beta.1".into();
        let mut invite = make_release_json("v2.5.0-beta.1", true);
        invite["name"] = "[Testers] v2.5.0-beta.1".into();
        let gh = mock_github(serde_json::json!([
            invite,
            early_beta,
            make_release_json("v2.3.0-beta.1", true),
            make_release_json("v2.2.0", true),
            make_release_json("v2.1.0", false),
        ]))
        .await;
        for (channel, expected) in [
            (UpdateChannel::Stable, "2.1.0"),
            (UpdateChannel::Insiders, "2.2.0"),
            (UpdateChannel::Beta, "2.3.0-beta.1"),
            (UpdateChannel::InsidersBeta, "2.4.0-beta.1"),
            (UpdateChannel::InsidersBeta.effective(false), "2.3.0-beta.1"),
        ] {
            let result = check_github_update("2.0.0", &gh.server.url(), REPO, &channel, None, None)
                .await
                .unwrap();
            assert!(result.beta_available);
            assert_eq!(result.installable.unwrap().version, expected);
        }
        let notes = fetch_changelog("2.0.0", &gh.server.url(), REPO, None)
            .await
            .unwrap();
        assert_eq!(notes.len(), 4);
        assert!(notes[2].insiders && !notes[2].prerelease);
    }

    #[tokio::test]
    async fn promotion_ends_campaign_without_updating_same_version() {
        let gh = mock_github(serde_json::json!([
            make_release_json("v2.1.0-beta.2", true),
            make_release_json("v2.1.0", false),
        ]))
        .await;
        for (current, expected) in [("2.0.0", true), ("2.1.0", false), ("2.2.0", false)] {
            let result = check_github_update(
                current,
                &gh.server.url(),
                REPO,
                &UpdateChannel::Stable,
                None,
                None,
            )
            .await
            .unwrap();
            assert!(!result.beta_available);
            assert_eq!(result.installable.is_some(), expected);
        }
    }

    #[tokio::test]
    async fn tester_build_can_leave_for_a_public_beta_or_finished_release() {
        let mut invited = make_release_json("v2.0.0-beta.3", true);
        invited["name"] = "[Testers] v2.0.0-beta.3".into();
        let public_beta = make_release_json("v2.0.0-beta.2", true);
        for (finished, channel, expected) in [
            (false, UpdateChannel::Beta, Some("2.0.0-beta.2")),
            (false, UpdateChannel::Stable, None),
            (true, UpdateChannel::Beta, Some("2.0.0")),
            (true, UpdateChannel::Stable, Some("2.0.0")),
        ] {
            let mut releases = vec![invited.clone(), public_beta.clone()];
            if finished {
                releases.push(make_release_json("v2.0.0", false));
            }
            let gh = mock_github(serde_json::json!(releases)).await;
            let result =
                check_github_update("2.0.0-beta.1", &gh.server.url(), REPO, &channel, None, None)
                    .await
                    .unwrap();
            assert_eq!(
                result.installable.as_ref().map(|r| r.version.as_str()),
                expected
            );
        }
    }

    #[tokio::test]
    async fn highest_version_wins_across_major_releases_on_each_channel() {
        let gh = mock_github(serde_json::json!([
            make_release_json("v2.0.0", false),
            make_release_json("v2.1.0-beta.1", true),
            make_release_json("v1.3.3-beta.1", true),
            make_release_json("v1.3.2", false),
            make_release_json("v1.3.1", false),
        ]))
        .await;
        let url = gh.server.url();
        for (channel, expected) in [
            (UpdateChannel::Stable, "2.0.0"),
            (UpdateChannel::Beta, "2.1.0-beta.1"),
        ] {
            let update = check_github_update("1.3.1", &url, REPO, &channel, None, None)
                .await
                .unwrap();
            assert_eq!(update.installable.unwrap().version, expected);
        }
        let notes = fetch_changelog("1.3.1", &url, REPO, None).await.unwrap();
        assert_eq!(
            notes.iter().map(|n| n.version.as_str()).collect::<Vec<_>>(),
            ["2.1.0-beta.1", "2.0.0", "1.3.3-beta.1", "1.3.2"]
        );
    }

    #[tokio::test]
    async fn stable_channel_does_not_offer_next_major_beta() {
        let gh = mock_github(serde_json::json!([make_release_json(
            "v2.0.0-beta.1",
            true
        )]))
        .await;
        let result = check_github_update(
            "1.3.1",
            &gh.server.url(),
            REPO,
            &UpdateChannel::Stable,
            None,
            None,
        )
        .await
        .unwrap();
        assert!(result.installable.is_none());
    }

    #[tokio::test]
    async fn check_finds_newer_stable() {
        let gh = mock_github(serde_json::json!([make_release_json("v0.3.0", false)])).await;
        let result = check_github_update(
            "0.1.0",
            &gh.server.url(),
            REPO,
            &UpdateChannel::Stable,
            None,
            None,
        )
        .await
        .unwrap();
        assert_eq!(result.installable.unwrap().version, "0.3.0");
    }

    #[tokio::test]
    async fn check_no_update_when_current() {
        let gh = mock_github(serde_json::json!([make_release_json("v0.1.0", false)])).await;
        let result = check_github_update(
            "0.1.0",
            &gh.server.url(),
            REPO,
            &UpdateChannel::Stable,
            None,
            None,
        )
        .await
        .unwrap();
        assert!(result.installable.is_none());
    }

    #[tokio::test]
    async fn check_no_update_when_newer_current() {
        let gh = mock_github(serde_json::json!([make_release_json("v0.1.0", false)])).await;
        let result = check_github_update(
            "0.2.0",
            &gh.server.url(),
            REPO,
            &UpdateChannel::Stable,
            None,
            None,
        )
        .await
        .unwrap();
        assert!(result.installable.is_none());
    }

    #[tokio::test]
    async fn check_skipped_version_ignored() {
        let gh = mock_github(serde_json::json!([make_release_json("v0.3.0", false)])).await;
        let result = check_github_update(
            "0.1.0",
            &gh.server.url(),
            REPO,
            &UpdateChannel::Stable,
            Some("0.3.0"),
            None,
        )
        .await
        .unwrap();
        assert!(result.installable.is_none());
    }

    #[tokio::test]
    async fn check_skipped_version_superseded() {
        let gh = mock_github(serde_json::json!([make_release_json("v0.3.0", false)])).await;
        let result = check_github_update(
            "0.1.0",
            &gh.server.url(),
            REPO,
            &UpdateChannel::Stable,
            Some("0.2.0"),
            None,
        )
        .await
        .unwrap();
        assert_eq!(result.installable.unwrap().version, "0.3.0");
    }

    #[tokio::test]
    async fn check_beta_channel_finds_prerelease() {
        let gh = mock_github(serde_json::json!([
            make_release_json("v0.2.0-beta.1", true),
            make_release_json("v0.1.0", false),
        ]))
        .await;
        let result = check_github_update(
            "0.1.0",
            &gh.server.url(),
            REPO,
            &UpdateChannel::Beta,
            None,
            None,
        )
        .await
        .unwrap();
        assert_eq!(result.installable.unwrap().version, "0.2.0-beta.1");
    }

    #[tokio::test]
    async fn check_beta_channel_prefers_newest() {
        let gh = mock_github(serde_json::json!([
            make_release_json("v0.3.0-beta.2", true),
            make_release_json("v0.3.0-beta.1", true),
            make_release_json("v0.2.0", false),
            make_release_json("v0.1.0", false),
        ]))
        .await;
        let result = check_github_update(
            "0.1.0",
            &gh.server.url(),
            REPO,
            &UpdateChannel::Beta,
            None,
            None,
        )
        .await
        .unwrap();
        assert_eq!(result.installable.unwrap().version, "0.3.0-beta.2");
    }

    #[tokio::test]
    async fn check_beta_channel_skips_newer_draft() {
        let mut draft = make_release_json("v0.4.0-beta.1", true);
        draft["draft"] = serde_json::json!(true);
        let gh = mock_github(serde_json::json!([
            draft,
            make_release_json("v0.3.0-beta.1", true),
        ]))
        .await;
        let result = check_github_update(
            "0.2.0",
            &gh.server.url(),
            REPO,
            &UpdateChannel::Beta,
            None,
            None,
        )
        .await
        .unwrap();
        assert_eq!(result.installable.unwrap().version, "0.3.0-beta.1");
    }

    #[tokio::test]
    async fn check_beta_prerelease_not_newer_than_current() {
        let gh = mock_github(serde_json::json!([
            make_release_json("v0.1.0-beta.4", true),
            make_release_json("v0.1.0", false),
        ]))
        .await;
        let result = check_github_update(
            "0.1.0",
            &gh.server.url(),
            REPO,
            &UpdateChannel::Beta,
            None,
            None,
        )
        .await
        .unwrap();
        assert!(result.installable.is_none());
    }

    #[tokio::test]
    async fn check_stable_no_releases_returns_none() {
        let gh = mock_github(serde_json::json!([])).await;
        let result = check_github_update(
            "0.1.0",
            &gh.server.url(),
            REPO,
            &UpdateChannel::Stable,
            None,
            None,
        )
        .await
        .unwrap();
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

    #[tokio::test]
    async fn fetch_changelog_filters_newer_and_sorts_desc() {
        let gh = mock_github(serde_json::json!([
            make_release_json("v0.3.0", false),
            make_release_json("v0.2.0-beta.1", true),
            make_release_json("v0.1.0", false),
            make_release_json("v0.0.9", false),
        ]))
        .await;
        let entries = fetch_changelog("0.1.0", &gh.server.url(), REPO, None)
            .await
            .unwrap();
        let versions: Vec<&str> = entries.iter().map(|e| e.version.as_str()).collect();
        // Only releases newer than 0.1.0, newest first; 0.1.0 and 0.0.9 dropped.
        assert_eq!(versions, vec!["0.3.0", "0.2.0-beta.1"]);
        assert!(entries[0].notes_html.contains("<li>"));
        assert!(entries[1].prerelease);
    }

    #[tokio::test]
    async fn fetch_changelog_skips_draft_releases() {
        // A newer release still in draft (artifacts not yet attached) must not
        // appear in the changelog, even though its tag is valid semver.
        let mut draft = make_release_json("v0.4.0", false);
        draft["draft"] = serde_json::json!(true);
        let gh = mock_github(serde_json::json!([
            draft,
            make_release_json("v0.3.0", false),
        ]))
        .await;
        let entries = fetch_changelog("0.1.0", &gh.server.url(), REPO, None)
            .await
            .unwrap();
        let versions: Vec<&str> = entries.iter().map(|e| e.version.as_str()).collect();
        assert_eq!(versions, vec!["0.3.0"]);
    }

    #[tokio::test]
    async fn fetch_changelog_empty_when_up_to_date() {
        let gh = mock_github(serde_json::json!([make_release_json("v1.0.0", false)])).await;
        let entries = fetch_changelog("1.0.0", &gh.server.url(), REPO, None)
            .await
            .unwrap();
        assert!(entries.is_empty());
    }

    #[tokio::test]
    async fn check_beta_with_no_stable_finds_prerelease() {
        let gh = mock_github(serde_json::json!([make_release_json(
            "v0.2.0-beta.1",
            true
        )]))
        .await;
        let result = check_github_update(
            "0.1.0",
            &gh.server.url(),
            REPO,
            &UpdateChannel::Beta,
            None,
            None,
        )
        .await
        .unwrap();
        assert_eq!(result.installable.unwrap().version, "0.2.0-beta.1");
    }
}
