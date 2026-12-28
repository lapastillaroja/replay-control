# Performance Benchmarks

Replay Control 2.0.0-beta.1 · Modern interface · 28 December 2026

## How fast is Replay Control?

**Home was ready in under 0.15 seconds on repeat visits.** Even with nearly 98,000 games on a network drive, all four game pages we tested were ready to use in under a quarter of a second.

For a little *Blast Processing* perspective, that trip back to Home takes about as long as 9 frames of a game running at 60 fps.

| Open or search | USB · 24,412 games | Network · 97,984 games |
|---|---:|---:|
| Home | 138 ms | 145 ms |
| Favourites | 182 ms | 130 ms |
| FinalBurn Neo library | 140 ms | 139 ms |
| Sonic the Hedgehog 2 | 129 ms | 140 ms |
| Ecco the Dolphin | 124 ms | 135 ms |
| DoDonPachi SaiDaiOuJou | 155 ms | 221 ms |
| Dai-Fukkatsu Black Label | 151 ms | 209 ms |
| Search “sonic” | 148 ms | 219 ms |
| Search “an” | 246 ms | 728 ms |

These are typical repeat visits on a Raspberry Pi 5 with 2 GB of RAM. We timed five visits in desktop Chromium on the local network and took the middle result. The clock stops when the loading screen disappears. Pictures may still be loading. Game times cover opening the page, before you press Play.

**First visit?** The browser downloads Replay Control once and can reuse it later. Home took 216 ms on USB and 235 ms on the network drive on the first visit.

**Why does “an” take longer?** It matches far more titles than “sonic”. Adding a few letters narrows the results, especially in a large library.

### Does Replay Control affect gameplay?

At the request of the creator of RePlayOS, **Replay Control runs only on cores 1–3** on a four-core Raspberry Pi, leaving core 0 free for the emulator. Browsing your library or refreshing artwork won’t compete for CPU time on core 0.

These tests measured browsing speed. We didn’t measure game performance or input lag.

### How much of the Pi does it use?

| Activity | USB | Network |
|---|---:|---:|
| CPU while idle | 0.03% | 0.03% |
| CPU while browsing | 1.52% | 3.02% |
| Memory after browsing | 166 MiB | 196 MiB |

CPU percentages refer to one core. We spent a minute browsing, pausing two seconds between pages.

### Several people browsing at once

All **3,300 requests** in the beta’s load tests succeeded across the two drives. Here’s how the Pi handled 50 requests for DoDonPachi SaiDaiOuJou with ten in flight at a time.

| Measurement | USB | Network |
|---|---:|---:|
| Requests per second | 37.64 | 17.04 |
| Time for 95% of requests to finish | 300 ms | 744 ms |
| Memory after the full load test | 207 MiB | 250 MiB |

### Library checks and media counts

Replay Control checks the ROM folders and counts images in the background. A catalog update can also refresh game information. These timings cover individual steps in separate runs on 27–28 December. The network library had about four times as many games as the USB library.

| Step | USB | Network |
|---|---:|---:|
| Images counted | 47,977 | 119,097 |
| Routine ROM folder check | 1.6 s | 36.0 s |
| Routine media count | 0.7 s | 20.8 s |
| Library refresh after a catalog change | 85 s | 376 s |
| Media count after that refresh | 1.0 s | 17.7 s |

## Earlier USB tests · 26 December

The 26 December tests used the Modern interface, the optimized release build, the full catalog and a USB library of **24,366 games across 28 systems**. The library had 69 favourites, two manual playlists and one smart playlist. Replay Control used cores 1–3.

### How fast do pages open on USB?

