# Package Distribution

Release builds produce `arm64` and `amd64` Debian packages, an `x86_64` Fedora RPM, and an experimental `x86_64` Flatpak alongside `install.sh` and `checksums.sha256`. The Debian and RPM packages own the binary, catalog, site assets, service unit, service/update helpers, and a desktop launcher with its icon. The launcher reads `REPLAY_HTTPS_PORT` from `/etc/default/replay-control`, then uses `xdg-open` or `gio open` to open the local app in the desktop's default browser. Headless installations need no desktop dependency. Settings in `/etc/default/replay-control` and `/etc/replay-control`, plus `/var/lib/replay-control` and storage data, remain outside package ownership. No RePlayOS package or version is declared as a dependency.

The release runner is pinned to Ubuntu 22.04 for a stable cross-compilation baseline. `dpkg-shlibdeps` derives shared-library dependency versions from the linked binary; on cross-build hosts without a usable Debian symbols database, the packager derives the minimum glibc and libgcc symbol versions from the ELF instead. The package additionally requires APT, systemd, curl, util-linux and sqv. RPM dependencies are generated from the ELF binary and the required service/update commands. Debian 13 is the supported package baseline; an older glibc build alone does not establish compatibility with older distributions. The arm64 end-to-end container uses Debian 13, matching the current RePlayOS Pi's userspace, and installs the official RePlayOS frontend `.deb` before testing Replay Control migration.

The service wrapper reads `/etc/default/replay-control` and passes an absolute catalog and site path. Package installs enable HTTPS on port 8443 by default, including standalone hosts; port 8080 points browsers to HTTPS. The package uses `REPLAY_PORT` and `REPLAY_HTTPS_PORT`. Outside RePlayOS, `REPLAY_STORAGE_PATH` optionally preselects a storage root. A selection made in the browser is stored under `/var/lib/replay-control/standalone-storage-path` and takes precedence on later starts. Standalone host settings and databases stay under `/etc/replay-control` and `/var/lib/replay-control` as the selected storage root changes. On RePlayOS, storage always follows `replay.cfg`; a legacy storage override cannot change the host type or selected storage. Package upgrades preserve settings and data. On RePlayOS, `install.sh` installs the arm64 Debian package by default. It verifies the signed release manifest and package checksum, checks package metadata and APT dependency eligibility, and migrates an archive installation by switching its legacy unit only after APT succeeds. For v1 archives using an explicit storage path, the installer copies its host data and settings into the global directories before the packaged service starts. It health-checks the packaged service before deleting legacy application files. Direct APT installation over an archive service unit is refused so the migration cannot be skipped.

A browser storage-folder selector belongs only to standalone packages. Host detection uses `/opt/replay` and is independent of any storage path. The selector routes require a loopback socket peer. Without an initial path, a small HTTPS bootstrap router starts before `AppState`; an unavailable selected mount opens the same selector for recovery. The bootstrap router also serves `/api/version` and `/api/update-result` so the updating page can finish after a restart into recovery; `/settings` redirects to the selector in this state. The setup card then shows storage before metadata. A separate systemd helper persists later storage changes, restarts the service, and restores the previous choice on failure or interruption. It never moves data between roots.

The Leptos server function route hash includes the build's checkout path and can differ across Rust toolchains. The packagers verify that every route called by the browser WASM exists in the native binary; release builds must produce both artifacts from the same checkout path and toolchain.

## Building packages locally

Packages are the standard developer artifact for installation and integration tests. Build the binary, site, and catalog together before packaging. On an x86_64 host with `rpmbuild` and Python 3 installed, create the Fedora RPM with:

```sh
./build.sh amd64
./scripts/package-rpm.sh
```

The result is `replay-control-VERSION-1.x86_64.rpm` in the repository root. On the Ubuntu 22.04 package baseline, `./scripts/package-deb.sh amd64` packages the same build as a Debian package. For arm64, build with `./build.sh aarch64` and package with `./scripts/package-deb.sh arm64` using the cross-toolchain and sysroot described in the release workflow. Both package scripts read the version from `crates/app/Cargo.toml` by default. Release automation passes a version explicitly after checking it against the tag.

