# xmas-types

TypeScript definitions for [Xmas.JS](https://github.com/LemonHX/Xmas.JS): its globals and every
module it builds in. It plays the part `bun-types` plays for Bun and `@types/node` for Node.

- **Globals**: `fetch`, `Request`, `Response`, `Headers`, `Blob`, `File`, `FormData`, the streams,
  `URL`, `TextEncoder`/`TextDecoder`, `AbortController`, `Event`/`EventTarget`, `DOMException`,
  `WebSocket`, `WebAssembly`, timers, `console`, `crypto`, `performance`, `structuredClone`,
  `process`, `Buffer`, `EventEmitter`, `require`/`module`/`__dirname` for CommonJS, and the
  zx-style shell globals (`$`, `cd`, `echo`, `which`, `fs`, `path`, ...).
- **Modules**: every name the runtime registers -- the Node-compatible ones under both spellings
  (`fs` and `node:fs`, `stream/web` and `node:stream/web`, ...), `cloudflare:sockets`, and the
  runtime's own `xmas:server`, `xmas:websocket`, `xmas:shell`, `xmas:sqlite`, `xmas:image`,
  `xmas:realm`, `xmas:semver` and `xmas:test`; and `xmas:ffi`, which only the libc build of
  xmas has.
- **ECMAScript** itself -- `Temporal` and `Intl` included -- is TypeScript's own `lib.esnext`; this
  package references it and adds nothing to it.

The definitions describe what Xmas.JS implements, not what Node does. A Node module here declares
the members the runtime really exports, and nothing else: `import { readv } from "node:fs"` is a
type error because Xmas.JS has no `readv`. Where an API exists but is partial or throws when called
(`node:tls`, `node:worker_threads`, `startTls()` on a socket, ...) its JSDoc says so.

## Install

The package is not on npm. It is installed from git, from the **`types` branch** of the repository,
whose root is this directory (CI keeps it in step with `types/` on `master`).

```sh
# pnpm
pnpm add -D xmas-types@github:LemonHX/Xmas.JS#types

# bun
bun add -d xmas-types@github:LemonHX/Xmas.JS#types

# npm (12 and later refuse git dependencies unless allowed)
npm install -D --allow-git=root xmas-types@github:LemonHX/Xmas.JS#types
```

or, in `package.json`:

```json
{
  "devDependencies": {
    "xmas-types": "github:LemonHX/Xmas.JS#types"
  }
}
```

Pin a commit instead of the branch with `github:LemonHX/Xmas.JS#<sha>`, where `<sha>` is a commit of
the `types` branch.

### Why a branch and not `#path:/types`

A git dependency on a subdirectory of the repository is not something the common tools agree on.
What was checked (pnpm 12.25, npm 12.2, bun 1.4, against a local repository):

| tool | `...#types` (branch) | `...#path:/types` (subdirectory) |
| --- | --- | --- |
| pnpm | works | works |
| npm | works, with `--allow-git=root` | **wrong package**: the subdirectory is ignored and the repository root is installed |
| bun | works | fails: `no commit matching "path:/types"` |
| `xmas install` | `Unsupported version prefix` | `Unsupported version prefix` |

So the branch is the one spelling that works everywhere it can. pnpm users may use
`github:LemonHX/Xmas.JS#path:/types` if they prefer following `master`.

`types/scripts/verify-git-install.sh` repeats that check: it splits the committed `types/` into a
`types` branch of a throwaway repository, serves it on localhost, installs it with npm, pnpm and bun,
and type-checks a file against each install.

### With `xmas install`

Xmas.JS's own package manager installs from the npm registry (version ranges, `npm:` aliases and
tarball URLs) and has no git support yet, so it cannot install this package. In a project managed
by `xmas`, either install `xmas-types` with one of the tools above, or vendor it:

```sh
git clone --depth 1 --branch types https://github.com/LemonHX/Xmas.JS.git vendor/xmas-types
```

and point TypeScript at the directory instead of a package name:

```jsonc
{
  "compilerOptions": {
    "types": [],
    // ...
  },
  "include": ["src", "vendor/xmas-types/index.d.ts"]
}
```

## tsconfig

Add the package to `compilerOptions.types`, as with `bun-types`, and leave the DOM library out:

