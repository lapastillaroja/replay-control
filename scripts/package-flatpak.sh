#!/usr/bin/env bash
set -euo pipefail

source "$(dirname "$0")/desktop-package.sh"
command -v flatpak >/dev/null || {
    echo 'flatpak is required.' >&2
    exit 1
}
python3 - <<'PY'
import sqlite3

with sqlite3.connect("file:catalog.sqlite?mode=ro", uri=True) as catalog:
    if catalog.execute("PRAGMA journal_mode").fetchone()[0] != "delete":
        raise SystemExit("The catalog must use DELETE journal mode for Flatpak's read-only /app filesystem. Rebuild it with build.sh.")
PY

id=io.github.lapastillaroja.ReplayControl
build="$work/build"
files="$build/files"
share="$files/share"
mkdir -p "$build"
cat > "$build/metadata" <<EOF
[Application]
name=$id
runtime=org.freedesktop.Platform/x86_64/25.08
EOF
install -Dm755 "$binary" "$files/bin/replay-control-app"
install -Dm755 packaging/flatpak/replay-control "$files/bin/replay-control"
install -Dm644 catalog.sqlite "$share/replay-control/catalog.sqlite"
cp -a "$site" "$share/replay-control/site"
install -Dm644 "packaging/flatpak/$id.desktop" "$share/applications/$id.desktop"
install -Dm644 "packaging/flatpak/$id.metainfo.xml" "$share/metainfo/$id.metainfo.xml"
install -Dm644 packaging/flatpak/icon-128.png "$share/icons/hicolor/128x128/apps/$id.png"

appstreamcli compose --no-net --prefix=/ --origin="$id" \
    --data-dir="$share/app-info/xmls" --icons-dir="$share/app-info/icons/flatpak" "$files"
flatpak build-finish --command=replay-control --share=network "$build"
flatpak build-export "$work/repo" "$build"
output="$output_dir/replay-control-${version}-x86_64.flatpak"
flatpak build-bundle "$work/repo" "$output" "$id" \
    --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo
echo "Built $output"
