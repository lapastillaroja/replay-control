# Auto-Updates

Keep Replay Control up to date directly from the web UI. The update system checks GitHub releases for new versions and handles the full download-install-restart cycle without SSH or manual file transfers.

{{< screenshot "update-banner-mobile.png" "Update banner with channel selector" >}}

## Overview

Updates are managed from the **Settings** page under the **Updates** section. The current app version and git commit hash are shown there. The app checks for new releases automatically in the background and displays a banner when an update is available.

## Update Channels

Choose between two release channels:

- **Stable** offers only newer stable releases.
- **Beta** offers the newest eligible release, including both betas and stable versions. For example, after 2.0.0-beta.1 you can receive 2.0.0-beta.2 and then 2.0.0.

The [2.0 beta installer](install.md#replay-control-20-beta) will select Beta for you when it becomes available. Changing channels in Settings triggers an immediate check. Switching to Stable while running a beta keeps your current version until a newer stable release is available. You don’t need to reinstall or restart.

On RePlayOS, the same choice controls system updates for Replay Control. This also works on Debian and Fedora when you use a repository managed by Replay Control. If you installed a downloaded package without adding a repository, use **Update Now**. Custom repositories stay untouched.

On Flatpak and Docker, the selector controls update notices. To change automatic updates, switch your Flatpak remote or the image tag on the host. The beta remote and the `beta` image tag both follow newer stable releases too.

## Automatic Checks

The app checks for updates automatically:

- **60 seconds after startup** -- first check after the service starts
- **Every 24 hours** -- periodic background checks

No action is needed -- if an update is available, a banner appears on the Settings page.

## Manual Check

Click **Check for Updates** to check immediately. The button shows a loading state while the check runs, and displays "Up to date" or an update banner with the result.

## Update Banner

When a new version is available, the banner shows the version number, a **What's new** changelog, and two actions:

- **Update Now** -- starts the download and install process
- **Skip this version** -- dismisses this specific version; it won't appear again unless a newer version is released

In Docker, the banner shows [container update instructions](install.md#docker-compose). The image tag controls which version you install.

On Flatpak, choose **Download Flatpak** to get the selected version. Close Replay Control and open the downloaded bundle with your desktop installer.

### What's new

The banner lists the release notes for **newer releases**, newest first -- not just the latest -- so you can see everything an update brings before installing it. Each version is collapsible (the newest is expanded); a link to the full release on GitHub is available under each one if you want it.

On the **Stable** channel, beta (pre-release) versions are hidden by default; tick **Show beta releases** to read them too. They stay informational -- Update Now still installs the latest stable version. On the **Beta** channel, both stable and beta releases are shown.

## Install Process

Clicking **Update Now** navigates to a dedicated updating page that shows progress through each phase:

1. **Downloading** -- downloads the matching package from GitHub and verifies its checksum
2. **Installing** -- installs the new Replay Control release
3. **Restarting** -- restarts the service
4. **Reloading** -- the browser reconnects and shows the result

The entire process is protected by a 5-minute timeout. If something goes wrong, temporary update files are cleaned up automatically.

Any tabs you had open during the update will pick up the new version on their own, no manual refresh or cache clear needed.

Your settings and library data remain in place during updates.

## GitHub API Key

GitHub's public API allows 60 requests per hour. If you check frequently or share a network with other GitHub API consumers, you may hit this limit.

To increase the limit to 5,000 requests per hour, add a GitHub personal access token:

1. Navigate to **Settings** > **GitHub API Key**
2. Enter a token (no special scopes required -- public repo access is sufficient)
3. The token is used for both update checks and metadata downloads