```jsonc
{
  "compilerOptions": {
    "target": "esnext",
    "lib": ["esnext"],          // no "dom": xmas-types declares the web globals Xmas.JS has
    "module": "preserve",       // or "esnext"
    "moduleResolution": "bundler",
    "types": ["xmas-types"],
    "strict": true,
    "noEmit": true              // Xmas.JS runs .ts directly; tsc only checks
  }
}
```

TypeScript **6.0 or later** is needed: `Temporal` comes from its `lib.esnext.temporal`. The package
is checked with TypeScript 6.0 and 7.0.

Then:

```ts
// app.ts, run with `xmas serve app.ts --port 8000`
import { Database } from "xmas:sqlite";
import { readFile } from "node:fs/promises";
import type { ServerEntry } from "xmas:server";

const db = new Database(":memory:");

export default {
    async fetch(request) {
        const page = await readFile("index.html", "utf8");
        return new Response(page, { headers: { "content-type": "text/html" } });
    },
} satisfies ServerEntry;
```

For files run by `xmas test`, which see `describe` / `test` / `expect` as globals, add the opt-in
entry as well (in the tsconfig that covers the test files):

```jsonc
{ "compilerOptions": { "types": ["xmas-types", "xmas-types/test-globals"] } }
```

Notes:

- **`lib: ["dom"]` conflicts.** The DOM library declares `fetch`, `Response`, `WebSocket`, ... a
  second time, differently. Use `"lib": ["esnext"]`.
- **Script files and the shell globals.** Xmas.JS puts `fs`, `path`, `os`, `argv`, `$`, `cd` and the
  rest of `xmas:shell` on `globalThis`, so they are declared as globals. In a TypeScript *module*
  (any file with an `import` or `export`) a local of the same name simply shadows them. In a
  *script* file (no import or export) `const path = require("path")` is a redeclaration error; add
  `export {}` to the file, or import instead.
- `xmas:sqlite` and `xmas:image` exist in builds with the `sqlite` and `image-module` features,
  which are on by default; `xmas:test` can be imported only under `xmas test`.
- `xmas:entry` is not declared: it is the file name the runtime gives its own bootstrap script, not
  a module that can be imported.

## `@types/node`

**Do not install `@types/node` next to `xmas-types`.** Both declare `node:fs`, `process`, `Buffer`,
`setTimeout` and the rest, and they disagree: `@types/node` describes Node's full surface, this
package describes what Xmas.JS has. Together they give duplicate-declaration errors, and where they
merge, they let through calls Xmas.JS cannot answer.

- Listing only `"types": ["xmas-types"]` keeps an `@types/node` that sits in `node_modules` (pulled
  in by some other dependency) out of the program.
- A dependency whose own `.d.ts` says `/// <reference types="node" />` pulls it back in. If that
  happens, `skipLibCheck: true` silences errors inside `.d.ts` files, but your own code still sees
  both sets; the fix is to keep such a dependency's types out of the program.

## Keeping it in step with the runtime

`runtime/tests/types.rs` (a plain `cargo test`, so CI runs it) builds a realm with every module
installed, lists every module name the runtime registers and every name each one exports, and every
property of `globalThis`; then it parses the `.d.ts` files here and fails on any difference, either
way: a module or export the runtime has and the types lack, or one the types declare and the runtime
does not have. It compares names, not signatures.

```sh
cargo test -p xmas-runtime --test types
# what the runtime has, one `module: export` per line, for whoever is updating the types:
XMAS_TYPES_DUMP=/tmp/exports.txt cargo test -p xmas-runtime --test types
```

`types/test/` is a small project that references this package by a local path and uses every
module; `types/test/check.sh` runs `tsc --noEmit` on it (CI: `.github/workflows/types.yml`).

## Layout

```
index.d.ts           entry: references lib.esnext and every file below
test-globals.d.ts    opt-in entry: the globals `xmas test` adds (describe, test, expect, ...)
globals/*.d.ts       globals (web.d.ts: fetch, streams, URL, events, ...; node.d.ts: process, Buffer, require, ...;
                     shell.d.ts: $ and the xmas:shell globals; meta.d.ts: import.meta)
modules/*.d.ts       one file per module family; the node: name holds the declarations, the bare name re-exports it
test/                usage files (src/ and runner/), type-checked by check.sh
scripts/             verify-git-install.sh
```
