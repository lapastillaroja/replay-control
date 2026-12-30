//! Release polling and verified package updates via APT or DNF.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use replay_control_core::update::{UPDATE_DIR, UPDATE_LOCK, UpdateChannel, UpdateCheck};
use replay_control_core_server::http::shared_client;
use replay_control_core_server::settings::{
    read_github_api_key, read_update_channel, repositories,
};
use replay_control_core_server::update::{self as update_io, PackageManager};

use super::AppState;
use super::background::env_duration_secs;

/// Delay before the first update check, letting Wi-Fi come up on the Pi.
const UPDATE_INITIAL_DELAY_SECS: u64 = 60;
/// Interval between periodic update checks.
const UPDATE_INTERVAL_SECS: u64 = 24 * 60 * 60;

// ── Update system ─────────────────────────────────────────────────

/// GitHub repository for release checks and downloads.
pub(crate) const REPO: &str = "lapastillaroja/replay-control";
const PACKAGE_RESULT: &str = "/var/lib/replay-control/update-result";
const PACKAGE_RESULT_LOCK: &str = "/var/lib/replay-control/update-result.lock";
const PACKAGE_HELPER_START_GRACE: Duration = Duration::from_secs(30);
/// Maximum time for the entire StartUpdate operation (5 minutes).
const UPDATE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);

pub fn effective_channel(state: &AppState) -> UpdateChannel {
    read_update_channel(&state.settings).effective(state.insiders.status().is_insider())
}

pub fn refresh_access(state: &AppState) -> bool {
    let mut synced = true;
    let access = state.insiders.status();
    if !access.is_insider() && read_update_channel(&state.settings).early_access() {
        clear_available_update(state);
        if let Err(error) = repositories::initialize(&state.settings, false) {
            synced = false;
            tracing::warn!("Cannot disable early access in managed repository: {error}");
        }
    }
    let _ = state
        .events_tx
        .send(super::ConfigEvent::InsiderChanged { access });
    synced
}

pub(super) async fn watch_access(state: AppState) {
    let mut previous = None;
    loop {
        tokio::time::sleep(Duration::from_secs(30)).await;
        let access = state.insiders.status();
        if previous != Some(access) && refresh_access(&state) {
            previous = Some(access);
        }
    }
}

/// Periodically checks GitHub for new releases.
pub(crate) async fn update_check_loop(state: AppState) {
    // Delay first check to let WiFi come up on Pi.
    tokio::time::sleep(update_initial_delay()).await;

    let analytics =
        super::analytics::AnalyticsClient::new(shared_client().clone(), super::analytics::ENDPOINT);

    loop {
        if state.has_storage() {
            match perform_update_check(&state).await {
                Ok(_) => {}
                Err(e) => tracing::debug!("Background update check failed: {e}"),
            }

            // Analytics ping — independent from update check, same 24h cadence.
            if let Some((ping, is_install)) =
                super::analytics::build_analytics_ping(&state.settings, state.replay_api.as_deref())
            {
                let success = analytics.send(&ping).await;
                if is_install && success {
                    super::analytics::mark_version_reported(&state.settings);
                }
            }
        }

        tokio::time::sleep(update_interval()).await;
    }
}

fn update_initial_delay() -> Duration {
    env_duration_secs(
        "REPLAY_CONTROL_UPDATE_INITIAL_DELAY_SECS",
        UPDATE_INITIAL_DELAY_SECS,
        0,
    )
}

fn update_interval() -> Duration {
    env_duration_secs(
        "REPLAY_CONTROL_UPDATE_INTERVAL_SECS",
        UPDATE_INTERVAL_SECS,
        1,
    )
}

pub async fn perform_update_check(
    state: &AppState,
) -> Result<UpdateCheck, Box<dyn std::error::Error + Send + Sync>> {
    let settings = state.settings.load();
    let channel = UpdateChannel::from_str_value(settings.update_channel())
        .effective(state.insiders.status().is_insider());
    let skipped = settings.skipped_version().map(|s| s.to_string());
    let github_key = settings.github_api_key().map(|s| s.to_string());
    drop(settings);

    let updates = update_io::check_github_update(
        crate::VERSION,
        &update_io::github_api_base_url(),
        REPO,
        &channel,
        skipped.as_deref(),
        github_key.as_deref(),
    )
    .await?;
    if effective_channel(state) != channel || update_install_active(state) {
        return Ok(state.updates.read().expect("updates lock").clone());
    }
    update_io::nuke_update_dir();
    if let Some(available) = &updates.installable {
        update_io::write_available_update(available)?;
    }
    publish_updates(state, &updates);
    Ok(updates)
}

fn publish_updates(state: &AppState, updates: &UpdateCheck) {
    *state.updates.write().expect("updates lock") = updates.clone();
    let _ = state.events_tx.send(super::ConfigEvent::UpdatesChecked {
        updates: updates.clone(),
    });
}

