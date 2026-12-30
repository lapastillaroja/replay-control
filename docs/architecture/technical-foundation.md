# Technical Foundation

The core technical stack and infrastructure that powers Replay Control. For performance-specific design decisions, see [Design Decisions](design-decisions.md).

## Host and Storage

Host identity is detected once at startup from `/opt/replay` and sent to the browser as `HostKind` (`device` or `standalone`). It controls RePlayOS-only features. Storage is resolved separately: RePlayOS follows the active storage in `/media/sd/config/replay.cfg`; standalone uses a selected folder containing `roms/`. An explicit storage path cannot change the host identity.

On standalone packages, a saved browser choice takes precedence over `REPLAY_STORAGE_PATH`, which optionally preconfigures the first path. Without a path, the package serves the local storage selector before creating `AppState`. Direct binary runs require a path. Package ownership is checked separately by the updater to select APT or DNF. Unmanaged builds cannot update in place.

The standalone storage ID combines the filesystem identity with the canonical selected folder path, so separate folders on one disk have separate host-side `library.db` indexes. The ID is persisted in each folder's `.replay-control/storage-id`, which keeps it stable after a move. Legacy standalone IDs derived only from the filesystem are replaced on first use; their indexes are rebuilt from ROMs while `user_data.db` and media stay in the selected folder. RePlayOS storage IDs retain their filesystem-based derivation.

## Crates

The Rust 2024 workspace under `crates/` contains the app, two libraries and two command-line tools. The libretro core has a separate workspace and release profile.

### replay-control-core (pure library)

Pure Rust library compiled for both native (SSR) and `wasm32-unknown-unknown` (hydrate). Zero I/O dependencies — no `rusqlite`, `tokio`, `reqwest`, `std::fs`, `std::process`, `deadpool`, or `quick-xml`. Contains:

- **Pure domain types**: ROM filename parsing (`rom_tags`), title normalization (`title_utils`), developer/genre canonicalization, search scoring, semver-based update detection, locale
- **Pure reference data**: systems catalog (`platform::systems`), skin palettes, `DatePrecision` enum
- **Error types**: shared error enum (`error::Error`)

This crate is the default home for new code. If code touches SQLite, fs, HTTP, or a process, it belongs in `replay-control-core-server` instead.

### replay-control-core-server (native library)

Server-only native implementation. Compiled for native targets only (never wasm). Pulls `rusqlite`, `deadpool`, `tokio`, `reqwest`, and optional `quick-xml` for metadata-library tooling. Contains:

- **DbPool**: generic `deadpool` wrapper with read/write pools, journal mode detection, internal `WriteGate` (auto-activated on DELETE-mode pools only), `try_read`/`try_write` returning typed `DbError`, and atomic lifecycle (`reset_to_empty`, `replace_with_file`, drained `close`/`reopen`). App constructs `library_pool`, `external_metadata_pool`, and `user_data_pool` on top, sized 3 / 2 / 1 readers respectively.
- **Catalog pool**: async read-only `deadpool` pool for the bundled `catalog.sqlite` (game databases, arcade DB, series DB)
- **Game DB queries**: native SQL lookups for arcade/console metadata, display name resolution, release dates
- **Library scanning + uploads**: ROM discovery, favorites/recents I/O, hashing, disc-group detection, `roms::write_rom` for upload writes
- **Metadata pipeline**: LaunchBox XML parsing (`launchbox::run_bulk_import` bridges sync XML parsing to the async pool, `import_launchbox_aliases` writes the alias table), thumbnail manifest download, image resolution, library DB writes, `thumbnails::update_image_paths_from_disk`
- **Update I/O**: GitHub release polling (`update::check_github_update`), asset download (`update::download_asset`), and `available.json` filesystem helpers
- **Platform adapters**: `/proc/mounts` filesystem detection, `df` disk usage, storage location detection
- **HTTP client**: `reqwest`-backed helpers for RePlayOS API, updates, metadata downloads, and remote media
- **Settings store**: `replay.cfg` / `settings.cfg` readers and app-settings writers. RePlayOS-facing Wi-Fi, NFS, RetroAchievements, launch, and player commands go through the RePlayOS API. The remaining direct `replay.cfg` write is assisted Net Control setup, which enables the API flag before a token exists.
- **Launch**: validates local ROM existence, then asks RePlayOS to launch through the official API
- **Test utilities**: `test_utils` module with shared fixtures (`build_library_pool`, `mock_replay_api`, `refused_replay_api`) used by both inline `#[cfg(test)]` modules and any `tests/*.rs` integration tests

