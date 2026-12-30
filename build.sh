#!/bin/bash
set -euo pipefail

CRATE="replay-control-app"
CRATE_SNAKE="${CRATE//-/_}"
TARGET_DIR="${CARGO_TARGET_DIR:-target}"
OUT_DIR="$TARGET_DIR/site"
PKG_DIR="$OUT_DIR/pkg"
TARGET=""
TARGET_SET=false
SERVER_ONLY=false
SITE_ONLY=false

# Parse arguments
while [[ $# -gt 0 ]]; do
    case "$1" in
        --target)
            [[ $# -ge 2 ]] || { echo "Missing target after --target" >&2; exit 1; }
            TARGET="$2"
            TARGET_SET=true
            shift 2 ;;
        aarch64)   TARGET="aarch64-unknown-linux-gnu"; TARGET_SET=true; shift ;;
        amd64)
            if [[ "$(uname -m)" != "x86_64" ]]; then
                echo "amd64 builds require an x86_64 build host" >&2
                exit 1
            fi
            TARGET=""; TARGET_SET=true; shift ;;
        --server-only) SERVER_ONLY=true; shift ;;
        --site-only) SITE_ONLY=true; shift ;;
        *) echo "Unknown build argument: $1" >&2; exit 1 ;;
    esac
done

if [[ "$SERVER_ONLY" == true && "$SITE_ONLY" == true ]]; then
    echo "--server-only and --site-only cannot be combined" >&2
    exit 1
fi

# Allow TARGET env var as well
if [[ "$TARGET_SET" == false ]]; then
    TARGET="${BUILD_TARGET:-}"
fi

if [[ "$SERVER_ONLY" == true && ! -d "${CARGO_TARGET_DIR:-target}/site/pkg" ]]; then
    echo "--server-only requires an existing site build" >&2
    exit 1
fi

if [[ "$SERVER_ONLY" == false ]]; then

# ── Download data files if missing ─────────────────────────────────
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

if [[ "${SKIP_DATA:-}" == "1" ]]; then
    echo "==> SKIP_DATA=1: skipping data download + catalog rebuild."
else
    catalog_args=(--output catalog.sqlite)

    if [[ "${BUILD_CATALOG_STUB:-}" == "1" ]]; then
        # Build from the committed crates/core/fixtures/ tree instead
        # of data/upstream — no downloads, no third-party hosts, no TGDB key.
        # Only a handful of games, so this validates that the build pipeline
        # itself works (compiles, links, wasm-opts); it does not validate real
        # catalog coverage. See test-full.yml for the full-data build that does.
        echo "==> BUILD_CATALOG_STUB=1: building catalog from crates/core/fixtures (no downloads)."
        catalog_args+=(--stub)
    else
        # Probe every downloaded input the catalog's preflight requires (mirror of
        # build-catalog REQUIRED_SOURCES). Downloaded inputs live under
        # data/upstream; data/wikidata is committed. Checking only a subset lets a
        # partial cache (e.g. fbneo present but mame/no-intro/catver missing after a
        # failed step) report "present" and then fail preflight, so list them all.
        # TGDB lookups are handled separately below (they need an API key).
        data_missing=false
        for req in \
            upstream/fbneo-arcade.dat \
            upstream/mame2003plus.xml \
            upstream/mame0289-arcade.xml \
            upstream/no-intro \
            upstream/scummvm-names.json \
            upstream/thegamesdb-latest.json \
            upstream/catver.ini \
            upstream/catver-mame-current.ini \
            upstream/nplayers.ini \
            upstream/libretro-meta/maxusers \
            upstream/libretro-meta/genre \
            upstream/amiga/whdload_db.xml \
            upstream/mister-manuals \
            upstream/retrokit-manuals \
            wikidata/series.json; do
            [[ ! -e "$SCRIPT_DIR/data/$req" ]] && data_missing=true
        done

        if [[ "$data_missing" == "true" ]]; then
            echo "==> Downloading data files..."
            bash "$SCRIPT_DIR/scripts/download-arcade-data.sh"
            bash "$SCRIPT_DIR/scripts/download-metadata.sh"
            mkdir -p "$SCRIPT_DIR/data/wikidata"
            if [[ ! -s "$SCRIPT_DIR/data/wikidata/series.json" ]]; then
                if [[ "${CI:-}" == "true" ]]; then
                    echo "ERROR: data/wikidata/series.json is missing or empty." >&2
                    echo "Release builds use the committed Wikidata snapshot and must not query live SPARQL." >&2
                    exit 1
                fi
                python3 "$SCRIPT_DIR/scripts/wikidata-series-extract.py" > "$SCRIPT_DIR/data/wikidata/series.json"
            fi
            echo "    Data files ready."
        else
            echo "==> Data files present, skipping download."
        fi

        # TGDB ID→name lookups (developer/publisher/genre). These need a TheGamesDB
        # API key; download-tgdb-lookups.sh sources scripts/.env. When no key is
        # configured the lookups are skipped — build-catalog then fails its strict
        # preflight (a partial catalog with empty developers/publishers is a
        # shipping defect). Pass --allow-partial deliberately for a keyless build.
        if [[ ! -s "$SCRIPT_DIR/data/upstream/tgdb-developers.json" ]]; then
            echo "==> Fetching TGDB lookup tables..."
            if bash "$SCRIPT_DIR/scripts/download-tgdb-lookups.sh"; then
                echo "    TGDB lookups ready."
            else
                echo "    WARNING: no TGDB API key — developer/publisher data will be missing." >&2
                echo "    Set TGDB_API_KEY (scripts/.env) or pass BUILD_CATALOG_ALLOW_PARTIAL=1." >&2
            fi
        fi

        [[ "${BUILD_CATALOG_ALLOW_PARTIAL:-}" == "1" ]] && catalog_args+=(--allow-partial)
    fi

    echo "==> Building game catalog..."
    if ! cargo run --release -p build-catalog -- "${catalog_args[@]}"; then
        echo "ERROR: catalog build failed" >&2
        exit 1
    fi
