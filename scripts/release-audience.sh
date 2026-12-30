#!/usr/bin/env bash
set -euo pipefail
tag=${1:?Expected release tag}
metadata=$(cargo metadata --no-deps --format-version 1 |
    jq -er '.packages[] | select(.name == "replay-control-app") |
        ["v" + .version, .metadata.release.audience] | @tsv')
IFS=$'\t' read -r target audience <<< "$metadata"
[[ "$tag" == "$target" && "$tag" =~ ^v2\.[0-9]+\.[0-9]+(-beta\.[0-9]+)?$ ]] || {
    echo "Release tag $tag does not match app version $target" >&2
    exit 1
}
case "$audience" in
    public|insiders) ;;
    testers) [[ "$tag" == *-beta.* ]] || { echo "Test invitations require a beta" >&2; exit 1; } ;;
    *) echo "Unknown release audience: $audience" >&2; exit 1 ;;
esac
echo "$audience"
