# Performance Benchmarks

Replay Control 2.0.0-beta.1 · 26 December 2026

On a **Raspberry Pi 5 with 2 GB of RAM**, Home became interactive in **262 ms** on the first visit and **150 ms** on repeat visits. Opening a page every two seconds used about **1.5% of one CPU core**.

We tested the Modern interface with the optimized release build, the full catalog and a USB library of **24,366 games across 28 systems**. The library had 69 favourites, two manual playlists and one smart playlist. Replay Control used cores 1–3.

## How fast do pages open?

| Page | First byte | Complete HTML | Interactive |
|---|---:|---:|---:|
| Home | 8.7 ms | 14.5 ms | 150 ms |
| NES | 6.1 ms | 8.0 ms | 120 ms |
| Arcade | 7.6 ms | 13.6 ms | 138 ms |
| SNES | 14.9 ms | 24.8 ms | 145 ms |
| Mega Drive | 9.8 ms | 17.6 ms | 142 ms |
| Sonic the Hedgehog 2 | 74.7 ms | 77.2 ms | 206 ms |
| Favourites | 5.5 ms | 22.0 ms | 158 ms |
| Playlists | 5.4 ms | 8.8 ms | 97 ms |
| Manual playlist (4 games) | 5.9 ms | 7.7 ms | 103 ms |
| Smart playlist (9 games) | 5.7 ms | 9.5 ms | 118 ms |
| Search “mario” | 31.4 ms | 34.0 ms | 142 ms |
| Search “sonic” | 30.7 ms | 37.7 ms | 151 ms |
| Search “street fighter” | 16.9 ms | 32.6 ms | 132 ms |
| Search “an” | 53.8 ms | 144.8 ms | 226 ms |

The first two columns show medians of 11 signed-in requests after one warm-up, each over a new HTTPS connection with compression. The Pi can send the start of a page while it prepares the results.

The last column shows the median of five repeat visits in desktop Chromium over the local network. We timed each visit from navigation until the loading overlay disappeared. Artwork can continue loading after that.

**Why is “an” slower?** It matched 10,406 games. Search waits for two non-space characters before looking for matches. This avoids the expensive first search while you type. In a separate test, a direct search for “a” returned no results in 5.8 ms. Before the change, searching the full library for that single letter took 269 ms.

## Download sizes

The browser downloads the application code once and can reuse it on later visits. Brotli reduced that download by **34%** compared with gzip. A dash means the Pi did not serve that format.

| File | Uncompressed | Gzip | Brotli |
|---|---:|---:|---:|
| Application (WebAssembly) | 8,039.6 KiB | 2,595.6 KiB | 1,706.2 KiB |
| Stylesheet | 231.1 KiB | 40.5 KiB | — |
| Home HTML | 71.6 KiB | 11.5 KiB | — |
| NES HTML | 43.1 KiB | 6.4 KiB | — |

## Startup and library checks

With this existing USB library, Replay Control finished checking the files **10 seconds** after it started accepting HTTPS connections. The check itself took **1.1 seconds**.

The catalog had changed, so Replay Control also refreshed game information in the background. That took **72.4 seconds**. All background checks finished **85.2 seconds** after HTTPS became available. No games needed new hashes.

## CPU and memory

100% means one fully occupied CPU core. The load test used multiple cores.

| Activity | Sample length | Replay Control CPU |
|---|---:|---:|
| Idle | 60 s | 0.03% |
| Opening a page about every two seconds | 60 s | 1.52% |
| First part of the load test | 30 s | 173.30% |

Resident memory includes files held in RAM, such as catalog data. The anonymous column shows the portion without a backing file. Available RAM is for the whole Pi.

| When | Resident | Anonymous | Available RAM |
|---|---:|---:|---:|
| Service ready | 27 MiB | 6 MiB | 1,681 MiB |
| 1 minute after restart | 117 MiB | 42 MiB | 1,679 MiB |
| 3 minutes after restart | 113 MiB | 38 MiB | 1,682 MiB |
| 5 minutes after restart | 113 MiB | 37 MiB | 1,683 MiB |
| After casual browsing | 242 MiB | 89 MiB | 1,638 MiB |
| Immediately after the load test | 261 MiB | 117 MiB | 1,595 MiB |
| 1 minute later | 238 MiB | 94 MiB | 1,634 MiB |
| 3 minutes later | 236 MiB | 92 MiB | 1,636 MiB |
| About 5 minutes later | 236 MiB | 92 MiB | 1,634 MiB |

