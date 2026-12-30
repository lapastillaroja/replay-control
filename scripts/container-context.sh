#!/usr/bin/env bash
# Stage only the files needed by the standalone image.
set -euo pipefail
context=${1:?usage: container-context.sh NEW_DIRECTORY PACKAGE.deb ...}
shift
(( $# > 0 )) || { echo "Provide at least one Debian package" >&2; exit 1; }
mkdir "$context"
cp packaging/docker/Dockerfile "$context/"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
version=
for deb in "$@"; do
    arch=$(dpkg-deb -f "$deb" Architecture)
    current=$(dpkg-deb -f "$deb" Version)
    [[ $(dpkg-deb -f "$deb" Package) == replay-control && $arch =~ ^(amd64|arm64)$ &&
       ${version:-$current} == "$current" ]] || { echo "Unexpected package: $deb" >&2; exit 1; }
    version=$current
    mkdir "$context/$arch"
    dpkg-deb -x "$deb" "$work/$arch"
    usr=$work/$arch/usr
    cp "$usr/bin/replay-control-app" "$usr/share/replay-control/catalog.sqlite" \
       "$usr/share/doc/replay-control/LICENSE" "$context/$arch/"
    cp -r "$usr/share/replay-control/site" "$context/$arch/"
done
