# Installation

Replay Control requires RePlayOS 2.2.19 or newer on a Raspberry Pi. You can install it from the Pi or from another computer on the same network.

## Install the beta

For the stable release, choose **Install Replay Control** in the RePlayOS menu. While 2.0 is in beta, that installs 1.3.2.

To try 2.0, run one of the commands below. **Keep your existing installation.** The installer migrates your settings and library and selects the Beta channel for future updates. Replay Control 1.x cannot install the 2.0 beta through Update Now.

## Install on the Pi

On Windows 10+, macOS, or Linux, open PowerShell, Terminal, or another shell and connect to the Pi:

```sh
ssh root@replay.local
# default password: replayos
```

If SSH asks whether to trust the host, type `yes`. Your password will not appear while you type it. Once the Pi shell opens, run:

```sh
curl -fsSL \
  https://raw.githubusercontent.com/lapastillaroja/replay-control/main/install.sh |
  bash -s -- --version beta
```

When installation finishes, open **https://replay.local:8443** in your browser. Approve the certificate exception on your first visit.

If `replay.local` does not work, use the Pi's IP address for SSH and the browser. You can find it in your router's connected devices list.

## Install from another computer

On Linux or macOS, the installer can connect to the Pi for you. Run this on a computer on the same network:

```sh
curl -fsSL \
  https://raw.githubusercontent.com/lapastillaroja/replay-control/main/install.sh |
  bash -s -- --version beta
```

It uses the Pi's root password, which is `replayos` on a fresh RePlayOS image. If the Pi's name cannot be found, provide its IP address:

```sh
curl -fsSL \
  https://raw.githubusercontent.com/lapastillaroja/replay-control/main/install.sh |
  bash -s -- --version beta --ip 192.168.1.50
```

On Windows, use the SSH steps above from PowerShell or Windows Terminal.

## Update

Use **Settings > Updates > Update Now** in Replay Control, or run the installation command again. Replay Control updates independently of RePlayOS. Your settings and game library are preserved.

On Debian and RePlayOS, the online installer also sets up signed APT updates. To update just Replay Control as root, run:

```sh
apt update
apt install --only-upgrade replay-control
```

Switch between **Beta** and **Stable** in [Settings → Updates](updates.md). Beta includes newer stable releases. Switching to Stable keeps your installed beta until a newer stable release arrives.

## Remove

To remove Replay Control while keeping its settings and library data, connect to the Pi:

```sh
ssh root@replay.local
# default password: replayos
```

Then run:

```sh
curl -fsSL \
  https://raw.githubusercontent.com/lapastillaroja/replay-control/main/install.sh |
  bash -s -- --uninstall
```

**Purge deletes your Replay Control settings, library databases, and downloaded media.** You will lose app preferences and library data, and Replay Control will need to rebuild or download that data if you reinstall it. Your ROMs, saves, captures, and BIOS files are kept. If you need the Replay Control data later, back it up before running:

```sh
curl -fsSL \
  https://raw.githubusercontent.com/lapastillaroja/replay-control/main/install.sh |
  bash -s -- --purge
```

Purge skips NFS shares so other devices can keep using their shared data. The installer lists the paths it will delete and asks you to confirm. For an unattended purge, add `--yes` to skip that prompt.

## Other options

Use `--version VERSION` to install a specific release, `--pi-pass PASSWORD` if you changed the Pi password, or `--dry-run` to preview the install. Add these after `bash -s --` in the commands above.

## Standalone use

Replay Control can run without RePlayOS on **Debian 13 (amd64 or arm64)** and **Fedora 42 (x86_64)**. Standalone mode is **work in progress and unsupported**.

