# Performance Benchmarks

Last updated 2026-12-26

## Replay Control 2.0.0-beta.1

We tested the Modern interface on a 2 GB Raspberry Pi 5 with a USB library of **24,366 games across 28 systems**, 69 favourites, two manual playlists and one smart playlist. The server used cores 1–3. The measurements below use the optimized release build with the full catalog.

### How fast do pages open?

Home became interactive in **326 ms** on the first visit and **153 ms** with the browser cache warm. The browser measurements use desktop Chromium over the local network. They end when the loading overlay disappears, even if some artwork is still loading.

| Page | First byte | Complete HTML | Interactive |
|---|---:|---:|---:|
| Home | 8.3 ms | 14.4 ms | 153 ms |
| NES | 6.4 ms | 8.5 ms | — |
| Arcade | 7.6 ms | 13.7 ms | — |
| Favourites | 5.4 ms | 22.6 ms | 158 ms |
| Playlists | 5.6 ms | 8.7 ms | 98 ms |
| Manual playlist (4 games) | 5.5 ms | 7.3 ms | 109 ms |
| Smart playlist (9 games) | 5.4 ms | 9.2 ms | 112 ms |
| Search “mario” | 31.3 ms | 33.7 ms | 145 ms |
| Search “street fighter” | 20.0 ms | 34.0 ms | — |
| Search “an” | 55.4 ms | 153.6 ms | 235 ms |
| Sonic the Hedgehog 2 | 75.0 ms | 77.3 ms | 198 ms |

The first two columns show medians of 11 signed-in requests after one warm-up, each over a new HTTPS connection with compression. The server can send the start of a page while it prepares results. The last column shows separate medians of five repeat visits. A dash means we skipped the browser measurement. The browser downloads 1.67 MiB of application code with Brotli compression or 2.53 MiB with gzip.

In an earlier comparison on this Pi, sending small HTTPS responses immediately reduced the time to receive the complete Playlists page from **47.3 to 8.8 ms**. The request for playlist data on Home fell from 46.2 to 8.0 ms. The complete Home page stayed around 15 ms.

### Several people browsing at once

We sent 50 uncompressed HTTPS requests per page at each concurrency level. All 700 requests succeeded. These figures show the 95th percentile for complete HTML responses.

| Page | One request at a time | Five at a time |
|---|---:|---:|
| Home | 13 ms | 40 ms |
| Favourites | 22 ms | 64 ms |
| Playlists | 7 ms | 14 ms |
| Manual playlist | 6 ms | 12 ms |
| Smart playlist | 8 ms | 15 ms |
| Search “mario” | 34 ms | 143 ms |
| Search “an” | 151 ms | 603 ms |

The query “an” matched 10,406 games. Before the two-character minimum, the same query took 143.8 ms for the complete page and 585 ms at the 95th percentile with five concurrent requests. The change saves work while typing. It doesn’t speed up ranking once a query is long enough.

Previously, “a” alone took 273.3 ms for the complete page and 1,213 ms at the 95th percentile with five concurrent requests. The browser now waits for a second non-space character. A direct search request for “a” returned no matches in 5.8 ms, down from 268.8 ms.

### CPU and memory

In the earlier release-profile run on this library, Replay Control averaged **0.03% of one core** while idle and **1.53%** when opening a page about every two seconds. Each sample lasted one minute. Resident memory peaked at 447 MiB between startup and the end of the load test, then fell to 158 MiB about three minutes later.

## Earlier releases

The remaining historical tables use different libraries. The USB library had 26,777 games and the NFS library had 103,896. USB page and CPU results came from the July 2026 build. NFS results came from the 1.0.0 and 0.9.0 rounds. Compare them cautiously with the beta figures above.

## Tested Hardware

| Platform | Status |
|---|---|
| Raspberry Pi 5, 2 GB RAM | Measured |
| Raspberry Pi 4 | Measurements pending |

## Everyday Use in 1.x

### CPU Use

CPU is reported as percent of one core. On a Pi 5, 100% means one core is fully busy; 400% would be the whole Pi.

