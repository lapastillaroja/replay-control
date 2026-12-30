# Contributing

Replay Control is a personal project — I built it for my own retro gaming setup and share it because others might find it useful too. Contributions are welcome! That said, I reserve the right to decline pull requests or feature suggestions that don't align with the project's direction. If you're thinking about a large change, open an issue first so we can discuss it.

## Prerequisites

- **Rust** (stable) via [rustup](https://rustup.rs/)
- **wasm-bindgen-cli** must match `Cargo.lock`. From the repository root, run `cargo install --locked "wasm-bindgen-cli@$(scripts/wasm-bindgen-version.sh)"` after a version change.
- **mold** (fast linker): `sudo dnf install mold` (Fedora) / `sudo apt install mold` (Debian/Ubuntu)
- **brotli** (release builds pre-compress the WASM with it; `build.sh` fails if it's missing): `sudo dnf install brotli` / `sudo apt install brotli`
- **Binaryen** provides `wasm-opt`. Use [version 132](https://github.com/WebAssembly/binaryen/releases/tag/version_132) as in CI. The Ubuntu 22.04 package can produce a bundle that fails during browser startup.
- **Rust targets**:
  ```
  rustup target add wasm32-unknown-unknown
  rustup target add aarch64-unknown-linux-gnu   # only for Pi cross-compilation
  ```

### Cross-compilation (for deploying to Pi)

The server binary must be compiled for aarch64 to run on RePlayOS (Raspberry Pi).

**Fedora:**
```
sudo dnf install gcc-aarch64-linux-gnu
```

**Ubuntu / Debian:**
```
sudo apt install gcc-aarch64-linux-gnu
```

**macOS:**
```
brew install aarch64-unknown-linux-gnu
```

The Cargo linker config is already set up in `.cargo/config.toml`.


## Building

RePlayOS uses the arm64 Debian package for installation and updates. The installer also migrates 1.x archive installs.

### Release audience

When bumping the version in `crates/app/Cargo.toml`, check `audience` under `[package.metadata.release]`. It stays in effect until changed. Use `public` for general availability. Use `insiders` for early access or `testers` for an invitation-only beta announcement. Release-plz creates the tag. See [release audiences and promotion](docs/architecture/package-distribution.md#release-audiences).

### Build release artifacts

```bash
./build.sh              # x86_64
./build.sh aarch64      # Cross-compile for Pi
```

Produces a server binary and site assets at `target/site/`.

### Build packages

On an x86_64 machine with `rpmbuild` installed, build the Fedora RPM from the current Cargo version:

```bash
./build.sh amd64
./scripts/package-rpm.sh
```

The RPM is written to the repository root. On the Ubuntu 22.04 package baseline, run `./scripts/package-deb.sh amd64` after the same build to create the Debian package. For the Pi's arm64 package, run `./build.sh aarch64` and `./scripts/package-deb.sh arm64` with the cross-toolchain installed. See [Package Distribution](docs/architecture/package-distribution.md#building-packages-locally) for the compatibility baseline and release packaging flow.

For an experimental standalone desktop Flatpak on x86_64, install `flatpak` and `appstream-compose`, then run:

```bash
./build.sh amd64
./scripts/package-flatpak.sh
flatpak install --user ./replay-control-VERSION-x86_64.flatpak
```

The Flatpak needs the `org.freedesktop.Platform//25.08` runtime and a desktop file chooser portal. Its app data stays in the user's Flatpak data directory, and the selected storage folder must contain `roms/`.
Run `RUN_BROWSER_E2E=1 python3 tests/package/flatpak_smoke.py` with Playwright installed from a disposable account after installation to exercise HTTPS, storage switching, restart, and the home page. Normal CI runs this test; test the native folder chooser separately in a desktop session.

### Build the standalone container

From a matching local Debian package, stage the runtime files in a new directory and build the image. The build context contains no source checkout or credentials.

```sh
context=$(mktemp -d)
scripts/container-context.sh "$context/image" replay-control_VERSION_amd64.deb
docker build --build-arg TARGETARCH=amd64 -t replay-control:local "$context/image"
python3 tests/package/container_smoke.py replay-control:local
```

Substitute the package filename. For a fast native test package run `./dev.sh --build-only` then `scripts/package-deb.sh --dev "${CARGO_TARGET_DIR:-target}/dev-fast/replay-control-app" .`. For Podman, build with `podman build --format docker` and set `CONTAINER_ENGINE=podman` for the test. For a local Compose run, replace the example image with your local tag and use `docker compose up -d --pull never`.

### Development build

```bash
./dev.sh --pi
./dev.sh --build-only
```

Both commands build WASM (`wasm-dev-fast`) and the SSR server (`dev-fast`). The first deploys the latest build to the Pi; the second makes native artifacts for local or container tests without deploying.

Set `REPLAY_DEV_WASM_PROFILE=wasm-dev` and/or `REPLAY_DEV_SERVER_PROFILE=dev` when smaller dev artifacts are more important than rebuild latency.


## Running Locally

```bash
# Build fast local artifacts, then run the server
./dev.sh --build-only
./target/dev-fast/replay-control-app --storage-path /path/to/roms --site-root target/site

# Or run a release build manually
./build.sh
./target/release/replay-control-app --storage-path /path/to/roms --site-root target/site
```

The storage path should point to a directory with ROMs organized by system (e.g., `roms/Nintendo - Super Nintendo Entertainment System/`).


## Running Tests

The test layers are independent and run from the repo root.

```bash
# 1. Rust tests (unit + in-process integration). Fastest. ~1100 tests.
cargo test --features ssr
cargo test -p replay-control-core-server --all-features

# 2. Container HTTP smoke. Boots the app inside a network-isolated
#    podman/docker container and runs HTTP-level assertions with curl.
./build.sh
cargo run -p generate-test-fixtures
./tests/integration/run.sh

# 3. Container Playwright (the same suite CI runs in `e2e`). Boots the
#    Containerfile.replayos image with a mock GitHub server attached and
#    drives the e2e pytest suite against it. This is the recommended
#    way to reproduce CI failures locally.
./tests/container/run.sh
# To re-use an existing build: SKIP_BUILD=1 ./tests/container/run.sh
# To force docker on a podman host: CONTAINER_ENGINE=docker ./tests/container/run.sh

# 4. Browser e2e (Playwright) against a live target on the LAN — the Pi
#    or a localhost dev server. ~60 tests across page-health,
#    response-cache, auto-update, and the corruption banner. One-time
#    setup uses a venv because system Pythons block plain `pip install`
#    under PEP 668:
python3 -m venv tests/e2e/.venv
tests/e2e/.venv/bin/pip install playwright pytest pytest-timeout
tests/e2e/.venv/bin/playwright install chromium
# Then run:
PI_IP=192.168.10.30 tests/e2e/.venv/bin/python -m pytest tests/e2e/ -v --timeout=180

# 5. Installed-package integration (Debian 13 and Fedora 42 containers).
#    Build the packages first; see "Build packages" above.
tests/package/run-debian.sh amd64 replay-control_VERSION_amd64.deb
tests/package/run-fedora.sh x86_64 replay-control-VERSION-1.x86_64.rpm
```

Useful subsets:

```bash
# Only the corruption-recovery suite (Rust):
cargo test --features ssr --test corruption_tests

# Only the DbPool property tests (locks in the WAL-unlink regression):
cargo test --features ssr -p replay-control-core-server --lib db_pool

# Only the e2e corruption-banner test (stops + restarts the service on
# the target — run on a Pi you're OK with seeing a 30 s blip):
PI_IP=192.168.10.30 tests/e2e/.venv/bin/python -m pytest \
    tests/e2e/test_corruption_banner.py -v
```

E2e against a local dev server (page-health and response-cache only —
the corruption-banner test needs SSH/docker to clobber DB files):

```bash
APP_URL=http://localhost:8091 tests/e2e/.venv/bin/python -m pytest \
    tests/e2e/test_page_health.py tests/e2e/test_response_cache.py -v
```

(Or `source tests/e2e/.venv/bin/activate` once per shell to drop the
prefix; `deactivate` to leave.)

When adding new behaviour, add unit/integration tests in-tree and an e2e
test only for cross-layer flows (SSE push → DOM signal → user action).
Match the existing pattern: write a *content-survival* assertion when
the fix touches data — flag-flip-only tests pass even if the underlying
work is no-oped.


## Deploying to Pi

### Fast iteration (recommended)

```bash
# Single deploy (fast dev profile, cross-compiled for aarch64)
./dev.sh --pi [IP]
```

If no IP is specified, defaults to `replay.local`.
This command builds the latest code and deploys it over an archive or Debian package installation. On a clean Pi it builds an arm64 development package and calls `install.sh` once to set up the service. Development artifacts live outside package-owned paths; `./dev.sh --pi --reset` returns to the installed build. To install a prebuilt package instead, use `bash install.sh --package ./replay-control_VERSION_arm64.deb --ip [IP]`.

For profiling, use `./dev.sh --pi [IP] --release`. This runs the release build with the existing catalog and deploys the optimized assets through the same reversible override. Set `PI_KNOWN_HOSTS` to a verified SSH known-hosts file to pin the Pi key.

### Release deploy

```bash
./build.sh aarch64
./scripts/package-deb.sh arm64
bash install.sh --package "replay-control_$(bash scripts/app-version.sh)_arm64.deb" --ip replay.local
```


## RC Insider codes

Release builds read the GitHub Actions repository variable `RC_INSIDER_PUBLIC_KEY`. Without a public key, signed codes cannot activate Insider access. The private signing key stays offline.

A replacement post does not revoke an earlier code. Each device verifies its code offline until expiry. Debug fixtures using `REPLAY_CONTROL_DEV_ROOT` enable Insider features for testing.

## Project Structure

The [workspace](Cargo.toml) discovers Rust packages under `crates/*`. Run Cargo commands from the repository root and select a package by name, for example `cargo test -p replay-control-core`.

- `crates/core/` shares domain logic and types between native and WebAssembly builds.
- `crates/core-server/` handles SQLite, files, networking and device access.
- `crates/app/` uses `ssr` for the server and `hydrate` for the browser.
- `crates/build-catalog/` and `crates/generate-test-fixtures/` build the catalog and test data.
- `crates/libretro/` has its own workspace, lockfile and release profile.

## Pull Requests

Pull requests are welcome for bug fixes, documentation improvements, and small enhancements. For larger features, please open an issue first — the maintainer may have different plans or may prefer a different approach.

For pure metadata contributions (descriptions, box art links, manuals for games not covered by upstream sources like No-Intro / TheGamesDB / MAME / LaunchBox — e.g. AmigaVision, aftermarket ROMs, homebrew compilations), no Rust changes are needed. See [Contributing community metadata](docs/contributing/community-metadata.md) for the JSON schema and submission flow.

- Describe what changed and why
- Test on Pi if possible (or note if you haven't)
- Follow [Conventional Commits](https://www.conventionalcommits.org/):
  ```
  feat: add region preference setting
  fix: resolve hydration warnings on games page
  refactor: rename rom_cache -> game_library
  docs: update metadata design doc
  ```
- See [AI_POLICY.md](AI_POLICY.md) for guidelines on AI-assisted contributions

### Integration checklist (adapting a feature from elsewhere)

CI does not run automatically on PRs from forks (GitHub requires a maintainer
to approve the workflow run first), so none of this is caught by a green
check — it only surfaces in manual review or on a real device. If you're
porting a feature from another branch/fork/codebase, verify before opening
the PR:

- **Server functions are registered.** This repo calls
  `server_fn::axum::register_explicit::<...>()` for every `#[server]` fn in
  `main.rs` — inventory auto-registration doesn't work when the functions
  live in a library crate. A new fn that's only defined but never listed
  there 404s at runtime even though it compiles clean.
- **Auth role is set.** `is_user_server_function` in `api/mod.rs` is an
  allowlist — anything not listed defaults to Admin-only. If the feature is
  meant for a normal Net Control user, add its fn names there or it 403s.
- **CSS uses this repo's design tokens**, not a source repo's. Check
  `style/*.css` for the actual custom properties (`--surface`, `--text`,
  `--border`, `--error`, `--accent`, ...) before writing new rules — a
  `var(--card-bg)` or `--accent-color` copied from elsewhere resolves to
  nothing and silently renders unstyled, especially visible on dark skins.
- **DB naming matches convention**: singular table names
  (`game_manual_resource`, `game_resource_link`, not `game_notes`), and no
  `updated_at`/timestamp columns unless something actually reads them.
- **Errors are surfaced, not swallowed.** Avoid `let _ = fallible_call()` on
  save/mutate paths — show the same error state the other detail-page
  sections use.
- **Tests + CHANGELOG** — a round-trip test following the existing
  `server_fn_tests.rs` pattern, and an entry under Unreleased.

This list grew out of real review rounds where a ported PR looked complete
but didn't work at all on a real device. Going through it before requesting
review saves a round trip for both sides.

### Faster builds (optional)

Install [sccache](https://github.com/mozilla/sccache) for compilation caching. `dev.sh` auto-detects and uses it when available:

```
cargo binstall sccache
```

To clear all caches (cargo + sccache):
```bash
./dev.sh --clean
```

## Development Tips

- Always rebuild both WASM and server after changing shared types (`types.rs`, `server_fns.rs`). Stale WASM causes hydration failures.
- If `cargo clean -p replay-control-app` doesn't pick up changes, delete `target/wasm32-unknown-unknown/release/deps/replay_control_app*` manually.
- Server functions from `replay-control-core` need explicit registration in `main.rs` — the linker strips them otherwise.
- The app auto-detects storage at `/media/sd`, `/media/usb`, `/media/nfs`, or falls back to `--storage-path`.