`dev.sh --pi` builds the current code with fast development profiles and deploys it on package or archive installations. On a clean Pi it uses `install.sh` once to install a local arm64 development package and initializes `analytics = "false"` only if settings do not exist. Later deploys preserve the user's choice. The built binary, catalog, site, and service wrapper are staged under `/var/lib/replay-control/dev`; a systemd drop-in switches the service to the staged build after transfer. Package-owned files stay intact. A failed start restores the previous build. `dev.sh --pi --reset` removes the development override and returns to the installed service. The wrapper marks development builds with `REPLAY_CONTROL_DEV_MODE=1` to reject Update Now. Package test images initialize the same analytics preference; Pi package validation requires it to be disabled. Use `install.sh --package FILE` to install a prebuilt release package.

On Debian and Fedora, Update Now authenticates the signed checksum manifest with the key installed by the previous package in `/usr/share/replay-control/replay-control.gpg`. Debian uses `sqv` and Fedora uses `gpgv`. Missing keys and invalid signatures stop the update before the package download. Local builds without a public certificate can still be installed manually. After verifying the checksum, package identity, version and architecture, the app launches a separate transient systemd unit. That unit installs via APT or DNF and writes a durable result under `/var/lib/replay-control`. The browser polls the result and running version after the app restarts. Unmanaged binaries cannot replace themselves.

Offline RePlayOS updates do not include Replay Control. Its release cycle remains independent.

## Signed repositories

RC2 releases are paused unless the repository Actions variable `RC2_RELEASES_ENABLED` is `true`. Set it before the release push to main. This gate covers tag creation, manual builds and tag-triggered builds. GitHub Pages and CI run independently.

Set the repository variable `RC_INSIDER_PUBLIC_KEY` to the unpadded base64url public key from the offline Insider issuer. The release workflow embeds this verification key in both server builds. The protected `packages` environment supplies the primary OpenPGP fingerprint in `PACKAGE_SIGNING_FINGERPRINT` and a single base64-encoded, non-interactive signing subkey export in the `PACKAGE_SIGNING_SUBKEY` secret. Keep the primary key offline. The signer rejects primary secret material, unexpected keys and mismatched package identities.

`scripts/sign_packages.py` signs APT release metadata, RPM packages and repository metadata, Flatpak commits and summaries, and the signed checksum manifest. The manifest covers the release files and `repository.sha256`, which lists the entire repository tree. The publisher verifies the pinned fingerprint and both manifests after downloading the signed artifact. Before enabling publication, export the approved public key with `gpg --armor --export "$PACKAGE_SIGNING_FINGERPRINT" > packaging/replay-control.asc` and review it on main. The publishing job requires it to match the release key. Only the public certificate belongs in Git.

For online 2.x installs the target machine checks the public key from the package host against the SHA-256 pinned in the installer, verifies the signed checksum manifest with Debian 13’s `sqv`, checks the selected package and refreshes only the signed APT channel. After the health check it atomically installs `/etc/apt/sources.list.d/replay-control.sources` with the key scoped to that source. The installer refuses to replace a custom source and removes its own source on uninstall. The installer sets the app channel through the packaged binary before activation. A local `--package FILE` preserves both the app channel and repositories.

Run **Package delivery readiness** manually from main once the protected environment is configured. It checks the committed certificate, signs and verifies a temporary challenge, then writes, reads and deletes a random 32-byte object under `readiness/` in the configured bucket. Once the custom domain is active, select **Verify the temporary object through packages.replaycontrol.com** to compare the anonymous HTTPS download with the original before cleanup. Both checks leave release switches unchanged.