Re-exports `replay-control-core`'s pure types at each matching module level (e.g. `replay_control_core_server::arcade_db::ArcadeGameInfo` resolves via `pub use replay_control_core::arcade_db::*`), so SSR callers have a single import path for both type and native fn.

Feature-gated: the `library` feature enables `quick-xml` and `chd` (LaunchBox XML parsing, disc-image hashing) and gates the library modules' test suite — run core-server tests with `--all-features` (as CI does) or the `library`-gated tests are silently skipped. The `library_report` bin requires `library`.

### replay-control-app (web application)

Leptos 0.8 SSR + WASM hydration app built on Axum. Depends on `replay-control-core` unconditionally (both SSR and hydrate builds) and on `replay-control-core-server` only when the `ssr` feature is active. Contains:

- **Server functions**: ~70 registered server functions for all UI data needs
- **API layer** (`src/api/`): `AppState` (owns the `DbPool` instances + activity broadcast), background pipeline + filesystem watchers, activity system, durable library population (`api/library/`), thin Axum handlers (upload, recents, favorites, etc.). Pure I/O — pool wrappers, update HTTP, ROM writes, pipeline cores — lives in core-server.
- **Pages** (`src/pages/`): home, system browser, game detail, favorites, settings, metadata management, search
- **Components** (`src/components/`): reusable UI components (hero cards, game rows, skeleton loaders, modals)
- **Internationalization**: runtime i18n with locale-keyed translation strings
- **App-only types** (`src/types.rs`): `Activity`, phase/progress types for the SSE stream. Wire types that cross server-function boundaries are imported directly from `replay-control-core` — no mirror layer.

### replay-control-libretro (TV display core)

Standalone cdylib (not in the workspace) that implements the libretro API. Runs as a RetroArch core on the TV, fetching game detail data from the companion app's HTTP API via `minreq`. Renders box art using the `png` crate. Lightweight by design -- no web framework, no SQLite.

## Key File Paths

| Concern | Path |
|---------|------|
| App entry point | `crates/app/src/main.rs` |
| AppState (owns pool instances) | `crates/app/src/api/mod.rs` |
| DbPool / SqliteManager | `crates/core-server/src/db_pool.rs` |
| Storage id (`<kind>-<8 hex>`) | `crates/core/src/storage_id.rs` |
| Central data dir resolver | `crates/core-server/src/data_dir.rs` |
| Background pipeline + watchers | `crates/app/src/api/background/mod.rs` |
| Update polling + asset download (HTTP/fs) | `crates/core-server/src/update.rs` |
| Activity system | `crates/app/src/api/activity.rs` |
| App-side enrichment orchestration | `crates/app/src/api/library/enrichment.rs` |
| Image resolution | `crates/core-server/src/library/thumbnails/resolution.rs` |
| DB schema | `crates/core-server/src/library/db/mod.rs` |
| User data DB | `crates/core-server/src/user_data/db.rs` |
| Catalog pool | `crates/core-server/src/catalog_pool.rs` |
| ROM tag parsing | `crates/core/src/game/rom_tags.rs` |
| Image matching | `crates/core-server/src/library/thumbnails/matching.rs` |
| HTTP client | `crates/core-server/src/http.rs` |
| Shared test fixtures | `crates/core-server/src/test_utils.rs` |

## Stack

**Leptos 0.8 SSR with WASM hydration** — the server renders full HTML pages on the Pi, then the browser hydrates with a lightweight WASM bundle for client-side interactivity. Six compilation profiles handle the dual-target build:

