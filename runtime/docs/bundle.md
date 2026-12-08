# `xmas bundle`

`xmas bundle` puts a program and what it imports into one JavaScript file (or a few), with
[rolldown](https://rolldown.rs). The result runs as it is:

```bash
xmas bundle src/main.ts          # -> dist/main.js
xmas dist/main.js
```

The flags follow [tsdown](https://tsdown.dev)'s. It is in the **standalone** build (the
`xmas-<tag>-<target>` release assets, `cargo build --features standalone` or `--features compile`);
the embed builds (`xmas-full-embed-*`, `xmas-small-embed-*`) have no bundler and say so.

```
xmas bundle <ENTRIES>...
  -o, --out-dir <DIR>        output directory (default: dist)
      --outfile <FILE>       one entry only: write the entry chunk to exactly this file
      --clean                empty the output directory first
      --minify               minify (default: off -- dead code still goes, names and lines stay)
      --split / --no-split   chunks for shared and dynamically imported code
                             (default: --no-split for one entry, --split for several)
      --format <esm|cjs>     default: esm
      --sourcemap [KIND]     linked (the default when the flag is given), inline or hidden
      --define <K=V>         replace a global expression with a value (repeatable)
      --tsconfig <PATH>      default: the tsconfig.json nearest to each file
      --packages <MODE>      bundle (default), deps or external -- see below
      --external <PATTERN>   keep this specifier an import (repeatable)
      --no-external <PATTERN>  put this specifier inside (repeatable)
      --external-workspace   with --packages deps, keep workspace packages as imports too
```

Each entry is written as `<out-dir>/<file stem>.js` (`.cjs` with `--format cjs`): `src/main.ts` is
`dist/main.js`. Two entries with one stem get a number. Chunks are `<name>-<hash>.js`.

## What stays an import

Every specifier is asked once, as it is written, and the first rule that answers decides:

1. A node module the runtime does not ship (`node:http2`, `vm`, `node:sqlite`, ...) is a stand-in
   **inside** the bundle; see [below](#modules-the-runtime-does-not-have).
2. The runtime's own modules **stay imports**, always: `node:*`, the bare node names (`fs`,
   `fs/promises`, `path`, ...), `xmas:*`, `bun:*`, `cloudflare:*`.
3. `--no-external` patterns: **inside**.
4. `--external` patterns: **import**.
5. A relative or absolute path, a URL, a `#import`: **inside**.
6. A bare package name, by `--packages`:
   - `bundle` (the default): **inside**. The output needs nothing beside it.
   - `external`: **import**. Every package is installed beside the output.
   - `deps`: the nearest `package.json` above the first entry decides. A package in
     `dependencies`, `peerDependencies` or `optionalDependencies` is an **import** (it is
     installed where the program is deployed); one in `devDependencies` is **inside**. A name in
     both is an import. A **workspace package** is inside unless `--external-workspace` is given:
     one asked for with the `workspace:` protocol, or installed as a link to sources outside any
     `node_modules` (how npm, yarn and bun lay out a member asked for as `*`).

     One more case: a bundled package may have its own copy of a package the program also lists
     (`node_modules/a/node_modules/b`, or a sibling in bun's or pnpm's store) in another version.
     Left an import, it would load the program's copy, which may not have what it asks for, so
     that import goes inside too. The rule is "an import stays only if it means the copy the
     program has installed".

A pattern without `*` names a package and everything under it: `foo` matches `foo` and
`foo/sub/x.js`, never `foobar`. With `*` it is a glob over the whole specifier: `@scope/*`.

Modules are resolved as the runtime resolves them: an `exports` or `imports` map picks `node`, then
`import` or `require`, then `default`; a package's `module` field is preferred to `main`.

## Running the output

An ESM bundle that keeps a CommonJS package as an import requires it with rolldown's
`createRequire(import.meta.url)`; the runtime loads it like any other `require`. A package kept as
an import is looked for in `node_modules` above the *output* file, so with `--packages deps` or
`external` deploy the output next to an installed `node_modules`.

### Modules the runtime does not have

In one file every import is at the top, those that were behind an `import()` too. The runtime links
all of them before the first line runs, where the sources only linked a module if it was loaded.
Two things keep a bundle from stopping on what it would never have used:

- A node module the runtime does not ship becomes a small module inside the bundle that throws
  `ERR_UNKNOWN_BUILTIN_MODULE` where it is first evaluated -- the `import()` that would have loaded
  it rejects, a `try { require('http2') } catch {}` lands in its `catch` -- and whose exports throw
  the same error when anything is read off them.
- The names a bundle imports from a shipped node module are read off its namespace:
  `import { globSync } from "node:fs"` is written
  `import * as __xmas_builtin_0 from "node:fs"; const { globSync } = __xmas_builtin_0;`, so a name
  the runtime's `node:fs` lacks is `undefined` where it is used rather than a link error at start.

## Warnings

`xmas bundle` reports, with file, line and column, what cannot be known until the program runs and
so may not survive the move into a bundle:

- `require(name)` with a computed name: in an ESM bundle a `require` only finds the names it was
  written with.
- `import(name)` with a computed name: a relative name is resolved from the bundle's directory.
- `new URL('./file', import.meta.url)`, `__dirname`, `__filename`, `import.meta.dirname`,
  `import.meta.filename`: in the bundle they are the bundle's, so a file read this way has to be
  copied beside the output.

Rolldown's own warnings and errors (an import it cannot resolve, a direct `eval`, a syntax error)
are printed with the source around them.

## `xmas compile`

`xmas compile <entry>` bundles the entry (into one file, by default) and appends it to the
full-embed runtime of the same release, so the program runs as one executable; `xmas compile --from
dist/` packs a bundle already written. It takes the flags above. See [compile.md](compile.md).
