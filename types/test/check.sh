#!/usr/bin/env bash
# Type-check the usage files in src/ against the package one directory up.
#
# The package is referenced by a local path: node_modules/xmas-types is a symlink to types/, so what
# is checked is the working tree, not a copy. TypeScript comes from whichever of bun or npm is around.
set -euo pipefail
cd "$(dirname "$0")"

if [ ! -x node_modules/.bin/tsc ]; then
    if command -v bun >/dev/null; then bun install --no-save; else npm install --no-audit --no-fund; fi
fi
# A `file:..` dependency would be copied (or linked file by file) by some package managers; a
# symlink is the same thing for every one of them.
rm -rf node_modules/xmas-types
ln -s ../.. node_modules/xmas-types

./node_modules/.bin/tsc -p .
./node_modules/.bin/tsc -p runner
echo "types/test: tsc --noEmit passed"