| Environment | SSR Server | WASM Client |
|-------------|-----------|-------------|
| Fast dev (`dev.sh --pi` or `--build-only`) | `dev-fast` (opt 0) | `wasm-dev-fast` (opt 0) |
| Debug / compact dev | `dev` (opt 1) | `wasm-dev` (opt "s") |
| Prod | `release` (opt 3, thin LTO) | `wasm-release` (opt "z", fat LTO) |

The entire app compiles to a single binary — no Node.js runtime, no separate build tools at deployment time. Static assets (CSS, service worker, manifest) are embedded in the binary via `include_str!`; larger assets (WASM bundle, icons) are served from disk.

**Axum** serves HTTP, SSE, and the REST API. ~70 server functions are registered explicitly (see [Server Functions](server-functions.md) for why).

## Streaming SSR and Skeleton Loaders

Pages use Leptos `Resource::new_blocking` for critical-path data (page structure loads immediately) and `Resource::new` for slower data (recommendations, recents). Non-blocking resources render with `<Suspense>` skeleton fallbacks — the page shell streams immediately, then content fills in progressively. See [Server Functions](server-functions.md) for the resource patterns and nesting rules.

## Bundled Game Databases

~34K console ROMs across 20+ systems (No-Intro + TheGamesDB + libretro-database) and broad arcade metadata (MAME 0.289 + MAME 2003+ + FBNeo + Flycast/Naomi/Atomiswave) are baked into a read-only `catalog.sqlite` shipped alongside the binary. The catalog pool serves SQL lookups from ROM filename stem or CRC32 hash to canonical game data (title, year, genre, developer, players) with no filesystem access beyond the `mmap`-ed catalog file.