The publication job stops before uploading assets unless `PACKAGE_PUBLISH_ENABLED=true`. It needs the environment variables `R2_ENDPOINT`, `R2_BUCKET` and `R2_ACCESS_KEY_ID`, plus the environment secret `R2_SECRET_ACCESS_KEY`. The publisher reads back uploaded R2 objects and verifies the GitHub draft for releases announced on GitHub. It then downloads the active package indexes, setup files, public key, Debian packages and RPMs through `https://packages.replaycontrol.com` and checks their hashes. If a public URL stays stale or unavailable after retries, GitHub keeps the draft and the uploaded repositories remain in place. Rerun the failed publication job with the same signed artifact to recover from a failure after upload. Rebuilding the same version produces different signatures and is rejected.

The early access preference synchronizes with a marked, regular `/etc/apt/sources.list.d/replay-control.sources` or `/etc/yum.repos.d/replay-control.repo`. Save the generated channel template under that canonical name to opt in. Public stays enabled. Early access adds the insiders APT suite or enables the second DNF section. Expiry removes early access while preserving beta consent. The app restores the source if saving settings fails and reconciles it on startup. No package manager runs when switching.

The first publication seeds empty signed APT and DNF indexes for any audience without a finished release. The Insiders Flatpak remote follows the highest finished version from either audience. Betas are explicit downloads and never advance repository indexes or moving image tags.

### Release audiences

In `crates/app/Cargo.toml`, set `audience` under `[package.metadata.release]` to `public`, `insiders` or `testers`. Release automation checks the version before tagging. Keep security fixes public. The release job publishes exact downloads under `https://packages.replaycontrol.com/releases/<version>/`. Testers receive the exact version and use `--version v2.0.0-beta.1` for example. Their GitHub release remains a draft. Their build stays out of the catalog and package indexes. Anyone with the URL can download it.

The publisher uploads and verifies immutable versioned files before updating `updates/releases.json`. This single object contains the catalog payload and its detached OpenPGP signature. Conditional writes protect concurrent publication. The app checks the signature against the embedded certificate on every platform. It reads version, audience, date and notes from the signed payload. GitHub titles have no effect on eligibility. The GitHub link in the changelog is optional.

For an unchanged finished Insider release, run **Promote a finished Insider release** from main with the existing tag. Leave Cargo unchanged for promotion and check the audience again for the next release. The workflow authenticates the original signed manifest and prepared `promotion.tar`, publishes public indexes, advances the verified container image when enabled and updates the existing GitHub release. Promotion re-signs the catalog with the existing signing subkey and reuses the original packages. Alternatively release a newer public version. The workflow refuses to replace a newer public release.

Each channel has separate APT, RPM and Flatpak paths under `packages.replaycontrol.com`. The latest version is indexed. The publisher retains objects from the three most recent releases per channel and preserves shared objects. It writes versioned files before replacing indexes. R2 has no atomic multi-file switch. A failed upload triggers best-effort restoration of every affected index. If the final write times out, the publisher reads the channel history before deciding whether to roll back. If the history cannot be confirmed, or after a hard interruption, check it against the active indexes and signed artifact before retrying.

For offline validation run `tests/package/signing.sh` with the tools listed in the CI signing job and `python3 -m pytest tests/package/test_publication.py` with Moto and boto3. The tests use disposable keys and in-memory S3. The publisher defaults to a local dry run. Release uploads require `--publish`. The separate `--check-bucket` probe writes only its temporary object.

## Desktop Flatpak

The experimental x86_64 Flatpak is a standalone desktop install. It includes the same native server, site, and catalog, but runs as the desktop user and opens the local HTTPS app in the default browser. The server binds only to loopback on ports 18080 and 18443. It uses the user's Flatpak XDG data and config directories for host data and settings; user data tied to a library remains at the selected storage root. The storage selector requests a folder through the desktop file chooser portal, saves the granted path when the root is writable and contains a readable `roms/` directory, and restarts the server within the launcher process. The sandbox grants network access and uses the portal for folder access. **Download Flatpak** links to the selected release bundle. The desktop handles installation.

Install `flatpak` and `appstream-compose`, then run `./build.sh amd64` and `./scripts/package-flatpak.sh`. The script exports the prebuilt files directly and embeds the Flathub runtime source for `org.freedesktop.Platform//25.08`. CI installs the bundle and tests storage recovery, HTTPS, hydration and the update link.

