# Auto-Updates

Keep Replay Control up to date directly from the web UI. The update system checks GitHub releases for new versions and handles the full download-install-restart cycle without SSH or manual file transfers.

## Overview

Updates are managed from the **Settings** page under the **Updates** section. The current app version and git commit hash are shown there. The app checks for new releases automatically in the background and displays a banner when an update is available.

## Choosing updates in Replay Control 2

Everyone receives public releases. In **Settings → Updates** you can also choose either or both options.

- **Early access** gives RC Insiders finished releases before their public launch. Activate your [RC Insider code](settings.md) first. If your code expires, public updates continue.
- **Join beta testing** lets you try experimental changes and share feedback. This option appears when there’s a newer beta available to you or you’ve already joined. Installing the [public beta](install.md#replay-control-20-beta) through the beta installer opts you in.

For an Insider beta, turn on both options. Changing your choices checks for updates immediately. Turning either option off keeps your installed version and data. You’ll get the next eligible newer release. If an early release becomes public unchanged, you already have it.

On RePlayOS, Debian and Fedora, Early access also updates any software repository managed by Replay Control. Use **Update Now** to install a beta. Routine system updates only offer finished releases.

On Flatpak and Docker these options control notifications. To change what you install, choose the remote or image on the host. Use an exact version for a beta.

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

When beta testing is off, choose **Show beta releases** to read beta notes. Reading them keeps your update preferences unchanged.

## Install Process

Clicking **Update Now** navigates to a dedicated updating page that shows progress through each phase:

1. **Downloading** -- checks the release signature, downloads the matching package from GitHub and verifies its checksum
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