pub fn clear_available_update(state: &AppState) {
    if !update_install_active(state) {
        update_io::nuke_update_dir();
        publish_updates(state, &UpdateCheck::default());
    }
}

pub fn skip_update(state: &AppState, version: &str) {
    if state
        .updates
        .read()
        .expect("updates lock")
        .installable
        .as_ref()
        .is_some_and(|update| update.version == version)
    {
        clear_available_update(state);
    }
}

fn update_install_active(state: &AppState) -> bool {
    if matches!(
        &*state.activity.read().expect("activity lock"),
        super::activity::Activity::Update { .. }
    ) {
        return true;
    }
    package_update_running()
}

fn package_update_running() -> bool {
    let Ok(result) = std::fs::read_to_string(PACKAGE_RESULT) else {
        return false;
    };
    if result.trim() == "starting" && package_helper_start_grace_active() {
        return true;
    }
    if result.trim() != "starting" && result.trim() != "running" {
        return false;
    }
    let active = Command::new("systemctl")
        .args([
            "show",
            "-p",
            "ActiveState",
            "--value",
            "replay-control-package-update.service",
        ])
        .output()
        .is_ok_and(|output| {
            output.status.success()
                && matches!(
                    String::from_utf8_lossy(&output.stdout).trim(),
                    "active" | "activating" | "reloading"
                )
        });
    if !active {
        use std::os::fd::AsRawFd;

        // The helper may finish between the initial read and systemctl show.
        // Share its result lock so an observed ok/failed result wins that race.
        if let Ok(lock) = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(PACKAGE_RESULT_LOCK)
            && unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) } == 0
            && let Ok(current) = std::fs::read_to_string(PACKAGE_RESULT)
        {
            if current.trim() == "starting" && package_helper_start_grace_active() {
                return true;
            }
            if matches!(current.trim(), "starting" | "running") {
                let _ = std::fs::write(
                    PACKAGE_RESULT,
                    "failed:Package update helper stopped without a result. Check the package manager and retry.\n",
                );
            }
        }
    }
    active
}

fn package_helper_start_grace_active() -> bool {
    std::fs::metadata(PACKAGE_RESULT)
        .and_then(|metadata| metadata.modified())
        .and_then(|modified| modified.elapsed().map_err(std::io::Error::other))
        .is_ok_and(|elapsed| elapsed < PACKAGE_HELPER_START_GRACE)
}

pub async fn start_update(
    state: &super::AppState,
    tag: &str,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    if crate::is_container() {
        return Err("Pull the new Replay Control image and recreate the container.".into());
    }
    if crate::is_flatpak() {
        return Err(
            "Download and install the newer Replay Control Flatpak bundle from its GitHub release."
                .into(),
        );
    }
    if std::env::var("REPLAY_CONTROL_DEV_MODE").as_deref() == Ok("1") {
        return Err(
            "A development build is active. Run dev.sh --pi --reset before using Update Now."
                .into(),
        );
    }
    if !update_io::validate_version(tag) || !update_io::can_install_update(crate::VERSION, tag) {
        return Err(format!("Invalid or unsupported update: {tag}").into());
    }

    match tokio::time::timeout(UPDATE_TIMEOUT, start_update_inner(state, tag)).await {
        Ok(result) => result,
        Err(_) => {
            if !package_update_running() {
                update_io::nuke_update_dir();
            }
            Err("Update timed out after 5 minutes".into())
        }
    }
}

async fn start_update_inner(
    state: &super::AppState,
    tag: &str,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use super::activity::{UpdatePhase, UpdateProgress};

    let start_time = std::time::Instant::now();

    // Acquire activity lock.
    let guard = state
        .try_start_activity(super::activity::Activity::Update {
            progress: UpdateProgress {
                phase: UpdatePhase::Downloading,
                downloaded_bytes: 0,
                total_bytes: 0,
                phase_detail: "Resolving download URLs...".to_string(),
                elapsed_secs: 0,
                error: None,
            },
        })
        .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;

    let result = start_update_download(state, tag, &guard, start_time).await;

    match result {
        Ok(()) => {
            state.update_activity(|act| {
                if let super::activity::Activity::Update { progress } = act {
                    progress.phase = UpdatePhase::Restarting;
                    progress.phase_detail = "Restarting service...".to_string();
                    progress.elapsed_secs = start_time.elapsed().as_secs();
                }
            });
            tokio::spawn(async move {
                let mut deadline = tokio::time::Instant::now() + Duration::from_secs(15 * 60);
                loop {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    if let Ok(result) = tokio::fs::read_to_string(PACKAGE_RESULT).await
                        && (result.starts_with("failed:") || result.starts_with("ok:"))
                    {
                        break;
                    }
                    if tokio::time::Instant::now() >= deadline {
                        if !package_update_running() {
                            break;
                        }
                        deadline = tokio::time::Instant::now() + Duration::from_secs(60);
                    }
                }
                drop(guard);
            });
            Ok(())
        }
        Err(e) => {
            let error_msg = e.to_string();
            guard.update(|act| {
                if let super::activity::Activity::Update { progress } = act {
                    progress.phase = UpdatePhase::Failed;
                    progress.phase_detail = error_msg.clone();
                    progress.error = Some(error_msg.clone());
                    progress.elapsed_secs = start_time.elapsed().as_secs();
                }
            });
            if !package_update_running() {
                update_io::nuke_update_dir();
            }
            Err(e)
        }
    }
}

