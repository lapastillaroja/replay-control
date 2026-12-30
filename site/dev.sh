#!/bin/bash
# Serve the docs site locally.
#
# Usage:
#   ./dev.sh                          # default: baseURL uses host LAN IP (192.168.10.4)
#   ./dev.sh --host 192.168.1.50      # override the host/IP in baseURL
#   ./dev.sh --localhost              # localhost only (SRI/CORS safe)
#   ./dev.sh --lan                    # auto-detect via `hostname -I` (broken inside podman)
#   ./dev.sh --root                    # preview the custom domain at /
#   ./dev.sh --port 8000              # custom port
set -euo pipefail

PREFIX="/replay-control/"
PORT="1313"
MODE="host"
HOST="192.168.10.4"

while [[ $# -gt 0 ]]; do
    case "$1" in
        --root)      PREFIX="/"; shift ;;
        --lan)       MODE="lan"; shift ;;
        --localhost) MODE="local"; shift ;;
        --host)      HOST="$2"; MODE="host"; shift 2 ;;
        --port)      PORT="$2"; shift 2 ;;
        *)           PORT="$1"; shift ;;
    esac
done

if [[ "$MODE" == "lan" ]]; then
    HOST=$(hostname -I | awk '{print $1}')
elif [[ "$MODE" == "local" ]]; then
    HOST="localhost"
fi
BASE="http://${HOST}:${PORT}${PREFIX}"
BIND="0.0.0.0"

echo "Serving at: ${BASE}"
cd "$(dirname "$0")"

# Build the Pagefind search index so /pagefind/* assets are served in dev.
# Hugo's `hugo server` doesn't run pagefind; without this, search 404s.
echo "Building Pagefind index..."
hugo --quiet --gc --baseURL "$BASE" --destination public-pagefind
npx -y pagefind --site public-pagefind --output-path static/pagefind --quiet
rm -rf public-pagefind

# Keep LAN URLs and assets separate from production builds in public/.
exec hugo server \
    --renderToMemory \
    --port "$PORT" \
    --bind "$BIND" \
    --baseURL "$BASE" \
    --appendPort=false \
    --disableFastRender \
    --disableLiveReload \
    --noHTTPCache