These 26 December figures predate the game page improvements. See [current page speeds](#how-fast-is-replay-control) for the latest results.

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

### Download sizes

The browser downloads the application code once and can reuse it on later visits. Brotli reduced that download by **34%** compared with gzip. A dash means the Pi did not serve that format.

| File | Uncompressed | Gzip | Brotli |
|---|---:|---:|---:|
| Application (WebAssembly) | 8,039.6 KiB | 2,595.6 KiB | 1,706.2 KiB |
| Stylesheet | 231.1 KiB | 40.5 KiB | — |
| Home HTML | 71.6 KiB | 11.5 KiB | — |
| NES HTML | 43.1 KiB | 6.4 KiB | — |

### Startup and library checks

With this existing USB library, Replay Control finished checking the files **10 seconds** after it started accepting HTTPS connections. The check itself took **1.1 seconds**.

The catalog had changed, so Replay Control also refreshed game information in the background. That took **72.4 seconds**. All background checks finished **85.2 seconds** after HTTPS became available. No games needed new hashes.

### CPU and memory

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

### Several people browsing at once

All **2,100 requests** succeeded. Each test sent 50 requests per page over HTTPS without compression. The median (P50) is the middle response time. The 95th percentile (P95) shows how long the slower requests took.

#### Home

| Concurrent requests | Requests/s | P50 | P95 |
|---:|---:|---:|---:|
| 1 | 82.9 | 12 ms | 13 ms |
| 5 | 142.6 | 34 ms | 40 ms |
| 10 | 145.3 | 67 ms | 74 ms |
| 20 | 145.2 | 129 ms | 146 ms |
| 30 | 144.2 | 162 ms | 217 ms |

#### Search and browsing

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

#### Mixed browsing

The four pages below ran simultaneously, with five concurrent requests to each. Most Home requests stayed fast, but the slowest took over a second.

| Page | Requests/s | P50 | P95 |
|---|---:|---:|---:|
| Home | 11.6 | 39 ms | 1,198 ms |
| “mario” | 12.1 | 409 ms | 419 ms |
| “sonic” | 12.6 | 409 ms | 423 ms |
| “street fighter” | 12.5 | 407 ms | 419 ms |

## Performance history

### Comparison with 1.3.2

Across the four games we tested, the wait to open a game page fell by **12–57% on USB** and **64–93% on NFS**. DoDonPachi SaiDaiOuJou saw the biggest drop on NFS, from **3,088 ms to 221 ms**. After a catalog change, the beta also checks the library and counts images once instead of twice.

On 28 December we tested the official ARM64 release of 1.3.2 and a release build of 2.0.0-beta.1 with the Modern interface. Both ran on cores 1–3 of the same Pi with RePlayOS 2.5.2. We used the same ROMs and artwork, separate database copies and each release’s own catalog. We waited for background scans to finish before measuring.

Both builds reported 24,412 games on USB. On NFS, 1.3.2 reported 97,978 and the beta reported 97,984. The six extra entries were all in ScummVM. The USB drive used exFAT. The network share used NFSv4.

Percentages in parentheses show the change from the older release, rounded to the nearest whole percent. Lower is better for time, CPU and memory. Higher is better for requests per second.

#### Time to interaction

Each value is the median of five repeat visits in desktop Chromium, from navigation until the loading overlay disappeared. The browser checked that each game title appeared. Art can continue loading afterward.

| Page | USB 1.3.2 | USB beta | NFS 1.3.2 | NFS beta |
|---|---:|---:|---:|---:|
| SaiDaiOuJou (FinalBurn Neo) | 358 ms | **155 ms** (−57%) | 3,088 ms | **221 ms** (−93%) |
| Dai-Fukkatsu Black Label (MAME) | 177 ms | **151 ms** (−15%) | 2,145 ms | **209 ms** (−90%) |
| Sonic the Hedgehog 2 (Mega Drive) | 151 ms | **129 ms** (−15%) | 415 ms | **140 ms** (−66%) |
| Ecco the Dolphin (Game Gear) | 141 ms | **124 ms** (−12%) | 380 ms | **135 ms** (−64%) |
| Home | 122 ms | 138 ms (+13%) | 131 ms | 145 ms (+11%) |
| Favourites | 142 ms | 182 ms (+28%) | 112 ms | 130 ms (+16%) |
| FinalBurn Neo library | 123 ms | 140 ms (+14%) | 131 ms | 139 ms (+6%) |
| Search “sonic” | 117 ms | 148 ms (+26%) | 183 ms | 219 ms (+20%) |
| Search “an” | 222 ms | 246 ms (+11%) | 702 ms | 728 ms (+4%) |

**Why game pages improved.** SaiDaiOuJou’s catalog title includes “Japan” but its artwork filenames omit it. Finding the right pictures previously meant walking 4,375 screenshots and 4,382 title images on USB on every visit. The beta reuses filenames from the media count and checks only likely matches on disk. It also looks up just the current arcade game’s family when finding other versions.

**What takes longer.** Modern Home includes quick launch, recent saves and playlists. It took an extra 14–16 ms on repeat visits. The compressed application download grew from 1,024 to 1,707 KiB. On the first visit to Home, including the download, the USB run took 180 ms in 1.3.2 and 216 ms in the beta. The NFS run took 177 and 235 ms respectively. Search also took longer to become interactive, even where the server returned the HTML sooner.

#### Complete HTML

Medians of 11 signed-in HTTPS requests after one warm-up, using a new connection and compression for each request. System browsing used the system list in 1.3.2 and filtered search in Modern.

| Page | USB 1.3.2 | USB beta | NFS 1.3.2 | NFS beta |
|---|---:|---:|---:|---:|
| SaiDaiOuJou | 295.8 ms | 41.3 ms (−86%) | 3,018.5 ms | 90.2 ms (−97%) |
| Dai-Fukkatsu Black Label | 120.2 ms | 40.1 ms (−67%) | 2,067.1 ms | 85.7 ms (−96%) |
| Sonic the Hedgehog 2 | 74.0 ms | 18.1 ms (−76%) | 346.7 ms | 20.6 ms (−94%) |
| Ecco the Dolphin | 68.5 ms | 13.6 ms (−80%) | 299.5 ms | 22.7 ms (−92%) |
| Home | 10.9 ms | 14.8 ms (+36%) | 10.8 ms | 16.0 ms (+48%) |
| Favourites | 17.0 ms | 18.7 ms (+10%) | 16.4 ms | 20.8 ms (+27%) |
| FinalBurn Neo library | 11.9 ms | 14.5 ms (+22%) | 14.5 ms | 23.3 ms (+61%) |
| Search “sonic” | 40.0 ms | 37.9 ms (−5%) | 120.6 ms | 113.8 ms (−6%) |
| Search “an” | 142.7 ms | 151.6 ms (+6%) | 596.5 ms | 616.6 ms (+3%) |

#### Browsing and load

| Measurement | USB 1.3.2 | USB beta | NFS 1.3.2 | NFS beta |
|---|---:|---:|---:|---:|
| Idle CPU, one core | 0.03% | 0.03% (0%) | 0.02% | 0.03% (+50%) |
| Browsing CPU, one core | 3.35% | 1.52% (−55%) | 5.82% | 3.02% (−48%) |
| Resident memory after browsing | 267 MiB | 166 MiB (−38%) | 399 MiB | 196 MiB (−51%) |
| Resident memory after load testing | 338 MiB | 207 MiB (−39%) | 415 MiB | 250 MiB (−40%) |
| SaiDaiOuJou requests per second | 5.09 | 37.64 (+639%) | 1.51 | 17.04 (+1,028%) |
| SaiDaiOuJou P95 | 2,413 ms | 300 ms (−88%) | 7,843 ms | 744 ms (−91%) |

CPU samples lasted 60 seconds each. The browsing loop paused for two seconds between pages and included SaiDaiOuJou. Each version handled 1,650 load-test requests per drive without failures. The last two rows show 50 requests with ten in flight. P95 is the time by which 95% of requests finished.

The memory samples include earlier startup work. Version 1.3.2 refreshed metadata in the test copies before timing, while the beta started with up-to-date data. Memory differences may partly reflect that history.

#### Series matching in 1.3.2 and the beta

On 27 December 2026, a separate Raspberry Pi 5 release benchmark used an NFS library of 97,976 ROMs across 50 systems. The first pass includes building the new lookup index. Repeat times are the median of three more passes over the same library.

| Matcher and catalog | First pass | Repeat pass |
|---|---:|---:|
| 1.3.2 matcher and snapshot | 608 ms | 622 ms |
| 2.0.0-beta.1 matcher and snapshot | 207 ms (−66%) | 91 ms (−85%) |

Both matchers ran in the same release benchmark harness. These times cover matching in memory across all systems. They exclude reading the library, scanning folders, saving results and opening a game page.

In a separate comparison of 47,199 system and title pairs from the same library, 9,797 had series suggestions with 1.3.2 and 10,234 with the beta. Of these, 489 gained results and 52 lost their last result. Some former suggestions were alternate names for the same game. Ambiguous records can still leave gaps.

### Comparison with 1.1.3

The July 2026 build of 1.1.3 used 26,777 games. The 26 December beta used 24,366 games. The comparison gives a sense of scale. Changes to the interface, library and network can all affect these figures.

| Raspberry Pi 5 with USB storage | 1.1.3 | 26 December beta |
|---|---:|---:|
| Home, complete HTML | 11.0 ms | 14.5 ms (+32%) |
| Application download with Brotli | 948 KiB | 1,706 KiB (+80%) |
| Idle CPU, one core | 0.10% | 0.03% (−70%) |
| Casual browsing CPU, one core | 0.90% | 1.52% (+69%) |
| Search “mario”, single request P50 | 41 ms | 32 ms (−22%) |
| Search “sonic”, single request P50 | 43 ms | 36 ms (−16%) |
| Search “street fighter”, single request P50 | 34 ms | 31 ms (−9%) |
