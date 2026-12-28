#!/bin/bash
set -euo pipefail
source "$(dirname "$0")/bench-paths.sh"

# Load test script for Replay Control App using Apache Bench (ab).
# Tests multiple endpoints at increasing concurrency levels, runs a mixed
# concurrent test, and produces a summary table plus raw output file.

TARGET="${1:-http://replay.local:8080}"
DESCRIPTION="${2:-}"
REQUESTS=50
export LC_ALL=C

# When the target is HTTPS (Pi with https-by-default), accept its self-signed
# cert; when BENCH_COOKIE is set (e.g. BENCH_COOKIE="ReplayControlSession=..."),
# send it so authenticated routes return real pages instead of a 401. Mirrors
# bench.sh's HTTPS/auth handling.
AB_COOKIE_ARGS=()
CURL_TLS_ARGS=()
if [[ "$TARGET" == https://* ]]; then
    if [[ -n ${BENCH_CA_CERT:-} ]]; then
        CURL_TLS_ARGS+=(--cacert "$BENCH_CA_CERT")
    else
        CURL_TLS_ARGS+=(--insecure)
    fi
fi
if [[ -n "${BENCH_COOKIE:-}" ]]; then
    AB_COOKIE_ARGS=(-C "$BENCH_COOKIE")
    CURL_TLS_ARGS+=(--cookie "$BENCH_COOKIE")
fi
TIMESTAMP=$(date +%Y%m%d-%H%M%S)
REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
RESULTS_DIR="${REPO_ROOT}/tools/bench-results"
mkdir -p "$RESULTS_DIR"
RAW_FILE="${RESULTS_DIR}/load-test-raw-${TIMESTAMP}.txt"

# Capture git info for traceability
GIT_HASH=$(git -C "$REPO_ROOT" rev-parse --short HEAD 2>/dev/null || echo "unknown")
GIT_SUBJECT=$(git -C "$REPO_ROOT" log -1 --format='%s' 2>/dev/null || echo "unknown")

# Endpoints to test
declare -a EP_LABELS=(
    "Homepage (heavy SSR)"
    "Search: mario (common)"
    "Search: sonic (common)"
    "Search: street fighter (multi-word)"
    "Search: an (broad)"
    "SNES"
    "Mega Drive"
    "Game detail"
)
declare -a EP_PATHS=(
    "/"
    "/search?q=mario"
    "/search?q=sonic"
    "/search?q=street%20fighter"
    "/search?q=an"
    "${system_prefix}nintendo_snes"
    "${system_prefix}sega_smd"
    "${BENCH_GAME_PATH:-/games/nintendo_snes/Super%20Mario%20World%20(USA).sfc}"
)

EP_LABELS+=("Favourites")
EP_PATHS+=("/favorites")
if $playlists; then
    EP_LABELS+=("Playlists")
    EP_PATHS+=("/playlists")
    for key in PLAYLIST SMART_PLAYLIST; do
        var="BENCH_${key}_PATH"
        if [[ -n ${!var:-} ]]; then
            [[ ${!var} == /* ]] || { echo "Expected a relative path for $var" >&2; exit 1; }
            EP_LABELS+=("${key//_/ } detail")
            EP_PATHS+=("${!var}")
        fi
    done
fi

# Limit expensive queries to the levels used in the published measurements.
levels() {
    if [[ ${BENCH_FULL_SWEEP:-0} == 1 || $1 == 0 ]]; then
        echo "${CONCURRENCIES[*]}"
    else
        echo '1 5 10'
    fi
}

# Concurrency levels to test
CONCURRENCIES=(1 5 10 20 30)

# ─── Helpers ──────────────────────────────────────────────────────────

log() {
    echo "$@" | tee -a "$RAW_FILE"
}

log_raw() {
    echo "$@" >> "$RAW_FILE"
}

run_ab() {
    local url="$1"
    local concurrency="$2"
    local requests="$3"
    local output
    output=$(ab -l -n "$requests" -c "$concurrency" "${AB_COOKIE_ARGS[@]}" "$url" 2>&1) || {
        echo "Apache Bench failed for $url" >&2
        return 1
    }
    if ! awk -v n="$requests" '
        /^Complete requests:/ { complete=$3 }
        /^Failed requests:/ { failed=$3 }
        /^Non-2xx responses:/ { bad=$3 }
        END { exit !(complete == n && failed == 0 && bad == 0) }
    ' <<< "$output"; then
        echo "Incomplete or unsuccessful responses for $url at c=$concurrency" >&2
        return 1
    fi
    printf '%s\n' "$output"
}

extract_rps() {
    grep "Requests per second" <<< "$1" | awk '{print $4}' || echo "N/A"
}

extract_mean() {
    grep "Time per request.*mean\b" <<< "$1" | head -1 | awk '{print $4}' || echo "N/A"
}

extract_p50() {
    grep "50%" <<< "$1" | awk '{print $2}' || echo "N/A"
}

extract_p95() {
    grep "95%" <<< "$1" | awk '{print $2}' || echo "N/A"
}

extract_p99() {
    grep "99%" <<< "$1" | awk '{print $2}' || echo "N/A"
}

extract_failed() {
    grep "Failed requests" <<< "$1" | awk '{print $3}' || echo "N/A"
}

# ─── Pre-flight ───────────────────────────────────────────────────────

echo "Load test: $TARGET"
echo "Raw output: $RAW_FILE"
echo ""

: > "$RAW_FILE"
log "========================================================================"
log "Load Test — $(date -Iseconds)"
log "Target: $TARGET"
log "Git: ${GIT_HASH} — ${GIT_SUBJECT}"
[[ -n "$DESCRIPTION" ]] && log "Description: $DESCRIPTION"
log "Requests per test: $REQUESTS"
log "Concurrency levels: Home $(levels 0), other pages $(levels 1)"
log "========================================================================"
log ""

# Check reachability. Retry a few times: a single transient blip (a momentary
# TLS/connection hiccup) should not abort the whole run under `set -e`.
reachable=false
for _try in 1 2 3 4 5; do
    if curl -s -o /dev/null --max-time 10 "${CURL_TLS_ARGS[@]}" "$TARGET/" 2>/dev/null; then
        reachable=true; break
    fi
    sleep 2
done
if ! $reachable; then
    echo "ERROR: Server at $TARGET is not reachable (5 attempts)."
    exit 1
fi

# Warmup
echo "Warming up..."
for path in "${EP_PATHS[@]}"; do
    status=$(curl -sS -o /dev/null --max-time 60 -w '%{http_code}' "${CURL_TLS_ARGS[@]}" "${TARGET}${path}")
    [[ $status == 200 ]] || { echo "Warmup failed for $path (HTTP $status)" >&2; exit 1; }
done
echo ""

# ─── Per-endpoint tests at each concurrency level ─────────────────────

# Store results for summary: results[endpoint_idx,concurrency] = "rps mean p50 p95 p99 failed"
declare -A RESULTS

for ep_idx in "${!EP_LABELS[@]}"; do
    label="${EP_LABELS[$ep_idx]}"
    path="${EP_PATHS[$ep_idx]}"
    url="${TARGET}${path}"

    echo "Testing: $label"
    log "────────────────────────────────────────────────────────────────────────"
    log "Endpoint: $label"
    log "URL: $url"
    log "────────────────────────────────────────────────────────────────────────"
    log ""

    for c in $(levels "$ep_idx"); do
        echo "  c=$c ..."
        log "--- n=$REQUESTS c=$c ---"
        log ""

        ab_out=$(run_ab "$url" "$c" "$REQUESTS")
        log_raw "$ab_out"
        log ""

        rps=$(extract_rps "$ab_out")
        mean=$(extract_mean "$ab_out")
        p50=$(extract_p50 "$ab_out")
        p95=$(extract_p95 "$ab_out")
        p99=$(extract_p99 "$ab_out")
        failed=$(extract_failed "$ab_out")

        RESULTS["${ep_idx},${c}"]="$rps $mean $p50 $p95 $p99 $failed"
    done
    echo ""
done

# ─── Mixed concurrent test ────────────────────────────────────────────

MIXED_CONCURRENCY=5
MIXED_REQUESTS=50

echo "Testing: Mixed concurrent (4 endpoints at c=$MIXED_CONCURRENCY)"
log "════════════════════════════════════════════════════════════════════════"
log "Mixed Concurrent Test"
log "4 endpoints simultaneously, each at n=$MIXED_REQUESTS c=$MIXED_CONCURRENCY"
log "════════════════════════════════════════════════════════════════════════"
log ""

# Use first 4 endpoints for mixed test
declare -a MIXED_PIDS=()
mixed_dir=$(mktemp -d)
trap 'rm -rf "$mixed_dir"' EXIT

for i in 0 1 2 3; do
    url="${TARGET}${EP_PATHS[$i]}"
    run_ab "$url" "$MIXED_CONCURRENCY" "$MIXED_REQUESTS" > "$mixed_dir/$i" &
    MIXED_PIDS+=($!)
done

# Wait for all to finish
for pid in "${MIXED_PIDS[@]}"; do
    wait "$pid"
done

declare -A MIXED_RESULTS

for i in 0 1 2 3; do
    label="${EP_LABELS[$i]}"
    ab_out=$(<"$mixed_dir/$i")

    log "--- Mixed: $label (n=$MIXED_REQUESTS c=$MIXED_CONCURRENCY) ---"
    log ""
    log_raw "$ab_out"
    log ""

    rps=$(extract_rps "$ab_out")
    mean=$(extract_mean "$ab_out")
    p50=$(extract_p50 "$ab_out")
    p95=$(extract_p95 "$ab_out")
    p99=$(extract_p99 "$ab_out")
    failed=$(extract_failed "$ab_out")

    MIXED_RESULTS["$i"]="$rps $mean $p50 $p95 $p99 $failed"

done

echo ""

# ─── Summary table ────────────────────────────────────────────────────

print_summary() {
    local dest="$1"  # "both" or "raw"

    out() {
        if [[ "$dest" == "both" ]]; then
            echo "$@" | tee -a "$RAW_FILE"
        else
            echo "$@" >> "$RAW_FILE"
        fi
    }

    out ""
    out "========================================================================"
    out "SUMMARY"
    out "========================================================================"
    out ""

    for ep_idx in "${!EP_LABELS[@]}"; do
        label="${EP_LABELS[$ep_idx]}"
        out "$label"
        out "$(printf "  %-5s  %10s  %10s  %10s  %10s  %10s  %7s" "Conc" "Req/s" "Mean(ms)" "P50(ms)" "P95(ms)" "P99(ms)" "Failed")"
        out "$(printf "  %-5s  %10s  %10s  %10s  %10s  %10s  %7s" "----" "-----" "--------" "-------" "-------" "-------" "------")"

        for c in $(levels "$ep_idx"); do
            data="${RESULTS["${ep_idx},${c}"]:-N/A N/A N/A N/A N/A N/A}"
            read -r rps mean p50 p95 p99 failed <<< "$data"
            out "$(printf "  %-5s  %10s  %10s  %10s  %10s  %10s  %7s" "$c" "$rps" "$mean" "$p50" "$p95" "$p99" "$failed")"
        done
        out ""
    done

    out "Mixed Concurrent Test (4 endpoints simultaneously, c=$MIXED_CONCURRENCY)"
    out "$(printf "  %-30s  %10s  %10s  %10s  %10s  %10s  %7s" "Endpoint" "Req/s" "Mean(ms)" "P50(ms)" "P95(ms)" "P99(ms)" "Failed")"
    out "$(printf "  %-30s  %10s  %10s  %10s  %10s  %10s  %7s" "--------" "-----" "--------" "-------" "-------" "-------" "------")"

    for i in 0 1 2 3; do
        label="${EP_LABELS[$i]}"
        data="${MIXED_RESULTS["$i"]:-N/A N/A N/A N/A N/A N/A}"
        read -r rps mean p50 p95 p99 failed <<< "$data"
        out "$(printf "  %-30s  %10s  %10s  %10s  %10s  %10s  %7s" "$label" "$rps" "$mean" "$p50" "$p95" "$p99" "$failed")"
    done
    out ""
}

print_summary "both"

log "========================================================================"
log "End of load test — $(date -Iseconds)"
log "========================================================================"

echo "Raw output saved to: $RAW_FILE"
echo "Done."