async fn start_update_download(
    state: &super::AppState,
    tag: &str,
    guard: &super::activity::ActivityGuard,
    start_time: std::time::Instant,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let github_key = read_github_api_key(&state.settings);
    let base_url = update_io::github_api_base_url();
    let update_dir = std::path::PathBuf::from(UPDATE_DIR);

    // Acquire file lock (outside update dir, survives nukes).
    let lock_file = std::fs::File::create(UPDATE_LOCK)?;
    use std::os::unix::io::AsRawFd;
    let fd = lock_file.as_raw_fd();
    if unsafe { libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err("Another update is already in progress".into());
    }

    if package_update_running() {
        return Err(
            "A package update is still running. Wait for it to finish before retrying.".into(),
        );
    }

    // Nuke update dir before starting.
    update_io::nuke_update_dir();
    tokio::fs::create_dir(&update_dir).await?;

    let manager = package_manager()?;
    let package_name = package_asset_name(manager, tag)?;
    let assets = update_io::resolve_package_assets(
        &base_url,
        REPO,
        tag,
        &package_name,
        github_key.as_deref(),
    )
    .await?;
    if !effective_channel(state).accepts(&assets.release) {
        return Err("This release is unavailable with the current update preferences.".into());
    }
    start_package_update(
        tag,
        &assets,
        &update_dir,
        guard,
        manager,
        &package_name,
        start_time,
    )
    .await
}

fn package_asset_name(manager: PackageManager, tag: &str) -> Result<String, &'static str> {
    let version = tag.strip_prefix('v').unwrap_or(tag);
    match manager {
        PackageManager::Apt => {
            let arch = match std::env::consts::ARCH {
                "aarch64" => "arm64",
                "x86_64" => "amd64",
                _ => return Err("No Debian package for this architecture"),
            };
            Ok(format!("replay-control_{version}_{arch}.deb"))
        }
        PackageManager::Dnf if cfg!(target_arch = "x86_64") => {
            Ok(format!("replay-control-{version}-1.x86_64.rpm"))
        }
        PackageManager::Dnf => Err("No RPM package for this architecture"),
    }
}

fn package_manager() -> Result<PackageManager, Box<dyn std::error::Error + Send + Sync>> {
    let exe = std::env::current_exe()?;
    let exe_path = exe.to_str().ok_or("Executable path is not valid UTF-8")?;
    if let Ok(output) = Command::new("dpkg-query").args(["-S", exe_path]).output()
        && output.status.success()
    {
        return if dpkg_owns_app(&String::from_utf8_lossy(&output.stdout), exe_path) {
            Ok(PackageManager::Apt)
        } else {
            Err(format!("Another Debian package owns {exe_path}").into())
        };
    }
    if let Ok(output) = Command::new("rpm")
        .args(["-qf", "--queryformat", "%{NAME}", exe_path])
        .output()
        && output.status.success()
    {
        return if String::from_utf8_lossy(&output.stdout).trim() == "replay-control" {
            Ok(PackageManager::Dnf)
        } else {
            Err(format!("Another RPM package owns {exe_path}").into())
        };
    }

    Err("Update Now requires a Replay Control package. Install it from the RePlayOS menu or the release page.".into())
}

fn dpkg_owns_app(output: &str, exe_path: &str) -> bool {
    output.lines().any(|line| {
        line.split_once(": ").is_some_and(|(owner, path)| {
            (owner == "replay-control" || owner.starts_with("replay-control:")) && path == exe_path
        })
    })
}

