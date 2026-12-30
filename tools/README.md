# Tools

Development tools for replay-control. Not part of the app itself.

## Performance

| Script | What it measures |
|--------|------------------|
| `bench.sh` | First byte, complete HTML, deployed file sizes and optional Chromium time to interaction. Writes JSON to `tools/bench-results/`. |
| `load-test.sh` | Throughput and latency under concurrent requests, including a mixed workload. Saves raw Apache Bench output alongside the JSON files. |
| `pi-cpu.sh` | CPU use over SSH. Use `--browse` to request a page every two seconds or `--external` to label a sample taken during another test. |
| `pi-memory.sh` | Resident and anonymous memory, lifetime peak and available RAM. Use `--series` for readings now and after 1, 3 and 5 minutes. |
| `user-load-test.sh` | Separate workload using simulated browsing, searching and scrolling with `oha`. |

### Reproduce the Pi benchmarks

Deploy with `./dev.sh --pi --release`. Wait for all scans and catalog updates to finish. Use a quiet Pi and a wired client if possible. Record the build, network, storage, game count and any game running on the Pi.

The commands below use Bash, curl 7.84+, bc, Apache Bench, SSH and OpenSSL. For `--browser`, install Playwright in a Python 3.10+ environment with `python3 -m pip install playwright` and `python3 -m playwright install chromium`. Each page gets one warm-up request before the timed HTTP requests. Chromium visits Home first in a fresh browser context and reuses that cache for the rest of the run.

Use the Pi hostname matching its certificate. Set `BENCH_CA_CERT` and `PI_KNOWN_HOSTS` to verified local files. Use an isolated signed-in session and supply its `name=value` cookie privately. Apache Bench cannot verify the server certificate, so use it only on a trusted network. Run on a trusted client because command arguments may be visible to other local users.

```bash
export PI_IP=replay.local PI_SCHEME=https PI_PORT=8443
export PI_KNOWN_HOSTS="$HOME/.ssh/known_hosts"
export BENCH_CA_CERT="$HOME/pi.crt"
read -rs -p 'Benchmark cookie (name=value): ' BENCH_COOKIE
export BENCH_COOKIE
base="$PI_SCHEME://$PI_IP:$PI_PORT"

# Paste URL-encoded paths from the library, starting with /.
read -rp 'Game path: ' BENCH_GAME_PATH
read -rp 'Manual playlist path: ' BENCH_PLAYLIST_PATH
read -rp 'Smart playlist path: ' BENCH_SMART_PLAYLIST_PATH
export BENCH_GAME_PATH BENCH_PLAYLIST_PATH BENCH_SMART_PLAYLIST_PATH

tools/pi-cpu.sh --duration 60 --json
tools/pi-cpu.sh --duration 60 --browse --json
tools/pi-memory.sh --json
tools/pi-cpu.sh --duration 30 --external --json &
sampler=$!
tools/load-test.sh "$base" "Pi 5 USB release" && tools/pi-memory.sh --series --json
wait "$sampler"
tools/bench.sh --target "$base" --runs 11 --browser --skip-lighthouse --skip-ab
unset BENCH_COOKIE
```

Sign out of the test session afterwards. The default sweep sends 50 requests per page at concurrency 1, 5 and 10. Home also runs at 20 and 30. The mixed test runs Home and three searches together with five concurrent requests each. Use `BENCH_FULL_SWEEP=1` only for dedicated stress testing to extend every page to 20 and 30.

For an artwork regression check, add `--game /games/arcade_fbneo/ddpsdoj.zip --game /games/arcade_mame/dfkbl.zip` to the `bench.sh` command if both games are installed. Each extra page appears as Game 1, Game 2 and so on, in argument order. The browser check verifies that each game opened successfully.

For paired tests, export `BENCH_COMPARE=1.x` on 1.3.2 and `BENCH_COMPARE=modern` on RC2. Both runs omit playlists and use the appropriate system pages. Keep the same game paths, storage and client. If testing a temporary service, set `PI_SERVICE` to its systemd unit name for CPU and memory sampling. Leave both variables unset for the usual RC2 suite.

For a separate startup memory run, `tools/pi-memory.sh --restart --series --json` restarts the service and starts sampling after five seconds. This interrupts any active sessions.

## Assets

| Script | Description |
|--------|-------------|
| `resize-system-icons.py` | Resize and center system controller icons from 300x300 originals. |

## Misc

| Script | Description |
|--------|-------------|
| `count-lines.sh` | Count Rust lines of code, separating production from inline test code. |
| `generate-test-fixtures/` | Rust crate that generates test fixture data. |