The restart used an up-to-date catalog and peaked at **194 MiB**. The separate browsing session included a catalog refresh and peaked at **437 MiB** before the load test.

## Several people browsing at once

All **2,100 requests** succeeded. Each test sent 50 requests per page over HTTPS without compression. The median (P50) is the middle response time. The 95th percentile (P95) shows how long the slower requests took.

### Home

| Concurrent requests | Requests/s | P50 | P95 |
|---:|---:|---:|---:|
| 1 | 82.9 | 12 ms | 13 ms |
| 5 | 142.6 | 34 ms | 40 ms |
| 10 | 145.3 | 67 ms | 74 ms |
| 20 | 145.2 | 129 ms | 146 ms |
| 30 | 144.2 | 162 ms | 217 ms |

### Search and browsing

Each cell shows **requests per second** followed by **P50 / P95 in milliseconds**.

| Page | 1 at a time | 5 at a time | 10 at a time |
|---|---:|---:|---:|
| “mario” | 30.8 · 32 / 35 | 37.1 · 133 / 140 | 36.1 · 270 / 297 |
| “sonic” | 27.6 · 36 / 40 | 33.7 · 147 / 154 | 34.0 · 291 / 298 |
| “street fighter” | 32.0 · 31 / 32 | 44.8 · 110 / 120 | 44.4 · 220 / 231 |
| “an” | 6.9 · 144 / 152 | 8.6 · 545 / 637 | 8.8 · 1,123 / 1,152 |
| SNES | 41.9 · 23 / 27 | 69.3 · 70 / 79 | 69.0 · 141 / 152 |
| Mega Drive | 62.6 · 15 / 19 | 119.7 · 40 / 48 | 122.4 · 79 / 88 |
| Sonic the Hedgehog 2 | 13.2 · 75 / 77 | 21.1 · 223 / 312 | 18.9 · 483 / 704 |
| Favourites | 51.3 · 19 / 20 | 93.6 · 53 / 61 | 96.9 · 100 / 130 |
| Playlists | 142.7 · 7 / 7 | 396.1 · 12 / 15 | 417.1 · 22 / 26 |
| Manual playlist | 162.3 · 5 / 13 | 533.2 · 9 / 11 | 614.1 · 15 / 20 |
| Smart playlist | 134.4 · 7 / 8 | 376.3 · 13 / 16 | 396.8 · 22 / 32 |

### Mixed browsing

The four pages below ran simultaneously, with five concurrent requests to each. Most Home requests stayed fast, but the slowest took over a second.

| Page | Requests/s | P50 | P95 |
|---|---:|---:|---:|
| Home | 11.6 | 39 ms | 1,198 ms |
| “mario” | 12.1 | 409 ms | 419 ms |
| “sonic” | 12.6 | 409 ms | 423 ms |
| “street fighter” | 12.5 | 407 ms | 419 ms |

## Comparison with 1.x

The July 2026 build of 1.1.3 used a different USB library with 26,777 games. The comparison gives a sense of scale. Changes to the interface, library and network can all affect these figures.

| Raspberry Pi 5 with USB storage | 1.1.3 | 2.0.0-beta.1 |
|---|---:|---:|
| Home, complete HTML | 11.0 ms | 14.5 ms |
| Application download with Brotli | 948 KiB | 1,706 KiB |
| Idle CPU, one core | 0.10% | 0.03% |
| Casual browsing CPU, one core | 0.90% | 1.52% |
| Search “mario”, single request P50 | 41 ms | 32 ms |
| Search “sonic”, single request P50 | 43 ms | 36 ms |
| Search “street fighter”, single request P50 | 34 ms | 31 ms |

The beta measurements cover the active USB library only. Network storage (NFS), switching drives, a manual rescan and a full rebuild still need separate measurements.
