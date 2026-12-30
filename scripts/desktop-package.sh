# Shared x86_64 inputs for the RPM and Flatpak builders.
target_root=${CARGO_TARGET_DIR:-target}
site="$target_root/site"
binary="$target_root/release/replay-control-app"
output_dir=.
if [[ $# -eq 3 && $1 == --dev ]]; then
    binary=$2
    output_dir=$3
    mkdir -p "$output_dir"
    version=$(bash "$(dirname "$0")/app-version.sh")
elif [[ $# -le 1 && ${1:-} != --dev ]]; then
    version=${1:-$(bash "$(dirname "$0")/app-version.sh")}
else
    echo "usage: $0 [VERSION] | --dev BINARY OUTPUT_DIR" >&2
    exit 1
fi
version=${version#v}
[[ -s "$binary" && -s catalog.sqlite && -d "$site/pkg" ]] || {
    echo 'Build the amd64 server, site, and catalog before packaging.' >&2
    exit 1
}
[[ $(LC_ALL=C readelf -h "$binary") == *"Machine:"*"X86-64"* ]] || {
    echo "Expected an x86_64 binary" >&2
    exit 1
}
"$(dirname "$0")/verify-package-server-routes.sh" "$binary" "$site"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
if [[ ${1:-} == --dev ]]; then
    strip --strip-unneeded -o "$work/replay-control-app" "$binary"
    binary="$work/replay-control-app"
fi