Download the package for your system from a [Replay Control release](https://github.com/lapastillaroja/replay-control/releases), then install the downloaded file:

```sh
# Debian 13: use the amd64 or arm64 .deb for your computer
sudo apt install ./replay-control_VERSION_ARCH.deb

# Fedora 42, x86_64
sudo dnf install ./replay-control-VERSION-1.x86_64.rpm
```

Replace the example filename with the exact file you downloaded. Open **https://localhost:8443** on that computer. On first use, choose the folder that contains your `roms/` directory. You can change it later in **Settings > Library & Games > Storage location**. The package also adds a Replay Control shortcut to desktop application menus.

To remove a standalone install, run `sudo apt remove replay-control` on Debian or `sudo dnf remove replay-control` on Fedora. Your settings and library data remain available for a later reinstall.

An experimental **x86_64 Flatpak** is also available for desktop Linux systems with Flatpak installed. Download the `.flatpak` bundle from a Replay Control release and install it with:

```sh
flatpak install --user ./replay-control-VERSION-x86_64.flatpak
```

Launch **Replay Control** from your application menu. It opens **https://localhost:18443** and asks you to choose a folder containing `roms/` with your desktop's folder picker. Approve the local certificate warning on first use. You can choose a different folder later in Settings. To update, choose **Download Flatpak** in Settings → Updates, close Replay Control and install the downloaded bundle. Standalone Flatpak use is work in progress and unsupported.

To remove the Flatpak, run `flatpak uninstall --user io.github.lapastillaroja.ReplayControl`.

### Docker Compose

The experimental standalone image runs on **AMD64 and ARM64**. It browses your games without installing RePlayOS. It cannot launch games on a TV or change Pi settings.

**Standalone mode has no sign-in.** The example only accepts connections from the Docker host. On a remote server, use an SSH tunnel such as `ssh -N -L 8443:127.0.0.1:8443 user@server`. Keep the port off the public internet.

Once the beta image is published, save the [Compose example](https://github.com/lapastillaroja/replay-control/blob/main/packaging/docker/compose.yaml) as `compose.yaml` in a new directory. In that directory, set the absolute path to your **roms folder itself**. Its immediate subfolders should be systems such as `sega_smd`. The container runs as user 1000 and needs read access to the games.

```sh
echo 'ROM_DIR=/mnt/retrogaming/roms' > .env
docker compose up -d
```

Open **https://localhost:8443** and review the self-signed certificate warning. If port 8443 is busy, add `HTTPS_PORT=9443` to `.env`, run `docker compose up -d` again and open **https://localhost:9443**. Adjust both ports in the SSH tunnel if you use one. The optional legacy HTTP port is disabled in the example. Uncomment its mapping and set `HTTP_PORT` to customize it. Its guidance page always links to HTTPS on port 8443.

The ROM folder is mounted read-only. Existing files there stay untouched. Replay Control keeps its own favourites, playlists, settings, metadata and library index in the `replay-data` volume. Use a separate Compose project and volume for each library. For network shares, rescan after changing games on another computer.

To update, run these commands in the same directory:

```sh
docker compose pull
docker compose up -d
```

The example tracks `beta`, including newer stable releases. Use a version tag such as `2.0.0-beta.1` to stay on one release. The `latest` tag will track stable releases. The channel in Settings only affects update notices.

Run `docker compose down` to stop and remove the container while keeping your data. **Adding `-v` deletes the data volume**, including your favourites and playlists.

### Rootless Podman

Run this as your normal user. Replace the example path with your `roms` directory. The user mapping lets the container read games that only your account can access.

```sh
podman run -d --name replay-control \
  --userns=keep-id:uid=1000,gid=1000 \
  --read-only --cap-drop=all --security-opt=no-new-privileges \
  --tmpfs /tmp --tmpfs /var/tmp \
  -p 127.0.0.1:8443:8443 \
  -v replay-data:/data \
  -v /mnt/retrogaming/roms:/data/storage/roms:ro \
  ghcr.io/lapastillaroja/replay-control:beta
```

To change the host port, replace the mapping with `-p 127.0.0.1:9443:8443`. On SELinux systems, make sure the directory permits container access. For a dedicated local ROM folder, `:ro,Z` gives the container a private label. This relabels the host files and can disrupt other applications that share the folder.

To update, run `podman pull ghcr.io/lapastillaroja/replay-control:beta`, then `podman rm -f replay-control` and repeat the run command with the same data volume.