The metadata download converts the [RePlayOS ScummVM game ID table](https://www.replayos.com/scummvm_db/) into a validated offline snapshot. The catalog builder indexes the qualified IDs and unique short IDs in `scummvm_name`. Scans include resolved names in the fingerprints for ScummVM and Native Games, so a new title refreshes the affected library without forcing a global rescan.

For arcade ROMs the catalog stores **one row per (rom_name, source)** so each upstream's curation is preserved; the runtime merges fields per system using `arcade_source_priority`. See [Database Schema](database-schema.md#per-system-arcade-merge) for the merge semantics.

Arcade entries are retained when they appear in the source metadata, including categories such as gambling, slot machine, computer, handheld, and electromechanical. This lets Replay Control identify ROMs that exist in user libraries even when they are outside the usual coin-op game set.

Systems with bundled data include SG-1000, 32X, and all major consoles from the No-Intro catalog.

See [Design Decisions #10](design-decisions.md) for the trade-offs and the migration from the older PHF-based design.

**Files**: `crates/build-catalog/src/main.rs`, `crates/core-server/src/catalog_pool.rs`, `crates/core-server/src/game/arcade_db.rs`, `crates/core-server/src/game/game_db.rs`

## Embedded Series Database

The monthly Wikidata refresh stores game and series IDs, platform evidence, English aliases, ordinals and sequel links in `data/wikidata/series.json`. The extractor ignores self-links and ambiguous branches and fills unambiguous inverse links. It also fetches games listed only as sequel targets. A same-named franchise needs a direct Wikidata relationship to a video game series. Its broader membership is added after sequel inference so that numbered positions stay within the subseries. The catalog builder infers memberships from directly linked games and resolves references to an original game with a single namesake series.

During enrichment, `crates/core-server/src/library/matching/series.rs` builds a process-wide lookup index on first use. Platform evidence breaks ties, while unique canonical titles can match across systems. Arcade clone families must agree. Weak subtitle matches can assign a franchise without assigning the installment or its sequel links. Each successful system pass replaces its derived memberships in a transaction. Page requests read the library database.

Run `python3 scripts/audit-wikidata-series.py > review.csv` to inspect source inconsistencies. Add `--library library.csv` with a private metadata export to review possible aliases and platform gaps. The refresh workflow supplies the raw sequel bindings via `--links` to include rejected edges. Review findings against sources before editing Wikidata.

Run `cargo run --release -p replay-control-core-server --features library --example series_bench -- catalog.sqlite /path/to/library.db` to time matching against a read-only library. Sum microseconds by run. Run zero includes index construction.

## CRC32 ROM Identification

Hash-based ROM identification for 9 cartridge systems using No-Intro DATs. When a ROM filename doesn't match any database entry, CRC32 hashing provides a second-chance identification path. Hashes are computed lazily and stored in the `game_library` table (`crc32`, `hash_mtime`, `hash_matched_name` columns) to avoid re-hashing unchanged files.

## ROM Filename Parser

Extracts title, region, revision, and classification (hack, translation, special) from No-Intro, GoodTools, and TOSEC naming conventions.

- **No-Intro**: Parenthesized tags — `(USA)`, `(Rev 1)`, `(Hack)`, `(Beta)`, etc.
- **GoodTools**: Bracket flags — `[!]` verified, `[h]` hack, `[cr]` cracked, `[T-Spa]` translation, etc.
- **TOSEC**: Structured tag parsing (year, publisher, side/disk), 17 country code mappings, bracket flag classification with display labels, language codes, and format suffix disambiguation.

See [ROM Classification](rom-classification.md) for the full tier system and tag details.

## Connection Pooling

`deadpool` connection pool with separate read/write pools per database. Async API (`pool.get().await` + `conn.interact().await`) prevents tokio worker starvation. Library pool is sized at 3 readers / 1 writer, external metadata at 2 / 1, and user_data at 1 / 1. Filesystem-aware journal mode selection. Pool-internal write gate auto-activates around writes on DELETE-mode pools only — WAL pools never block readers. WAL pools rely on SQLite auto-checkpointing rather than broad manual post-scan checkpoints. `try_read`/`try_write` return typed `DbError`; cascade gates must distinguish "pool unavailable" from "no rows".

See [Connection Pooling](connection-pooling.md) for the full architecture.

## Game Library Index

The game library is a durable SQLite index populated by startup scans, manual rescan/rebuild, and local ROM watcher rescans:

| Layer | Storage | Role |
|------|---------|------|
| `library.db` | SQLite (`game_library`, `game_library_meta`, detail/resource tables) | Durable library index used by request-time pages and server functions |
| Filesystem | `roms/` directory | Source of truth for discovery scans |
| In-memory helpers | Small `RwLock` snapshots | Volatile performance caches for favorites, recents, recommendations, and query pills |

Request-time library pages read `library.db`; they do not walk the filesystem. Local storage changes are picked up by the ROM watcher. NFS changes are reconciled by startup scans or explicit manual rescans because inotify cannot reliably observe changes made by other NFS clients.

See [Game Library](../features/game-library.md) for user-facing rescan behavior and [Library Build Pipeline](library-build-pipeline.md) for scan/write details.

## Broadcast SSE

Two SSE endpoints provide real-time push notifications:

- **`/sse/config`** — pushes skin changes and storage changes to all connected browsers. Skin changes update the app's color scheme instantly; storage changes trigger a full client reload. Initial state snapshot on connect, event-driven updates, 30-second keep-alive.
- **Activity SSE** — background operations (scanning, importing, thumbnail downloads) push progress updates to connected clients instead of clients polling for status.

See [Activity System](activity-system.md) for the mutual exclusion and progress broadcasting design.

## Skin Synchronization

Skin identity uses the RePlayOS 1.8 global folder ID end to end, including `replay.cfg`, Replay Control's optional manual override, server-function values, and SSE events. The palette registry maps the 11 bundled global IDs to static Replay Control color palettes derived from the corresponding RePlayOS images. Older numeric Replay Control preferences are translated when read and written back as IDs on the next change.

The ID value is intentionally open so future custom-skin support does not require another config or wire-format migration. For now, an unknown custom global ID is preserved but resolves to the REPLAY palette. Replay Control does not read skin image assets at runtime and ignores RePlayOS per-system image overrides.

## Shared HTTP Client

All outbound HTTP requests use a shared `reqwest` client (`crates/core-server/src/http.rs`, `shared_client()`). The client is initialized once with sensible defaults (timeouts, connection pooling) and reused across the app. This replaced earlier curl subprocess calls, reducing overhead and enabling connection reuse for GitHub API, LaunchBox downloads, and thumbnail fetches.

## Analytics Infrastructure

When anonymous statistics are enabled, the update loop sends an install event for each new Replay Control version and a heartbeat on subsequent daily checks. Both include a random installation ID, app version, CPU architecture and update channel. The optional `replayos_version` field contains only the numeric release from the cached Net Control status, including a known unsupported release. Standalone installations and devices without a readable version omit it. Analytics never probes the device or sends status errors, build labels or library contents.

## Cross-Compilation

`./build.sh aarch64` produces an ARM binary for Raspberry Pi deployment. The build is a two-step process:

1. WASM hydrate: `cargo build --target wasm32-unknown-unknown --profile wasm-release --features hydrate`
2. wasm-bindgen + wasm-opt (`-Oz`), then gzip and brotli pre-compression of the hashed WASM
3. Server SSR: `cargo build --release --features ssr` (with `aarch64-unknown-linux-gnu` target for Pi)

`wasm-opt` and `brotli` are required for release builds; `build.sh` fails if either is missing rather than shipping an unoptimized or gzip-only bundle.

See [Design Decisions #13](design-decisions.md) for why the project uses a custom build script instead of cargo-leptos.

## REST API

`/api/core/` endpoints serve the libretro core running on the TV. Lightweight JSON responses for recents, favorites, and game detail data (box art, metadata, screenshot paths).

See [Libretro Core](../features/libretro-core.md) for the API contract.

## Auto-Update System

The app checks GitHub releases for new versions and handles the full download-install-restart cycle from the web UI.

**Update check**: A background task runs 60 seconds after startup and every 24 hours. It queries the GitHub releases API, comparing against the current version. The effective update preference combines offline RC Insider eligibility, early access and beta consent. Results are broadcast to all connected browsers via the `/sse/config` SSE endpoint as `UpdatesChecked` events.

**Update state**: The `UpdateState` enum (`Checked` or `Restarting`) is provided as app-level context and drives the update banner on the Settings page. The banner shows "Update Now", "View on GitHub", and "Skip this version" actions.

**Install flow**: Clicking "Update Now" navigates to `/updating`, which triggers `start_update()`. Package installations download and checksum-verify the matching `.deb` or `.rpm`, validate its metadata, then launch a separate systemd helper to install it via APT or DNF. The helper records success or an actionable failure after the service restart. The updating page reads the result after reconnecting. Unmanaged binaries cannot update themselves. See [Package Distribution](package-distribution.md).

**Configuration**: `UpdateChannel` (`stable`, `beta`, `insiders` or `insiders-beta`) is stored in `AppSettings`. An optional GitHub API key raises the rate limit from 60 to 5,000 requests/hour.

Key types: `UpdateState`, `AvailableUpdate`, `UpdateChannel` in `crates/core/src/update.rs`. HTTP polling, asset download, and `available.json` fs helpers in `crates/core-server/src/update.rs` (gated on `http`). Server functions in `crates/app/src/server_fns/`. App-side orchestration (24h timer, SSE broadcast, systemctl restart of the running service) in `crates/app/src/api/background/mod.rs`. UI in `crates/app/src/pages/updating.rs` and `crates/app/src/pages/settings.rs`.

## Internationalization

Full UI available in English, Spanish, and Japanese. Translation keys are defined as an enum in `crates/app/src/i18n/keys.rs` with per-language match arms. Locale is auto-detected from the browser or manually selected in Settings. SSR renders in the correct language from the first byte — the `<html lang>` attribute is set server-side.

## PWA and Service Worker

Installable as a home screen app on mobile devices. The service worker precaches the app shell (CSS, WASM, JS, icons) for offline loading. When the Pi is unreachable, a fallback page is shown instead of a browser error. Pull-to-refresh support on iOS standalone mode.

Fingerprint-named JS/WASM assets under `pkg/` use immutable cache-control headers. Wasm-bindgen `pkg/snippets/` files are not safely content-fingerprinted, so they are served with revalidation to prevent stale inline JS imports after upgrades.

## Responsive Design

Mobile-first with breakpoints at 600px (small tablet), 768px (tablet landscape), 900px (medium tablet), and 1024px (desktop). Grids, hero cards, screenshots, and navigation adapt at each breakpoint. CSS is compiled from partials at build time and embedded in the binary.