Hugo serves the root installer at `https://replaycontrol.com/install.sh`. The RePlayOS menu can still fetch the same file from main. Until a public RC2 stable release is available, the default install delegates to the checksum-pinned 1.3.2 installer. Automatic discovery runs on the target with Python 3 and `sqv`. Exact versions skip discovery and still verify the signed manifest and package. Outside RePlayOS the default target is a remote Pi. Use `--package` on a Debian workstation for a local install or `--package FILE --ip HOST` to transfer a trusted build to a Pi.

## Configuration variables

The installer reads these variables when invoked:

| Variable | Default | Purpose |
|---|---|---|
| `PI_PASS` | `replayos` | Root password for an SSH installation; equivalent to `--pi-pass`. |
| `REPLAY_PI_ADDR` | Pi discovery | Pi address; equivalent to `--ip`. |
| `REPLAY_CONTROL_VERSION` | `latest` | Release tag, `latest`, or `beta`; equivalent to `--version`. |

The service reads `/etc/default/replay-control` at startup:

| Variable | Default | Purpose |
|---|---|---|
| `REPLAY_PORT` | `8080` | HTTP guidance port when HTTPS is enabled. |
| `REPLAY_HTTPS_PORT` | `8443` | HTTPS app and API port. The desktop launcher and package update health check use this port. |
| `REPLAY_STORAGE_PATH` | Unset | Optional initial storage root for a standalone package. A saved browser choice takes precedence. RePlayOS ignores this value. |
| `REPLAY_CONTROL_IDENTITY_WORKERS` | `2` | Workers for library identity matching; valid range 1–4. |
| `RUST_LOG` | `replay_control_app=info,replay_control_core=info` | Log filter read at service startup. |

`REPLAY_EXTRA_ARGS` is read only while migrating a v1 archive installation, to locate its old data and settings. New service units do not pass it to the app. `REPLAY_CONFIG_PATH` is not an active setting.

## Standalone container

The final image starts from `scratch`. A Debian 13 build stage supplies the dynamic loader, glibc, libm, libgcc, name resolution configuration and trusted CA bundle for each architecture. The release job verifies the signed artifact again and extracts each architecture’s binary, catalog, site and license with `scripts/container-context.sh`. The resulting image runs the server directly as UID/GID 1000. `REPLAY_CONTROL_CONTAINER` selects container update instructions and requires a mount at `/data/storage/roms`. The web storage selector stays disabled. Compose mounts the ROMs read-only and keeps the root filesystem read-only with temporary storage at `/tmp` and `/var/tmp`.

The image has no shell or command-line utilities. LaunchBox streams through the shared Rust HTTP client. Storage statistics use `statvfs`. The native health check validates the local HTTPS certificate and checks the version returned by `/api/version`. Container ports stay fixed at 8443 for HTTPS and 8080 for legacy HTTP. Compose publishes only HTTPS by default and accepts `HTTPS_PORT` for its host port.

Use one persistent `/data` volume per library. It holds settings in `config`, host databases and TLS state in `db`, media and user data in `storage/.replay-control`, and writable favourite and recent markers in `storage/library`. Replacing the ROM mount alone reuses the existing library identity. Mount the NAS share on the host before starting the container.

CI runs the AMD64 and emulated ARM64 smoke tests on isolated networks with a separate Python test container. The runtime files must fit within 6 MiB before adding the app, catalog and site. The HTTPS server drains requests for up to five seconds on SIGTERM. Publication to `ghcr.io/lapastillaroja/replay-control` requires both `PACKAGE_PUBLISH_ENABLED=true` and `CONTAINER_PUBLISH_ENABLED=true` in the protected packages environment. After package publication, Buildx produces a versioned AMD64/ARM64 image and Cosign signs its index digest using GitHub Actions OIDC. The newest finished release gets `insiders`. The newest public finished release gets `latest`. Verify package visibility and anonymous pulls before announcing availability.