fi

echo "==> Building WASM (hydrate)..."
cargo build -p "$CRATE" --lib \
  --target wasm32-unknown-unknown \
  --profile wasm-release \
  --features hydrate \
  --no-default-features

echo "==> Running wasm-bindgen..."
mkdir -p "$PKG_DIR"
# A previous dev build can leave extra bundles that would ship in every package.
rm -f "$PKG_DIR/$CRATE_SNAKE."*.wasm{,.gz,.br} "$PKG_DIR/$CRATE_SNAKE."*.js
wasm-bindgen \
  "$TARGET_DIR/wasm32-unknown-unknown/wasm-release/${CRATE_SNAKE}.wasm" \
  --out-dir "$PKG_DIR" \
  --out-name "${CRATE_SNAKE}" \
  --target web \
  --no-typescript

# Optimize the WASM with wasm-opt. Required for release builds — fail loudly
# rather than silently shipping an unoptimized (much larger) bundle.
WASM_FILE="$PKG_DIR/${CRATE_SNAKE}_bg.wasm"
JS_FILE="$PKG_DIR/${CRATE_SNAKE}.js"
if ! command -v wasm-opt &>/dev/null; then
    echo "ERROR: wasm-opt not found — required to optimize the release WASM." >&2
    echo "       Install binaryen (e.g. 'apt-get install binaryen'); CI installs it in build-release.yml." >&2
    exit 1
fi
echo "==> Running wasm-opt -Oz..."
BEFORE=$(stat -c%s "$WASM_FILE" 2>/dev/null || echo 0)
wasm-opt -Oz \
    --enable-bulk-memory \
    --enable-nontrapping-float-to-int \
    --enable-sign-ext \
    --enable-mutable-globals \
    "$WASM_FILE" -o "$WASM_FILE"
AFTER=$(stat -c%s "$WASM_FILE" 2>/dev/null || echo 0)
echo "    WASM: ${BEFORE} -> ${AFTER} bytes ($(( (BEFORE - AFTER) * 100 / BEFORE ))% reduction)"

# Content-hash assets for cache busting (Leptos hash_files convention).
echo "==> Hashing assets..."
WASM_HASH=$(sha256sum "$WASM_FILE" | cut -c1-16)
HASHED_WASM="$PKG_DIR/${CRATE_SNAKE}.${WASM_HASH}.wasm"
mv "$WASM_FILE" "$HASHED_WASM"
sed -i "s|${CRATE_SNAKE}_bg\.wasm|${CRATE_SNAKE}.${WASM_HASH}.wasm|g" "$JS_FILE"
JS_HASH=$(sha256sum "$JS_FILE" | cut -c1-16)
HASHED_JS="$PKG_DIR/${CRATE_SNAKE}.${JS_HASH}.js"
mv "$JS_FILE" "$HASHED_JS"
printf 'js: %s\nwasm: %s\n' "$JS_HASH" "$WASM_HASH" > "$OUT_DIR/hash.txt"
echo "    js:   ${JS_HASH}"
echo "    wasm: ${WASM_HASH}"

