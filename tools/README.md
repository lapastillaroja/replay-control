# Tools

Development tools for replay-control. Not part of the app itself.

## Performance

| Script | Description |
|--------|-------------|
| `bench.sh` | Performance benchmark: TTFB, asset sizes, Lighthouse scores, light load test. Outputs JSON to `bench-results/`. |
| `load-test.sh` | Stress test with Apache Bench: sweeps concurrency 1-30 across 8 endpoints + mixed concurrent test. |
| `pi-cpu.sh` | Sample replay-control CPU% on the Pi over SSH. `--browse` adds a single-user browse load; `--json` for machine-readable output. |
| `pi-memory.sh` | Read VmRSS / VmHWM / RssAnon for replay-control on the Pi. `--restart` for a clean idle baseline. |

For a release run, deploy with `./dev.sh --pi --release`, wait for the library to finish scanning and set `BENCH_COOKIE` to an authenticated session. Run `tools/bench.sh --target https://replay.local:8443 --runs 11 --skip-lighthouse --skip-ab`. Set `BENCH_CA_CERT` to the Pi certificate to verify HTTPS. To include real detail pages, set `BENCH_GAME_PATH`, `BENCH_PLAYLIST_PATH` and `BENCH_SMART_PLAYLIST_PATH` to URL paths from your library. Each page gets one warm-up request before timing.

## Assets

| Script | Description |
|--------|-------------|
| `resize-system-icons.py` | Resize and center system controller icons from 300x300 originals. |

## Misc

| Script | Description |
|--------|-------------|
| `count-lines.sh` | Count Rust lines of code, separating production from inline test code. |
| `generate-test-fixtures/` | Rust crate that generates test fixture data. |