| State | Pi 5 - USB (26,777) | Pi 5 - NFS (103,896) | Pi 4 |
|---|---:|---:|---|
| Idle, no requests | 0.10% | 0.03% | _pending_ |
| One user browsing, no game running | 0.90% | 2.13% | _pending_ |
| Heavy concurrent load | see [Stress Tests](#stress-tests) | see [Stress Tests](#stress-tests) | _pending_ |

The larger NFS library costs more CPU per request because each search and listing touches more rows.

### Memory Use

Memory is the resident set (VmRSS) for the `replay-control` process; "heap" is the anonymous portion (RssAnon). The rest is shared, file-backed cache (mostly the memory-mapped catalog), which the kernel reclaims under pressure. Memory is essentially storage-independent — the catalog and library databases sit on the Pi's local disk regardless of storage mode — so these were measured on the larger NFS library (the worst case for heap and load peaks). Each state is sampled right after the event, then 1, 3, and 5 minutes later; "Peak" is Linux's high-water mark (VmHWM) since process start.

| State | right after | +1 min | +3 min | +5 min | Peak |
|---|---:|---:|---:|---:|---:|
| Idle after startup — resident | 60 MB | 113 MB | 99 MB | 99 MB | 131 MB |
| Idle after startup — heap | 37 MB | 57 MB | 41 MB | 41 MB | — |
| After full load test — resident | 212-257 MB | 193-251 MB | 193-251 MB | 193-251 MB | 0.7-1.1 GB |
| After full load test — heap | 148-191 MB | 129-186 MB | 129-186 MB | 129-186 MB | — |

Idle settles to about 99 MB resident (41 MB heap) within ~3 minutes; the 1-minute bump is startup verification touching catalog pages, which the kernel then reclaims. Heavy broad-search stress peaks **variably — between about 730 MB and 1.1 GB across runs** — as large result sets are built in memory, then settles to roughly 190-250 MB; the allocator retains the grown heap (~130-190 MB) rather than returning to the idle 41 MB. The peak is run-dependent because it tracks how many concurrent broad searches overlap, which is exactly what the broad-search cap in [Regressions and Analysis](#regressions-and-analysis) would bound. The 2 GB Pi stayed up with headroom throughout (≥1.5 GB reported available).

### Startup

A warm restart on an unchanged library settles in a few seconds (the per-system stats stay fresh, so only verification runs). A cold storage switch triggers a rescan: switching to the 26,777-game USB library and reaching "all systems fresh" took under a minute this round. First scans and full rebuilds of large libraries do much more work and are covered in [Library Maintenance on NFS](#library-maintenance-on-nfs).

## Earlier Page Load Times

Warm, single-user requests on Pi 5. "Server time" is time-to-first-byte (SSR processing); "Total" includes transfer.

| Page | USB server time | USB total | NFS server time | NFS total | Notes |
|---|---:|---:|---:|---:|---|
| Home | 7.8 ms | 11.0 ms | 8.9 ms | 9.3 ms | Main library view |
| System list (NES) | 5.2 ms | 6.2 ms | 5.2 ms | 11.8 ms | NFS NES list is larger |
| System list (Arcade) | 5.4 ms | 11.0 ms | 5.3 ms | 12.4 ms | |
| Game detail | ~3 ms | ~3 ms | ~1 ms | ~2 ms | From load test, c=1 median |
| Search "mario" | 42 ms | — | 114 ms | — | c=1 median, scales with library |
| Search "street fighter" | 35 ms | — | 89 ms | — | c=1 median |
| Search "a" | 294 ms | — | 1,357 ms | — | Broad worst-case search |

NFS page/search figures are from the 1.0.0 round (2026-06-28).

## Earlier Download Sizes

The web app's static files. WASM is served gzip-compressed by the server.

| File | Raw | Gzip | Brotli |
|---|---:|---:|---:|
| WASM bundle | 4,773 KB | 1,436 KB | 948 KB |
| CSS | 182 KB | 32 KB | - |
| Home HTML | 63 KB | - | - |

The WASM bundle includes the `wasm-opt -Oz` pass. Browsers that accept `br` download **948 KB — about 498 KB (34%) smaller than gzip**; gzip remains the fallback for clients or builds without brotli.

## Stress Tests

These numbers come from Apache Bench (`ab`) issuing 50 requests per endpoint at increasing concurrency. This is intentionally heavier than normal use; it is a regression and robustness check. `ab`'s "Failed" column counts response-size variance (search results differ run to run), not HTTP errors — all requests returned successfully.

### USB Library (26,777 games)

#### Homepage

| Concurrency | Req/s | P50 | P95 |
|---|---:|---:|---:|
| 1 | 121.6 | 8 ms | 10 ms |
| 5 | 202.1 | 24 ms | 29 ms |
| 10 | 206.2 | 47 ms | 51 ms |
| 20 | 197.4 | 92 ms | 99 ms |
| 30 | 203.3 | 124 ms | 149 ms |

#### Search

| Query | c=1 Req/s | c=1 P50 | c=1 P95 | c=10 Req/s | c=10 P50 | c=10 P95 |
|---|---:|---:|---:|---:|---:|---:|
| "mario" | 23.9 | 41 ms | 45 ms | 26.4 | 370 ms | 390 ms |
| "sonic" | 23.0 | 43 ms | 46 ms | 26.0 | 381 ms | 393 ms |
| "street fighter" | 28.9 | 34 ms | 37 ms | 36.6 | 268 ms | 283 ms |
| "a" | 3.4 | 293 ms | 299 ms | 4.9 | 1,978 ms | 2,145 ms |

#### System and Game Pages

| Endpoint | c=1 Req/s | c=1 P50 | c=1 P95 | c=10 Req/s | c=10 P50 | c=10 P95 |
|---|---:|---:|---:|---:|---:|---:|
| SNES games | 362.8 | 3 ms | 3 ms | 1,110.5 | 8 ms | 10 ms |
| Mega Drive games | 360.0 | 3 ms | 3 ms | 1,179.9 | 7 ms | 11 ms |
| Game detail | 378.3 | 3 ms | 3 ms | 1,336.6 | 6 ms | 9 ms |

The c=1 light-page throughput is roughly half the 1.0.0 numbers; the cost is the richer
per-game data added since then (now-playing, achievements, series, more metadata per row),
measured to be feature work rather than any single regression.

#### Mixed Concurrent Test

Four endpoints hit at the same time, each at concurrency 5.

| Endpoint | Req/s | P50 | P95 |
|---|---:|---:|---:|
| Home | 10.3 | 518 ms | 554 ms |
| Search "mario" | 9.7 | 538 ms | 563 ms |
| Search "sonic" | 9.4 | 537 ms | 563 ms |
| Search "street fighter" | 9.2 | 539 ms | 569 ms |

### NFS Library (103,896 games)

Search is much heavier here because the NFS development library is roughly four times larger.

#### Homepage

| Concurrency | Req/s | P50 | P95 |
|---|---:|---:|---:|
| 1 | 168.4 | 6 ms | 7 ms |
| 5 | 262.1 | 18 ms | 25 ms |
| 10 | 282.7 | 33 ms | 37 ms |
| 20 | 295.7 | 61 ms | 71 ms |
| 30 | 292.7 | 86 ms | 111 ms |

#### Search

| Query | c=1 Req/s | c=1 P50 | c=1 P95 | c=10 Req/s | c=10 P50 | c=10 P95 |
|---|---:|---:|---:|---:|---:|---:|
| "mario" | 8.8 | 114 ms | 118 ms | 9.3 | 1,071 ms | 1,081 ms |
| "sonic" | 8.6 | 113 ms | 120 ms | 9.4 | 1,065 ms | 1,071 ms |
| "street fighter" | 11.2 | 89 ms | 92 ms | 12.9 | 771 ms | 784 ms |
| "a" | 0.7 | 1,357 ms | 1,407 ms | 1.1 | 9,443 ms | 9,530 ms |

#### System and Game Pages

| Endpoint | c=1 Req/s | c=1 P50 | c=1 P95 | c=10 Req/s | c=10 P50 | c=10 P95 |
|---|---:|---:|---:|---:|---:|---:|
| SNES games | 572.7 | 2 ms | 2 ms | 1,296.3 | 7 ms | 10 ms |
| Mega Drive games | 628.7 | 1 ms | 2 ms | 1,370.9 | 7 ms | 9 ms |
| Game detail | 662.2 | 1 ms | 2 ms | 1,471.0 | 6 ms | 8 ms |

#### Mixed Concurrent Test

Four endpoints hit at the same time, each at concurrency 5.

| Endpoint | Req/s | P50 | P95 |
|---|---:|---:|---:|
| Home | 3.7 | 1,430 ms | 1,526 ms |
| Search "mario" | 3.5 | 1,510 ms | 1,561 ms |
| Search "sonic" | 3.4 | 1,506 ms | 1,522 ms |
| Search "street fighter" | 3.3 | 1,509 ms | 1,530 ms |

## Library Maintenance on NFS

NFS is a harder workload because scans must walk a remote ROM tree and rebuilds may stream large files to recompute CRCs. Current builds keep the catalog, library database, and external-metadata database on the Pi, so normal page rendering is much less tied to NFS latency than library maintenance is.

The following are earlier (0.4.0-era) NFS library-maintenance measurements; they were not re-timed in the 0.9.0 round and are kept here as directional references.

Maintenance on a 95,495-ROM development library:

| Operation | Duration | Hash behavior |
|---|---:|---|
| Startup library verification, already fresh | ~4.5 s from service start | No system rescan needed |
| Manual rescan | 194.1 s | Reused 17,490 exact stored CRC entries and 16 same-size entries; recomputed 2 hashes |
| Manual rebuild | 636.0 s | Forced 17,508 CRC reads; skipped 2 CD/image entries in hybrid folders |

Deferred-identity pipeline on a 99,964-ROM NFS library:

| Operation | Duration | Hash behavior |
|---|---:|---|
| Foreground populate | 280.1 s | Reconciled every visible system and enriched rows before identity finished |
| Background identity | 437.9 s | Forced 19,019 hash-eligible rows through two 200-row workers |
| End-to-end build | 718.0 s | Library remained browsable while identity continued |

The key result is responsiveness: the foreground library becomes available before the hash tail finishes, and the app stays usable during the remaining NFS reads.

## Historical Comparison

0.9.0 keeps normal browsing in the same fast range as 0.4.0 while the library has grown and gained much richer per-game metadata (achievements, resources, series, expanded catalog). The two visible costs are a modest rise in idle memory (the memory-mapped catalog, plus heap the allocator retains after heavy load) and heavier worst-case search on very large libraries.

| Metric | Pre-optimization | v0.2.0 | v0.3.0 | 0.4.0 | 0.9.0 |
|---|---:|---:|---:|---:|---:|
| Home page, warm c=1 (server time) | 940 ms | 19 ms | 14 ms | 9 ms | 6 ms |
| Search "mario", c=1 (USB) | 348 ms | 63 ms | 47 ms | 29 ms | 35 ms |
| Search "a", c=1 (NFS) | - | - | 194 ms | 800 ms* | 1,357 ms |
| Mixed homepage stress (USB) | 0.60 req/s | 8.3 req/s | 11.8 req/s | 26.1 req/s | 11.1 req/s |
| Steady memory after startup | 324 MB | 67 MB | 67 MB | 45-61 MB | ~99 MB |
| WASM gzip | - | 1,778 KB | 995 KB | 1,014 KB | 1,110 KB |

\* The 0.4.0 "a" figure is from its NFS section (102 K library); the 0.4.0 USB "a" was 158 ms.

## Regressions and Analysis

Two metrics moved the wrong way versus 0.4.0. Both are understood; neither is a correctness bug.

### Higher memory use (idle ≈55 MB → ≈99 MB; heap retained after load)

**What it is.** Settled idle memory is about 99 MB resident (41 MB heap) — up from 0.4.0's 45-61 MB, but far less than an early mis-measurement suggested. Resident memory taken right after startup is lower (~60 MB) and briefly bumps to ~113 MB during startup verification before the kernel reclaims it. The more durable effect is after heavy load: resident settles to roughly 190-250 MB and the allocator holds onto ~130-190 MB of heap rather than returning to the idle 41 MB. The transient peak during broad-search stress is run-dependent and ranged ~0.7-1.1 GB across repeats.

**Cause.** Two things. First, the on-device game catalog is memory-mapped for fast lookups (about 64 MB of mapping against a ~62 MB catalog) and the catalog has grown; those pages are shared, file-backed, and reclaimable, not heap. Second, the allocator (jemalloc) retains freed pages after a memory spike (broad-search stress) instead of returning them to the OS, so heap stays elevated until the next spike reuses it. Available system memory stayed around 1.6 GB throughout on the 2 GB Pi.

**Options.**
- Accept it — idle stays ~99 MB, well within the 2 GB budget and mostly reclaimable cache.
- Apply the already-investigated allocator tuning (a `MALLOC_CONF` setting) to return freed pages sooner; it shrinks the retained heap after load at no measured throughput cost.
- Reduce the catalog memory-map size (`REPLAY_CATALOG_MMAP_MB`, default 64). Measured on the device: capping it at 16 MB cut process resident memory by ~19 MB with no change to warm page times — but it did **not** free system RAM. `MemAvailable` was unchanged because the catalog pages simply relocate from the process's mmap into the kernel page cache. So this lowers the *reported* process RSS for monitoring, not actual memory pressure. (A value of `0` is ignored — the env reader treats it as unset — so use a small positive value to reduce, not disable.)

### Heavier worst-case search on very large libraries

**What it is.** Common multi-word searches are on par with 0.4.0, but the pathological single-letter query ("a") is about 1.7× slower on the larger library (c=1 800 ms → 1,357 ms). The same query on the smaller library is far cheaper (304 ms), and longer queries (e.g. "street fighter") actually improved at c=1.

**This is about library size, not storage.** The catalog, library, and metadata databases live on the Pi's local disk for every storage mode; only the user database (favorites, recents, custom box art) lives on the ROM storage. Search reads just the local library database — not the user database — so it never waits on NFS. Custom box art is a good example: overrides are kept in the user database but are folded into the local library rows during enrichment, so they are not looked up per search result. The USB-vs-NFS labels here are therefore just "small library" vs "large library"; the protocol is irrelevant to search, and the cost tracks the number of matched rows. (User-data-backed features such as favorites, recents, and saving resources are the ones that do feel storage latency, since they read the user database on the ROM share.)

**Cause.** Text search matches a substring anywhere in each game's searchable text, then loads *every* match into memory and ranks it before paginating — there is no early cap. Measured on the device, the database scan itself is cheap (~46 ms even for a query that matches 99,943 of 103,896 rows); the expense is **materializing and ranking ~100k full rows in Rust**, amplified by how much metadata each result now carries (which has grown since 0.4.0). The ~4× small-vs-large gap (26,777 vs 103,896 games) confirms row count is the dominant factor, not an algorithmic regression.

**Update for 2.0.0-beta.1.** Global text searches now require two non-whitespace characters. Short board names like “F3” still work.

**Remaining options.**
- Cap the candidate set with a generous in-database limit before ranking, so even a broad query never loads the entire library into memory. This also lowers the broad-search load-test memory peak (observed ~0.7-1.1 GB), which comes from the same unbounded materialization.
- Add a full-text index for the searchable text. A leading-wildcard substring match cannot use a normal index, so today every text search is a full scan. Measured on the device, an FTS5 index over the search column costs about 6-9 s to build at library-build time and ~20 MB on disk (trigram, which supports substring matching), and turns the per-query lookup from ~46-67 ms into well under 1 ms while returning only matching rows to rank. Trigram matches need ≥3 characters, so two-character free-text queries would keep a `LIKE` fallback (rare and cheap — few rows match), and board shorthands stay on the recognizer path. It pairs naturally with the minimum-length guard above. This is the deeper fix.

## Earlier Test Methodology

- **CPU**: `tools/pi-cpu.sh` reads `/proc/<pid>/stat` and reports CPU relative to one core. `--browse` simulates one user clicking through home, system pages, search, game detail, and manuals every ~2 s.
- **Memory**: `tools/pi-memory.sh` reads `/proc/<PID>/status`: VmRSS (memory in use), VmHWM (peak since process start), and RssAnon (heap).
- **Page and asset benchmarks**: `tools/bench.sh`, with Lighthouse skipped for the recorded release runs.
- **Stress tests**: `tools/load-test.sh`, which uses Apache Bench (`ab`) with 50 requests per endpoint.
- **Storage switching**: the USB and NFS rounds were measured on the same Pi by switching the active storage and rebooting, then waiting for the rescan to settle (all systems reporting fresh stats) before measuring.
- These historical measurements were taken on a Pi 5 (4 cores, 2 GB), no game running, default allocator configuration. USB figures: `main` at commit `f7af461` (2026-07-15). NFS figures: the 1.0.0 (`433e899`) and 0.9.0 (`ac518f9`) rounds.
- Raw results are stored in `tools/bench-results/`.
