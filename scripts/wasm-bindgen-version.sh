#!/usr/bin/env bash
set -euo pipefail

# wasm-bindgen's CLI and the Rust crate must use the same schema version.
awk -F '"' '
    /^name = "wasm-bindgen"$/ { found = 1; next }
    found && /^version = / { version = $2; count++; found = 0 }
    END {
        if (count != 1) {
            print "Expected one wasm-bindgen version in Cargo.lock" > "/dev/stderr"
            exit 1
        }
        print version
    }
' "$(dirname "$0")/../Cargo.lock"
