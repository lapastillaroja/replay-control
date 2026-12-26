# Replay Control

<p align="center">
  <img src="crates/app/static/branding/logo-oneline-transparent.png" alt="Replay Control" width="400">
</p>

<p align="center">
  A companion web app for <a href="https://www.replayos.com/">RePlayOS</a> — manage ROMs, favorites, and settings from any device on the local network.
</p>

<p align="center">
  <a href="https://lapastillaroja.github.io/replay-control/">Documentation</a>
</p>

<p align="center">
  <a href="https://github.com/lapastillaroja/replay-control/actions"><img src="https://github.com/lapastillaroja/replay-control/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPLv3-blue.svg" alt="License: GPLv3"></a>
</p>

---

This is a personal project born from my love for retro gaming on real hardware. I built it because I wanted a better way to manage my game library on [RePlayOS](https://www.replayos.com/). Feedback, ideas, and pull requests are welcome — though I'll implement things based on what feels right for the project.

---

<p align="center">
  <img src="site/static/screenshots/home-desktop.png" alt="Home page on desktop — Last Played, Recently Played, and bottom navigation" width="640">
</p>

<p align="center">
  <em>Home page on desktop. Mobile game detail below.</em>
</p>

<p align="center">
  <img src="site/static/screenshots/detail-sonic2-mobile.png" alt="Sonic the Hedgehog 2 game detail on mobile — box art, Launch on TV, and game info" width="280">
</p>

## Features

### Browse & Manage

- Browse games by system with box art, search, and infinite scroll
- Favorites with organize-by-genre, system, or developer subfolders
- Multi-disc game handling — auto-generates M3U playlists, hides individual disc files
- Inline rename and delete with multi-file safety (CUE+BIN, M3U+discs, ScummVM)
- Arcade display names — 15K+ playable entries show human-readable titles instead of codenames
- Automatic library updates — new, changed, or deleted ROMs are detected live
- Consistent game cards with box art, badges, and favorite toggle across every view

### Discover

- Personalized recommendations on the home page: Rediscover Your Library, Top Rated, Multiplayer, Because You Love, and more
- Curated Spotlight — a rotating section that highlights a different angle each visit: best by genre, best of system, games by developer, or hidden gems
- Discover pills — quick-links to browse by genre, system, developer, decade, or multiplayer mode
- Cross-system search with word-level fuzzy matching against filenames and display names
- Developer pages — dedicated game list per developer with system filter chips and infinite scroll
- Recent searches and Random Game button

### Game Detail

- Box art, in-game screenshots, title screens, and user-captured screenshots with fullscreen lightbox
- Pin YouTube/Twitch/Vimeo trailers and gameplay videos — privacy-respecting embeds via Invidious/Piped
- Series navigation with sequel/prequel links across systems (< Prev | 2 of 5 | Next >)
- Regional variants, translations, hacks, and arcade versions in collapsible sections
- Game manuals — in-folder detection plus on-demand download from archive.org
- Launch games on the TV from the web UI with visual feedback
- Related games and "Also available on" cross-system recommendations

### Metadata & Media

- Embedded databases: ~34K console ROMs and ~15K playable arcade games — display names, genres, player counts, developer, and year data with no internet required
- One-click LaunchBox metadata import (~100 MB download, ~460 MB XML) for descriptions, ratings, genres, publishers — fast streaming parse (~6s on Pi)
- Per-system or batch box art download from libretro-thumbnails with smart multi-tier matching
- ~5,345 game series entries across 194+ franchises with sequel/prequel chains from Wikidata
- Box art swap — pick alternate region-variant covers from the full libretro-thumbnails catalog

### Settings & System

- Wi-Fi, NFS share, hostname, and password change from the browser
- Skin/theme sync with RePlayOS — changes push instantly to all connected browsers
- Region preference for sort order, search scoring, and recommendation dedup
- Storage auto-detection (SD, USB, NVMe, NFS) with corruption recovery banners
- System info, disk usage, network addresses, and live system logs

### User Experience

- PWA — installable as a home screen app with offline fallback
- Streaming SSR — layout appears instantly with skeleton placeholders, content fills in progressively
- Responsive design from phones to desktops
- Instant page loads with smart multi-layer caching

## Roadmap

Planned, not yet available (in no particular order):

- RetroAchievements achievement and progress display
- ROM rename suggestions for better metadata and box-art matches
- Game upload from the UI
- Favorites export and import for sharing
- DMDos integration

## Quick Start

You need a Raspberry Pi running [RePlayOS](https://www.replayos.com/) and a computer, phone, or tablet on the same network.

1. From Windows 10+, macOS, or Linux, SSH into your Pi:

```bash
ssh root@replay.local
# default password: replayos
```

2. Once the Pi shell opens, run the installer:

```bash
curl -fsSL \
  https://raw.githubusercontent.com/lapastillaroja/replay-control/main/install.sh |
  bash
```

3. On a device connected to the same network, open **[https://replay.local:8443](https://replay.local:8443)** in a browser.

Your browser will show a security warning because Replay Control uses a local self-signed certificate. Approve the exception to continue, then follow the first-time setup screen.

If `replay.local` does not resolve, find the Pi's IP address in RePlayOS or your router's connected-devices list, then use it for both SSH and the browser: `ssh root@<ip>` and `https://<ip>:8443`.

For setup help and what to do next, see the [Getting Started guide](https://lapastillaroja.github.io/replay-control/docs/features/getting-started/).

For a standalone server, see the experimental [Docker Compose setup](docs/features/install.md#docker-compose) for AMD64 and ARM64.

## Install, Update, and Uninstall

The Quick Start command installs the latest stable release. Run the same command again on the Pi to update Replay Control.

To uninstall while preserving settings and downloaded library data, connect to the Pi:

```bash
ssh root@replay.local
# default password: replayos
```

Then run:

```bash
curl -fsSL \
  https://raw.githubusercontent.com/lapastillaroja/replay-control/main/install.sh |
  bash -s -- --uninstall
```

For specific versions, remote installation, a complete data purge, and other options, see the [Installation guide](https://lapastillaroja.github.io/replay-control/docs/features/installation/).

## About RePlayOS

RePlayOS is a Linux distribution featuring a custom libretro frontend for retro gaming on Raspberry Pi, with LCD and CRT support.

**Official site:** https://www.replayos.com/

## Tech Stack

- **Rust** — single binary, cross-compiled for ARM (aarch64)
- **Leptos 0.8** — SSR with WASM hydration
- **Axum** — HTTP server, REST API, SSE
- **SQLite** — metadata cache via deadpool connection pool
- **No cargo-leptos** — custom build pipeline (`build.sh`)

## Build & Run

```bash
# Fast local build
./dev.sh --build-only

# Deploy to Pi
./dev.sh --pi [IP]

# Release build
./build.sh              # x86_64
./build.sh aarch64      # Pi cross-compile
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for prerequisites, cross-compilation setup, and development tips.

## Project Structure

```
replay-control/
├── crates/
│   ├── app/                         — Leptos web app and Axum server
│   ├── core/                        — shared types and logic for server and browser
│   ├── core-server/                 — storage, databases and device integration
│   ├── build-catalog/               — metadata catalog builder
│   ├── generate-test-fixtures/      — integration test data
│   └── libretro/                    — independent TV core
├── scripts/                — data download scripts (No-Intro, TGDB, Wikidata)
├── tools/                  — analysis scripts, benchmarks, icon generation
├── docs/                   — feature and architecture documentation
├── build.sh                — release build (WASM + server)
├── dev.sh                  — development (auto-reload, Pi deployment)
└── install.sh              — Pi installation (SSH or on-device)
```

## Documentation

- [Features](docs/features/) — what the app does
- [Architecture](docs/architecture/) — how it works under the hood
- [Contributing community metadata](docs/contributing/community-metadata.md) — add box art, descriptions, and links for games not covered by upstream sources (e.g. AmigaVision, aftermarket ROMs)

## Third-Party Resources

### Embedded Data (build time)
- **No-Intro DATs** — ROM identification, via [libretro-database](https://github.com/libretro/libretro-database) (MIT)
- **TheGamesDB** — game metadata (year, genre, developer, publisher, players, coop, rating), via [TheGamesDB](https://thegamesdb.net/) (GPLv3 codebase). Name lookups fetched via API at build time.
- **MAME / FBNeo** — arcade databases, via [libretro-database](https://github.com/libretro/libretro-database) (MIT/MAME License)
- **Wikidata** — game series relationships (CC0)
- **MiSTer manuals databases** — bundled manual link indexes from [ajgowans' manualsdb repositories](https://github.com/ajgowans?tab=repositories&q=manualsdb&type=source); only URLs are redistributed, PDFs download on demand when a user saves a manual
- **Retrokit manuals** — bundled manual link indexes from the [retrokit-manuals Archive.org collection](https://archive.org/download/retrokit-manuals); only URLs are redistributed, PDFs download on demand when a user saves a manual

### Runtime Data (user-initiated downloads)
- **LaunchBox XML** — game descriptions, ratings, publishers ([launchbox-app.com](https://gamesdb.launchbox-app.com/)) — not redistributed, downloaded by user
- **libretro-thumbnails** — box art, screenshots, title screens ([GitHub](https://github.com/libretro-thumbnails)) — not redistributed, downloaded by user

### UI Assets
- **System controller icons** — [KyleBing/retro-game-console-icons](https://github.com/KyleBing/retro-game-console-icons) (GPLv3)
- **Phosphor Icons** — top bar icons ([phosphoricons.com](https://phosphoricons.com/)) (MIT)
- **Lucide Icons** — inline UI control icons ([lucide.dev](https://lucide.dev/)) (ISC)

## AI Transparency

This project was developed with significant AI assistance (primarily Claude by Anthropic). The author reviews, understands, tests, and maintains all code. See [AI_POLICY.md](AI_POLICY.md) for contribution guidelines.

## License

GPLv3 — see [LICENSE](LICENSE).
