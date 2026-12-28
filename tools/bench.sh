#!/bin/bash
set -euo pipefail
source "$(dirname "$0")/bench-paths.sh"

# Performance benchmark suite for Replay Control App.
# Measures TTFB, total time, response sizes, asset sizes,
# optional Lighthouse scores, and optional load testing.

TARGET="http://localhost:8091"
TAG=""
SKIP_LIGHTHOUSE=false
SKIP_AB=false
BROWSER=false
GAME_PATHS=()
export LC_ALL=C
RUNS=3
RESULTS_DIR="$(cd "$(dirname "$0")" && pwd)/bench-results"

usage() {
    cat <<EOF
Usage: $(basename "$0") [OPTIONS]

Options:
  --target <url>      Server URL (default: http://localhost:8091)
  --tag <name>        Tag for this benchmark run (e.g., "baseline", "after-tier1")
  --skip-lighthouse   Skip Lighthouse headless tests
  --skip-ab           Skip Apache Bench load tests
  --browser           Measure time to hydration in Chromium with Playwright
  --game <path>       Include a URL-encoded /games/ path (repeatable)
  --runs <n>          Number of runs per endpoint (default: 3)
  -h, --help          Show this help
EOF
    exit 0
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --target)    TARGET="$2"; shift 2 ;;
        --tag)       TAG="$2"; shift 2 ;;
        --skip-lighthouse) SKIP_LIGHTHOUSE=true; shift ;;
        --skip-ab)   SKIP_AB=true; shift ;;
        --browser)   BROWSER=true; shift ;;
        --game)
            [[ ${2:-} == /games/*/* ]] || { echo 'Expected /games/system/filename' >&2; exit 1; }
            GAME_PATHS+=("$2")
            shift 2 ;;
        --runs)      RUNS="$2"; shift 2 ;;
        -h|--help)   usage ;;
        *) echo "Unknown option: $1"; usage ;;
    esac
done

[[ $RUNS =~ ^[1-9][0-9]*$ ]] || { echo "Expected a positive number of runs" >&2; exit 2; }
TARGET=${TARGET%/}

# Ensure results directory exists.
mkdir -p "$RESULTS_DIR"

TIMESTAMP=$(date +%Y%m%d-%H%M%S)
if [[ -n "$TAG" ]]; then
    JSON_FILE="$RESULTS_DIR/${TIMESTAMP}-${TAG}.json"
else
    JSON_FILE="$RESULTS_DIR/${TIMESTAMP}.json"
fi

# ─── HTTPS / auth ───────────────────────────────────────────────────
# When the target is HTTPS (e.g. the Pi with https-by-default) accept its
# self-signed cert, and when BENCH_COOKIE is set (e.g.
# BENCH_COOKIE="ReplayControlSession=...") send it so authenticated routes
# return the real app instead of a login redirect / 401. Wrapping `curl`
# applies these to every request the script makes.
CURL_EXTRA=()
if [[ "$TARGET" == https://* ]]; then
    if [[ -n ${BENCH_CA_CERT:-} ]]; then
        CURL_EXTRA+=(--cacert "$BENCH_CA_CERT")
    else
        CURL_EXTRA+=(--insecure)
    fi
fi
[[ -n "${BENCH_COOKIE:-}" ]] && CURL_EXTRA+=(--cookie "$BENCH_COOKIE")
curl() { command curl "${CURL_EXTRA[@]}" "$@"; }

# ─── Helpers ───────────────────────────────────────────────────────

median() {
    sort -n | awk '{a[NR]=$1} END {
        if (NR%2==1) print a[(NR+1)/2];
        else printf "%.3f\n", (a[NR/2]+a[NR/2+1])/2
    }'
}

# Measure a single curl request. Outputs: ttfb_ms total_ms size_kb
curl_measure() {
    local url="$1"
    local method="${2:-GET}"
    local data="${3:-}"

    local args=(
        -s -o /dev/null
        --compressed
        --max-time 180
    )

    if [[ "$method" == "POST" ]]; then
        args+=(-X POST -H "Content-Type: application/x-www-form-urlencoded")
        if [[ -n "$data" ]]; then
            args+=(--data-raw "$data")
        fi
    fi

    local result
    result=$(curl "${args[@]}" -S -w '%{http_code} %{time_starttransfer} %{time_total} %{size_download}' "$url") || return 1
    if [[ $result != "200 "* ]]; then
        echo "Benchmark request failed for $url (HTTP ${result%% *})" >&2
        return 1
    fi
    result=${result#* }
    local ttfb total size
    read -r ttfb total size <<< "$result"

    local ttfb_ms total_ms size_kb
    ttfb_ms=$(echo "$ttfb * 1000" | bc -l)
    total_ms=$(echo "$total * 1000" | bc -l)
    size_kb=$(echo "scale=1; $size / 1024" | bc -l)

    echo "$ttfb_ms $total_ms $size_kb"
}

# Run N measurements, compute medians.
bench_endpoint() {
    local label="$1"
    local url="$2"
    local method="${3:-GET}"
    local data="${4:-}"

    BROWSER_PAGES+=("$label" "$url")
    curl_measure "$url" "$method" "$data" >/dev/null
    local ttfbs=() totals=() sizes=()

    for ((i=1; i<=RUNS; i++)); do
        local result
        result=$(curl_measure "$url" "$method" "$data")
        local t1 t2 s
        read -r t1 t2 s <<< "$result"
        ttfbs+=("$t1")
        totals+=("$t2")
        sizes+=("$s")
    done

    local med_ttfb med_total med_size
    med_ttfb=$(printf '%s\n' "${ttfbs[@]}" | median)
    med_total=$(printf '%s\n' "${totals[@]}" | median)
    med_size=$(printf '%s\n' "${sizes[@]}" | median)

    printf "  %-30s  %8.1f ms  %8.1f ms  %8.1f KB\n" "$label" "$med_ttfb" "$med_total" "$med_size"

    ENDPOINT_RESULTS+=("$(printf '{"name":"%s","ttfb_ms":%.1f,"total_ms":%.1f,"size_kb":%.1f}' \
        "$label" "$med_ttfb" "$med_total" "$med_size")")
}

# ─── Check server is reachable ─────────────────────────────────────

echo "Benchmarking: $TARGET"
echo "Runs per endpoint: $RUNS"
[[ -n "$TAG" ]] && echo "Tag: $TAG"
echo ""

if ! curl -s -o /dev/null --max-time 5 "$TARGET/manifest.json" 2>/dev/null; then
    echo "ERROR: Server at $TARGET is not reachable."
    exit 1
fi

# ─── Part 1: Server-side endpoint benchmarks ──────────────────────

declare -a ENDPOINT_RESULTS=() BROWSER_PAGES=()

echo "=== Server-side Endpoints (median of $RUNS runs, warm cache) ==="
echo ""
printf "  %-30s  %11s  %11s  %11s\n" "Endpoint" "TTFB" "Total" "Size"
printf "  %-30s  %11s  %11s  %11s\n" "--------" "----" "-----" "----"

bench_endpoint "Home /" \
    "${TARGET}/"

bench_endpoint "Games NES" \
    "${TARGET}${system_prefix}nintendo_nes"

bench_endpoint "Games Arcade" \
    "${TARGET}${system_prefix}${BENCH_ARCADE_SYSTEM:-arcade_mame}"

bench_endpoint "Games SNES" "$TARGET${system_prefix}nintendo_snes"
bench_endpoint "Games Mega Drive" "$TARGET${system_prefix}sega_smd"
bench_endpoint "Search sonic" "$TARGET/search?q=sonic"
bench_endpoint "Favourites" "$TARGET/favorites"
if $playlists; then
    bench_endpoint "Playlists" "$TARGET/playlists"
fi
bench_endpoint "Search mario" "$TARGET/search?q=mario"
bench_endpoint "Search street fighter" "$TARGET/search?q=street%20fighter"
bench_endpoint "Search an" "$TARGET/search?q=an"
for key in GAME PLAYLIST SMART_PLAYLIST; do
    if ! $playlists && [[ $key != GAME ]]; then continue; fi
    var="BENCH_${key}_PATH"
    if [[ -n ${!var:-} ]]; then
        [[ ${!var} == /* ]] || { echo "Expected a relative path for $var" >&2; exit 1; }
        bench_endpoint "${key//_/ } detail" "$TARGET${!var}"
    fi
done

for i in "${!GAME_PATHS[@]}"; do
    bench_endpoint "Game $((i+1))" "$TARGET${GAME_PATHS[$i]}"
done

echo ""

# ─── Part 2: Asset sizes ──────────────────────────────────────────

echo "=== Asset Sizes ==="
echo ""

# Measure the deployed build even when the local target contains another profile.
declare -a ASSET_RESULTS=()

asset_size() {
    local url="$1" encoding="$2" result bytes actual
    result=$(curl -fsS -o /dev/null --max-time 60 -H "Accept-Encoding: $encoding" \
        -w '%{size_download} %header{content-encoding}' "$url")
    read -r bytes actual <<< "$result"
    if [[ ${actual:-identity} != "$encoding" ]]; then
        echo null
    else
        awk -v size="$bytes" 'BEGIN { printf "%.1f", size/1024 }'
    fi
}

measure_asset() {
    local label="$1" url="$TARGET$2" raw gzip brotli
    raw=$(asset_size "$url" identity)
    gzip=$(asset_size "$url" gzip)
    brotli=$(asset_size "$url" br)
    printf "  %-30s  %8s KiB raw  %8s gzip  %8s Brotli\n" "$label" "$raw" "$gzip" "$brotli"
    ASSET_RESULTS+=("$(printf '{"name":"%s","raw_kb":%s,"gzip_kb":%s,"brotli_kb":%s}' "$label" "$raw" "$gzip" "$brotli")")
}

HOME_HTML=$(curl -fsS --max-time 60 "$TARGET/")
WASM_URL_PATH=$(grep -oEm1 'href="/static/pkg/replay_control_app(\.[a-f0-9]+)?\.wasm"' <<< "$HOME_HTML" | cut -d '"' -f2 | head -1) || {
    echo "Could not find the application bundle on Home. Check the target and session." >&2
    exit 1
}
measure_asset "WASM bundle" "$WASM_URL_PATH"
measure_asset "CSS" "/static/style.css"
measure_asset "Home HTML" "/"
measure_asset "Games NES HTML" "${system_prefix}nintendo_nes"
echo ""

BROWSER_RESULTS='[]'
if $BROWSER; then
    echo "=== Browser hydration (first visit and median of five repeats) ==="
    BROWSER_RESULTS=$(python3 "$(dirname "$0")/bench-browser.py" "$TARGET" "${BROWSER_PAGES[@]}")
fi

# ─── Part 3: Lighthouse (optional) ────────────────────────────────

declare -a LIGHTHOUSE_RESULTS=()

# Pick how to invoke lighthouse: prefer system install, fall back to npx.
LIGHTHOUSE_CMD=""
if command -v lighthouse &>/dev/null; then
    LIGHTHOUSE_CMD="lighthouse"
elif command -v npx &>/dev/null; then
    LIGHTHOUSE_CMD="npx -y lighthouse"
fi

# If no Chrome on PATH, try the Playwright-bundled one (handy on dev boxes
# that have run e2e tests but never installed Chrome system-wide).
if [[ $SKIP_LIGHTHOUSE == false && -z "${CHROME_PATH:-}" ]] && ! command -v chromium &>/dev/null && ! command -v google-chrome &>/dev/null; then
    PW_CHROME=$(ls -d "$HOME"/.cache/ms-playwright/chromium-*/chrome-linux*/chrome 2>/dev/null | sort -V | tail -1 || true)
    if [[ -n "$PW_CHROME" && -x "$PW_CHROME" ]]; then
        export CHROME_PATH="$PW_CHROME"
    fi
fi

if [[ "$SKIP_LIGHTHOUSE" == "false" ]] && [[ -n "$LIGHTHOUSE_CMD" ]]; then
    echo "=== Lighthouse (headless Chrome via $LIGHTHOUSE_CMD) ==="
    [[ -n "${CHROME_PATH:-}" ]] && echo "    CHROME_PATH=$CHROME_PATH"
    echo ""

    run_lighthouse() {
        local label="$1"
        local url="$2"
        local tmp_json
        tmp_json=$(mktemp /tmp/lh-XXXXXX.json)

        $LIGHTHOUSE_CMD "$url" \
            --output=json \
            --output-path="$tmp_json" \
            --chrome-flags="--headless --no-sandbox --disable-dev-shm-usage --disable-gpu" \
            --only-categories=performance \
            --quiet 2>/dev/null || true

        if [[ -f "$tmp_json" ]] && python3 -c "import json; json.load(open('$tmp_json'))" 2>/dev/null; then
            local perf lcp cls tbt si
            perf=$(python3 -c "import json; d=json.load(open('$tmp_json')); print(d['categories']['performance']['score']*100)" 2>/dev/null || echo "N/A")
            lcp=$(python3 -c "import json; d=json.load(open('$tmp_json')); print(d['audits']['largest-contentful-paint']['numericValue'])" 2>/dev/null || echo "N/A")
            cls=$(python3 -c "import json; d=json.load(open('$tmp_json')); print(d['audits']['cumulative-layout-shift']['numericValue'])" 2>/dev/null || echo "N/A")
            tbt=$(python3 -c "import json; d=json.load(open('$tmp_json')); print(d['audits']['total-blocking-time']['numericValue'])" 2>/dev/null || echo "N/A")
            si=$(python3 -c "import json; d=json.load(open('$tmp_json')); print(d['audits']['speed-index']['numericValue'])" 2>/dev/null || echo "N/A")

            printf "  %-25s  Perf: %s  LCP: %s ms  CLS: %s  TBT: %s ms  SI: %s ms\n" \
                "$label" "$perf" "$lcp" "$cls" "$tbt" "$si"
            LIGHTHOUSE_RESULTS+=("$(printf '{"name":"%s","performance":%s,"lcp_ms":%s,"cls":%s,"tbt_ms":%s,"speed_index_ms":%s}' \
                "$label" "${perf:-0}" "${lcp:-0}" "${cls:-0}" "${tbt:-0}" "${si:-0}")")
        else
            printf "  %-25s  (failed)\n" "$label"
        fi

        rm -f "$tmp_json"
    }

    run_lighthouse "Home /" "${TARGET}/"
    run_lighthouse "Games NES" "${TARGET}${system_prefix}nintendo_nes"
    echo ""
elif [[ "$SKIP_LIGHTHOUSE" == "false" ]]; then
    echo "(Skipping Lighthouse — not installed)"
    echo ""
fi

# ─── Part 4: Load testing with ab (optional) ──────────────────────

declare -a LOADTEST_RESULTS=()

if [[ "$SKIP_AB" == "false" ]] && command -v ab &>/dev/null; then
    echo "=== Load Test (ab: 50 requests, 10 concurrent) ==="
    echo ""

    run_ab() {
        local label="$1"
        local url="$2"
        local ab_out
        local auth=()
        [[ -z ${BENCH_COOKIE:-} ]] || auth=(-C "$BENCH_COOKIE")
        ab_out=$(ab -l -n 50 -c 10 "${auth[@]}" "$url")
        if grep -Eq 'Non-2xx responses:|Failed requests: +[1-9]' <<< "$ab_out"; then
            echo "Unexpected response while testing $label" >&2
            return 1
        fi

        local rps mean_ms p95_ms
        rps=$(echo "$ab_out" | grep "Requests per second" | awk '{print $4}')
        mean_ms=$(echo "$ab_out" | grep "Time per request.*mean\b" | head -1 | awk '{print $4}')
        p95_ms=$(echo "$ab_out" | grep "95%" | awk '{print $2}')

        if [[ -n "$rps" ]]; then
            printf "  %-25s  %8s req/s  mean: %s ms  P95: %s ms\n" "$label" "$rps" "$mean_ms" "$p95_ms"
            LOADTEST_RESULTS+=("$(printf '{"name":"%s","rps":%s,"mean_ms":%s,"p95_ms":%s}' \
                "$label" "${rps:-0}" "${mean_ms:-0}" "${p95_ms:-0}")")
        else
            printf "  %-25s  (failed)\n" "$label"
        fi
    }

    run_ab "Home /" "${TARGET}/"
    run_ab "Games NES" "${TARGET}${system_prefix}nintendo_nes"
    echo ""
elif [[ "$SKIP_AB" == "false" ]]; then
    echo "(Skipping load test — ab not installed)"
    echo ""
fi

# ─── Write JSON results ───────────────────────────────────────────

{
    echo "{"
    echo "  \"timestamp\": \"$(date -Iseconds)\","
    echo "  \"target\": \"$TARGET\","
    [[ -n "$TAG" ]] && echo "  \"tag\": \"$TAG\","
    echo "  \"runs\": $RUNS,"
    echo "  \"browser\": $BROWSER_RESULTS,"

    echo "  \"endpoints\": ["
    for i in "${!ENDPOINT_RESULTS[@]}"; do
        [[ $i -lt $((${#ENDPOINT_RESULTS[@]}-1)) ]] && sep="," || sep=""
        echo "    ${ENDPOINT_RESULTS[$i]}${sep}"
    done
    echo "  ],"

    echo "  \"assets\": ["
    for i in "${!ASSET_RESULTS[@]}"; do
        [[ $i -lt $((${#ASSET_RESULTS[@]}-1)) ]] && sep="," || sep=""
        echo "    ${ASSET_RESULTS[$i]}${sep}"
    done
    echo "  ],"

    echo "  \"lighthouse\": ["
    if [[ ${#LIGHTHOUSE_RESULTS[@]} -gt 0 ]]; then
        for i in "${!LIGHTHOUSE_RESULTS[@]}"; do
            [[ $i -lt $((${#LIGHTHOUSE_RESULTS[@]}-1)) ]] && sep="," || sep=""
            echo "    ${LIGHTHOUSE_RESULTS[$i]}${sep}"
        done
    fi
    echo "  ],"

    echo "  \"loadtest\": ["
    if [[ ${#LOADTEST_RESULTS[@]} -gt 0 ]]; then
        for i in "${!LOADTEST_RESULTS[@]}"; do
            [[ $i -lt $((${#LOADTEST_RESULTS[@]}-1)) ]] && sep="," || sep=""
            echo "    ${LOADTEST_RESULTS[$i]}${sep}"
        done
    fi
    echo "  ]"

    echo "}"
} > "$JSON_FILE"

echo "Results saved to: $JSON_FILE"
echo "Done."