# Pre-compress the WASM for static serving (the server prefers .br, then .gz,
# then the raw file). A release build must produce the brotli variant, so fail
# loudly if the tool is missing rather than silently shipping without it — the
# server's gzip fallback exists only for dev builds and non-brotli clients.
echo "==> Pre-compressing WASM..."
gzip -9 -k -f "$HASHED_WASM"
GZ_SIZE=$(stat -c%s "${HASHED_WASM}.gz" 2>/dev/null || echo 0)
echo "    ${HASHED_WASM}.gz: ${GZ_SIZE} bytes"
if ! command -v brotli >/dev/null 2>&1; then
    echo "ERROR: brotli not found — required to pre-compress the release WASM." >&2
    echo "       Install it (e.g. 'apt-get install brotli'); CI installs it in build-release.yml." >&2
    exit 1
fi
brotli -q 11 -k -f "$HASHED_WASM"
BR_SIZE=$(stat -c%s "${HASHED_WASM}.br" 2>/dev/null || echo 0)
echo "    ${HASHED_WASM}.br: ${BR_SIZE} bytes"

# Copy static assets
cat crates/app/style/_*.css > "$OUT_DIR/style.css"
rm -rf "$OUT_DIR/icons" "$OUT_DIR/branding"
cp -r "crates/app/static/icons" "$OUT_DIR/icons" 2>/dev/null || true
cp -r "crates/app/static/branding" "$OUT_DIR/branding" 2>/dev/null || true

fi

if [[ "$SITE_ONLY" == true ]]; then
    echo "Done! Site: $OUT_DIR/"
    exit 0
fi

echo "==> Building server (ssr)..."
if [[ -n "$TARGET" ]]; then
    echo "    Target: $TARGET"

    # For aarch64 cross-compilation, ensure C headers are available.
    # The bundled SQLite in rusqlite needs libc headers for the target.
    if [[ "$TARGET" == "aarch64-unknown-linux-gnu" ]]; then
        AARCH64_SYSROOT="${AARCH64_SYSROOT:-}"
        if [[ -z "$AARCH64_SYSROOT" ]]; then
            # Auto-detect sysroot location (varies by distro):
            #   Fedora: /usr/aarch64-linux-gnu/sys-root/usr/include/stdio.h
            #   Ubuntu: /usr/aarch64-linux-gnu/usr/include/stdio.h
            #           or /usr/aarch64-linux-gnu/include/stdio.h
            for _sysroot in "/usr/aarch64-linux-gnu/sys-root" "/usr/aarch64-linux-gnu"; do
                for _inc in "$_sysroot/usr/include" "$_sysroot/include"; do
                    if [[ -f "$_inc/stdio.h" ]]; then
                        AARCH64_SYSROOT="$_sysroot"
                        break 2
                    fi
                done
            done
        fi
        if [[ -z "$AARCH64_SYSROOT" ]]; then
            echo ""
            echo "    ERROR: aarch64 sysroot not found."
            echo "    Searched: /usr/aarch64-linux-gnu/sys-root (Fedora)"
            echo "             /usr/aarch64-linux-gnu (Ubuntu/Debian)"
            echo "    Set AARCH64_SYSROOT to override. See CONTRIBUTING.md for cross-compilation setup."
            echo ""
            exit 1
        fi
        echo "    Sysroot: $AARCH64_SYSROOT"
    fi

    cargo build -p "$CRATE" --bin "$CRATE" \
      --release \
      --target "$TARGET" \
      --features ssr \
      --no-default-features
    BIN_PATH="$TARGET_DIR/$TARGET/release/$CRATE"
else
    cargo build -p "$CRATE" --bin "$CRATE" \
      --release \
      --features ssr \
      --no-default-features
    BIN_PATH="$TARGET_DIR/release/$CRATE"
fi

echo ""
echo "Done!"
echo "  Binary: $BIN_PATH"
echo "  Site:   $OUT_DIR/"

if [[ -n "$TARGET" ]]; then
    echo ""
    echo "Deploy to Pi with:"
    echo "  ./scripts/package-deb.sh arm64"
    echo "  bash install.sh --package replay-control_$(bash scripts/app-version.sh)_arm64.deb --ip replay.local"
else
    echo ""
    echo "Run with:"
    echo "  ./$BIN_PATH --storage-path /path/to/replayos --site-root $OUT_DIR"
fi
