#!/usr/bin/env bash
# Install xmas-types the way a user would -- as a git dependency on a `types` branch -- with every
# package manager that is around, and type-check a file against what got installed.
#
# The branch is made from the committed HEAD with `git subtree split --prefix=types` (the same
# command .github/workflows/types.yml runs), pushed into a throwaway bare repository, and served
# over plain HTTP on localhost, so nothing leaves the machine and no real branch is touched.
#
# Uncommitted changes under types/ are not part of what is installed: commit first.
#
#   types/scripts/verify-git-install.sh            # npm, pnpm, bun -- whichever can be found
#   TOOLS="pnpm bun" types/scripts/verify-git-install.sh
#   KEEP=1 ...                                      # leave the temporary directory behind
set -euo pipefail

root="$(git -C "$(dirname "$0")" rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'kill "${server:-0}" 2>/dev/null || true; if [ -n "${KEEP:-}" ]; then echo "kept $work"; else rm -rf "$work"; fi' EXIT

split="$(git -C "$root" subtree split --prefix=types HEAD)"
git init -q --bare "$work/Xmas.JS.git"
git -C "$root" push -q "$work/Xmas.JS.git" "$split:refs/heads/types" "HEAD:refs/heads/master"
# As on GitHub, HEAD names a branch that exists: npm and pnpm read it while resolving `#types`.
git -C "$work/Xmas.JS.git" symbolic-ref HEAD refs/heads/master
# Served as plain files ("dumb" HTTP), which needs the index update-server-info writes.
git -C "$work/Xmas.JS.git" update-server-info

port=$((20000 + RANDOM % 20000))
python3 -m http.server "$port" --bind 127.0.0.1 --directory "$work" >/dev/null 2>&1 &
server=$!
for _ in $(seq 50); do
    curl -fs "http://127.0.0.1:$port/Xmas.JS.git/info/refs" >/dev/null && break
    sleep 0.1
done
url="git+http://127.0.0.1:$port/Xmas.JS.git#types"

run() {
    local tool="$1"
    case "$tool" in
        npm) if command -v npm >/dev/null; then npm "${@:2}"; else bun x npm "${@:2}"; fi ;;
        # `bun x pnpm` exits without a word; npm's exec runs it.
        pnpm) if command -v pnpm >/dev/null; then pnpm "${@:2}"; else run npm exec --yes -- pnpm "${@:2}"; fi ;;
        bun) bun "${@:2}" ;;
    esac
}

failed=()
for tool in ${TOOLS:-npm pnpm bun}; do
    dir="$work/consumer-$tool"
    mkdir -p "$dir/src"
    cat > "$dir/package.json" <<JSON
{ "name": "consumer", "private": true, "type": "module",
  "devDependencies": { "xmas-types": "$url" } }
JSON
    cat > "$dir/tsconfig.json" <<'JSON'
{ "compilerOptions": { "target": "esnext", "lib": ["esnext"], "module": "preserve",
    "moduleResolution": "bundler", "types": ["xmas-types"], "strict": true, "noEmit": true },
  "include": ["src"] }
JSON
    cat > "$dir/src/main.ts" <<'TS'
import { readFileSync } from "node:fs";
import { serve } from "xmas:server";
const text: string = readFileSync("package.json", "utf8");
const response: Response = await fetch("https://example.com");
const buffer: Buffer = Buffer.from(text);
const now: Temporal.Instant = Temporal.Now.instant();
void serve; void response; void buffer; void now;
TS
    echo "== $tool: install $url"
    # One step after another with `&&`: `set -e` does not reach inside a subshell whose status is tested.
    (
        cd "$dir" &&
        case "$tool" in
            # npm 12 refuses git dependencies unless told otherwise.
            npm) run npm install --allow-git=root --no-audit --no-fund ;;
            pnpm) run pnpm install ;;
            bun) run bun install ;;
        esac &&
        test -f node_modules/xmas-types/index.d.ts &&
        "$root/types/test/node_modules/.bin/tsc" -p .
    ) && echo "== $tool: ok" || { echo "== $tool: FAILED"; failed+=("$tool"); }
done

if [ ${#failed[@]} -gt 0 ]; then
    echo "failed: ${failed[*]}" >&2
    exit 1
fi
echo "every tool installed the types branch and tsc passed"
