#!/usr/bin/env bash
# Check the workspace for every target we ship, in one command.
#
# `cargo check` does not link, so the Rust side needs no cross linker. The C side does need a
# compiler for the target: rusqlite (`bundled`, default `sqlite` feature) builds sqlite3.c in its
# build script, so a target this machine's cc cannot compile for fails here (from linux: apple
# wants `-arch`, msvc wants cl.exe). Run it where such a compiler exists, or read a failure in
# libsqlite3-sys's build script as "no cross C compiler", not as a bug in our code. CI does not use
# this script: it checks each target on a native runner (.github/workflows/ci.yml).
#
# CARGO_CMD names the command that runs `check`, `cargo` by default; set it to `mbx` to send the
# compilations through its cache.

set -euo pipefail

cd "$(dirname "$0")/.."

targets=(
    aarch64-apple-darwin
    x86_64-unknown-linux-gnu
    x86_64-pc-windows-msvc
)

cargo_cmd=${CARGO_CMD:-cargo}
failed=()

for target in "${targets[@]}"; do
    printf '\n=== %s\n' "$target"
    if "$cargo_cmd" check --workspace --all-targets --target "$target"; then
        printf '    ok\n'
    else
        failed+=("$target")
    fi
done

if [ ${#failed[@]} -ne 0 ]; then
    printf '\nthese targets do not compile: %s\n' "${failed[*]}" >&2
    exit 1
fi

printf '\nall %d targets compile\n' "${#targets[@]}"
