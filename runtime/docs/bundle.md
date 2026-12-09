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
      --asset <GLOB>         also copy these files into _assets/ (repeatable); see below
```

Each entry is written as `<out-dir>/<file stem>.js` (`.cjs` with `--format cjs`): `src/main.ts` is
`dist/main.js`. Two entries with one stem get a number. Chunks are `<name>-<hash>.js`. A worker is
`<file stem>-<hash>.js`, and the files modules read beside themselves are under `<out-dir>/_assets/`
([below](#files-a-module-reads-beside-itself)). Nothing has to be copied beside the output by hand:

```
dist/
  main.js
  worker-1245a5bb.js                     new Worker(new URL('./worker.ts', import.meta.url))
  _assets/
    apps/eta/src/migrations/0001.sql     new URL('migrations/', import.meta.url)
    node_modules/pkg/data/hi.txt         path.join(__dirname, '..', 'data', 'hi.txt') in pkg
```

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

## Files a module reads beside itself

A module that reads a file next to it -- `new URL('./x', import.meta.url)`, `path.join(__dirname,
'x')` -- finds it next to *itself*. In a bundle its code runs from a chunk somewhere else, so every
module (the program's and every package's) is rewritten as it goes in:

- **Where it was.** `__dirname`, `__filename`, `import.meta.dirname`, `import.meta.filename` and
  `import.meta.url` become the module's place in the output's **asset tree**:
  `<out-dir>/_assets/<its path in the source tree>`. The source tree starts at the project's root:
  the nearest directory above the first entry with a lockfile or a `workspaces` package.json (a
  monorepo's root), else the nearest with a package.json. So `node_modules/pkg/lib/index.js` asking
  for `__dirname` gets `<out-dir>/_assets/node_modules/pkg/lib`. A path outside the root has a
  `_up` for each `..`. The values are made when the program runs, from where the chunk is, so the
  output can be moved anywhere (and in [a compiled executable](compile.md) the tree is the embedded
  file system).
- **What it reads.** Each file or directory named by a literal through those values is copied into
  the asset tree at its own place, which is where the rewritten value points:
  - `new URL('<literal>', import.meta.url)`, also as either branch of `cond ? 'a' : 'b'`;
  - `path.join(<dir>, '<literal>', ...)` and `path.resolve(...)` (any `join`/`resolve`);
  - `<dir> + '/<literal>'` and `` `${<dir>}/<literal>` ``;
  - `require.resolve('<literal>')` and `createRequire(..).resolve('<literal>')`: resolved now,
    copied, and replaced by the copy's path;

  where `<dir>` is `__dirname`, `import.meta.dirname`, `dirname(__filename)`,
  `dirname(fileURLToPath(import.meta.url))`, or a variable set to one of those (`const __dirname =
  dirname(fileURLToPath(import.meta.url))`). A directory is copied whole, except one that holds the
  module itself (`join(__dirname, '..')`): that would be the whole package, so it is reported
  instead. Executable files keep their executable bit.
- **What it starts.** A `new URL('<literal>', import.meta.url)` that names a JavaScript or TypeScript
  module (`.js .mjs .cjs .ts .mts .cts .tsx .jsx`, or no extension where one of those exists) is a
  worker, or a script to run. That module is bundled too, never copied as source: with chunks
  (`--split`) as one more entry of the same build, sharing the program's chunks; in one file, as a
  bundle of its own in one file. It follows the same `--packages`, `--external` and other flags. The
  literal becomes the URL of its output file, `<out-dir>/<stem>-<hash>.js`, so `new Worker(url)`
  and `fileURLToPath(url)` both work.
- **The entry's own name.** In an entry module (the program's, or a worker's),
  `import.meta.url`, `import.meta.filename` and `__filename` are left alone: they name the entry's
  output file, which is what `process.argv[1]` names, so `import.meta.url ===
  pathToFileURL(process.argv[1]).href` and a program that starts itself again still work. They are
  moved only as the base of `new URL('<literal>', import.meta.url)`. The entry's directory
  (`import.meta.dirname`, `__dirname`, `dirname(...)`) is moved like any other module's.

`createRequire(import.meta.url)` is left as it is: rolldown reads it.

### `--asset <glob>`

What no literal names -- a file whose name is computed, a directory listed at run time -- can be
named on the command line. `--asset` (repeatable) copies the files a glob matches into the asset
tree, at their place in the source tree; the glob is relative to the working directory, with `*`
and `?` within a name and `**` across directories, and a directory named outright is copied whole.
A glob that matches nothing is an error.

```bash
xmas bundle src/main.ts --asset 'templates/**/*.html' --asset node_modules/pkg/data
```

A module of the program that reads `join(import.meta.dirname, '..', 'templates', name)` then finds
`<out-dir>/_assets/templates/<name>`.

### `import()` of a computed name

Not rewritten. With `--packages bundle` every package is inside the bundle, so such a name is
resolved when the program runs, as it always was: a relative one from the chunk that runs it, an
absolute one where it points. One that points into the asset tree (`import(join(import.meta.dirname,
'plugins', name))` with `--asset 'src/plugins/*.js'`) loads from there, in a compiled executable
too.

## Warnings

`xmas bundle` reports, with file, line and column, what cannot be known until the program runs and
so may not survive the move into a bundle:

- `require(name)` with a computed name: in an ESM bundle a `require` only finds the names it was
  written with.
- `import(name)` with a computed name: a relative name is resolved from the bundle's directory.
- `__dirname`, `__filename`, `import.meta.dirname|filename|url` used in a way the bundler cannot
  follow (passed to a function, kept in a variable that is not one of the shapes above, `new
  URL(<computed>, import.meta.url)`): in the bundle the value is the module's place in the asset
  tree, but what is read through it is not known, so it is not copied. Give it with `--asset`. A
  string test of the value (`import.meta.url.endsWith('.ts')`, `typeof __filename`, `===`) is not
  reported.
- A literal that names a file that does not exist where the bundle is made, and a directory that
  holds the module itself.

Rolldown's own warnings and errors (an import it cannot resolve, a direct `eval`, a syntax error)
are printed with the source around them.

## `xmas compile`

`xmas compile <entry>` bundles the entry (into one file, by default) and appends it to the
full-embed runtime of the same release, so the program runs as one executable; `xmas compile --from
dist/` packs a bundle already written. It takes the flags above. See [compile.md](compile.md).
