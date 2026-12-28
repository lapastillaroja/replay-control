# Shared routes for HTTP, browser, CPU and concurrency measurements.
case "${BENCH_COMPARE:-}" in
    "")     system_prefix='/search?system='; playlists=true ;;
    1.x)    system_prefix='/games/'; playlists=false ;;
    modern) system_prefix='/search?system='; playlists=false ;;
    *) echo "BENCH_COMPARE must be 1.x or modern" >&2; exit 2 ;;
esac
