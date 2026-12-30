#!/usr/bin/env bash
set -euo pipefail

key=packaging/replay-control.asc
if [[ ! -e $key ]]; then
    echo 'No release certificate. Update Now will be unavailable in this local build.' >&2
    exit 0
fi
gpg --batch --dearmor < "$key" > "${1:?package root required}/usr/share/replay-control/replay-control.gpg"