async fn start_package_update(
    tag: &str,
    assets: &update_io::PackageAssets,
    update_dir: &Path,
    guard: &super::activity::ActivityGuard,
    manager: PackageManager,
    expected_name: &str,
    start_time: std::time::Instant,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use super::activity::UpdatePhase;

    let url = &assets.url;
    let name = url.rsplit('/').next().unwrap_or("");
    let expected_version = tag.strip_prefix('v').unwrap_or(tag);
    if name != expected_name {
        return Err(format!("Unexpected package asset name: {name}").into());
    }
    let checksum = assets.verified_checksum(manager, name).await?;
    let package = update_dir.join(expected_name);
    update_io::download_asset(url, &package, &|bytes| {
        guard.update(|activity| {
            if let super::activity::Activity::Update { progress } = activity {
                progress.phase_detail = expected_name.into();
                progress.total_bytes = assets.size;
                progress.downloaded_bytes = bytes;
                progress.elapsed_secs = start_time.elapsed().as_secs();
            }
        });
    })
    .await?;
    update_io::verify_sha256(&package, &checksum).await?;

    let stat = nix::sys::statvfs::statvfs(update_dir)?;
    let available = stat.blocks_available() as u64 * stat.fragment_size() as u64;
    let required = tokio::fs::metadata(&package)
        .await?
        .len()
        .saturating_mul(5)
        .saturating_add(64 * 1024 * 1024);
    if available < required {
        return Err(format!(
            "Insufficient space for package installation: need {} MB, have {} MB",
            required / 1_048_576,
            available / 1_048_576
        )
        .into());
    }

    let package_path = package.to_str().ok_or("Invalid package path")?;
    match manager {
        PackageManager::Apt => {
            let arch = match std::env::consts::ARCH {
                "aarch64" => "arm64",
                "x86_64" => "amd64",
                _ => return Err("No Debian package for this architecture".into()),
            };
            let deb_version = expected_version.replacen('-', "~", 1);
            for (field, expected) in [
                ("Package", "replay-control"),
                ("Version", deb_version.as_str()),
                ("Architecture", arch),
            ] {
                let metadata = Command::new("dpkg-deb")
                    .args(["--field", package_path, field])
                    .output()?;
                if !metadata.status.success()
                    || String::from_utf8(metadata.stdout)?.trim() != expected
                {
                    return Err(format!("Unexpected Debian package {field}").into());
                }
            }
        }
        PackageManager::Dnf => {
            let metadata = Command::new("rpm")
                .args(["-qp", "--qf", "%{NAME}|%{VERSION}|%{ARCH}", package_path])
                .output()?;
            let rpm_version = expected_version.replacen('-', "~", 1);
            let expected = format!("replay-control|{rpm_version}|x86_64");
            if !metadata.status.success() || String::from_utf8(metadata.stdout)?.trim() != expected
            {
                return Err("Unexpected RPM package metadata".into());
            }
        }
    }

    guard.update(|act| {
        if let super::activity::Activity::Update { progress } = act {
            progress.phase = UpdatePhase::Installing;
            progress.phase_detail = "Installing package...".to_string();
        }
    });
    let result_path = Path::new(PACKAGE_RESULT);
    let _ = std::fs::remove_file(result_path);
    // The helper changes this to `running` after systemd has accepted the
    // transient unit. Until then the in-process activity guard owns the job.
    std::fs::write(result_path, "starting\n")?;
    let helper = match manager {
        PackageManager::Apt => "/usr/lib/replay-control/package-update-deb",
        PackageManager::Dnf => "/usr/lib/replay-control/package-update-rpm",
    };
    let status = Command::new("systemd-run")
        .args([
            "--unit=replay-control-package-update",
            "--collect",
            "--no-block",
            helper,
            package_path,
            expected_version,
        ])
        .status()
        .map_err(|error| {
            let _ = std::fs::write(
                result_path,
                format!("failed:Could not start the package update helper: {error}\n"),
            );
            error
        })?;
    if !status.success() {
        let _ = std::fs::write(
            result_path,
            "failed:Could not start the package update helper\n",
        );
        return Err("Could not start the package update helper".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn package_asset_names_keep_release_version() {
        use super::{PackageManager, package_asset_name};

        let deb_arch = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "amd64"
        };
        assert_eq!(
            package_asset_name(PackageManager::Apt, "v1.3.0-beta.1").unwrap(),
            format!("replay-control_1.3.0-beta.1_{deb_arch}.deb")
        );
        if cfg!(target_arch = "x86_64") {
            assert_eq!(
                package_asset_name(PackageManager::Dnf, "v1.3.0-beta.1").unwrap(),
                "replay-control-1.3.0-beta.1-1.x86_64.rpm"
            );
        }
    }

    #[test]
    fn dpkg_owner_must_be_replay_control() {
        assert!(super::dpkg_owns_app(
            "replay-control: /usr/bin/replay-control-app\n",
            "/usr/bin/replay-control-app"
        ));
        assert!(super::dpkg_owns_app(
            "replay-control:arm64: /usr/bin/replay-control-app\n",
            "/usr/bin/replay-control-app"
        ));
        assert!(!super::dpkg_owns_app(
            "other: /usr/bin/replay-control-app\n",
            "/usr/bin/replay-control-app"
        ));
        assert!(!super::dpkg_owns_app(
            "replay-control: /usr/bin/other\n",
            "/usr/bin/replay-control-app"
        ));
    }
}
