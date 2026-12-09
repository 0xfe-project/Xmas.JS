# The compile cache

Every `.ts`, `.mts`, `.cts`, `.tsx` and `.jsx` file goes through oxc before the engine sees it
(`runtime/src/compile.rs`). That work is cached on disk, so a second start — and every
`xmas test` worker after the first — reads the JavaScript back instead of compiling it again.
Plain `.js` files never go through oxc and are not cached. The code is
`runtime/src/compile_cache.rs`.

## Where

    <project>/node_modules/.xmas/compile/<sha256-of-key>.xcc

The directory is chosen once per process: from the entry file's directory (the script given to
`xmas`, the module given to `xmas serve`, the test file a `xmas test` worker runs, the working
directory for `xmas -e`), walk up to the nearest `node_modules`. Every TypeScript file the
process loads is cached there, including files of other packages in a monorepo and the `.ts`
sources a dependency ships in `node_modules`.

**No `node_modules`, no cache.** A loose `/tmp/a.ts` is compiled every time and leaves nothing
behind. Nothing is ever written to the home directory, and the cache never creates
`node_modules` itself.

## What is cached

Only the output of the TypeScript / JSX transpile. What is not in it:

- `import.meta` (`runtime/src/meta.rs`). Nothing about it is written into the code: the loader
  hands `url`, `main`, `env` and the rest to the engine beside the source, and `import.meta.env`
  is one object the realm makes from its environment when it starts. So the cached code never
  holds environment variables, and a changed environment is seen on the next run.
- The CommonJS shell (`runtime/src/cjs.rs`), which writes the resolution of a file's `require`
  calls and the shapes of its dependencies into the code.

Remote modules (`https:` imports) are not cached here.

## The key

An entry's file name is the SHA-256 of:

| part | why |
| --- | --- |
| cache format version (`FORMAT_VERSION`) | a new layout or key recipe invalidates everything |
| runtime version, oxc release line | a different compiler |
| size and modification time of the running `xmas` executable | any rebuild or upgrade is a different compiler, even at the same version |
| file kind (`ts` / `tsx` / `jsx`) | different parse |
| JSX settings resolved from `tsconfig.json` (`jsx`, `jsxFactory`, `jsxFragmentFactory`, `jsxImportSource`, through `extends`) — `.tsx` / `.jsx` only | different output |
| the file's absolute path | |
| the file's full content | a content hash, not a modification time |

## The entry format

    "XMASCC\0\0" | format version (u32 LE) | key (32 bytes) | code length (u64 LE) | SHA-256 of code (32 bytes) | code (UTF-8)

An entry is used only when every field checks out: right magic, right version, the key it is
filed under, exactly the recorded length, and the recorded hash. Anything else — a truncated file,
a flipped byte, an empty file — is a miss: the entry is removed and the file compiled and stored
again.

## Concurrency

`xmas test` runs files in parallel processes that share one cache. A writer writes the entry to a
temporary file in the same directory (`<prefix>.<pid>-<n>.tmp`) and renames it over the final name,
so a reader sees a whole entry or none. Two processes storing the same key write identical bytes;
on Windows, where a rename onto a file someone has open fails, the writer that loses checks the
entry is there and carries on. Temporary files left by a process that died are removed after ten
minutes.

## Failure is a miss

Nothing about the cache can fail a load. A directory that cannot be created (read-only
`node_modules`), a write that fails, an entry that does not check out: each is treated as a miss and
the file is compiled normally. After the first failed write a process stops trying to write.

## Size

When a process first writes to the cache, it adds up the directory. Over the limit — 256 MiB by
default, `XMAS_COMPILE_CACHE_MAX_MB` to change it — the least recently used entries are deleted
until the directory is under half the limit. "Least recently used" is the entry's modification time:
an entry is written once and a hit refreshes its time at most once a day, so entries for old
versions of a file, or for an old `xmas`, age out first.

## Switches

| variable | effect |
| --- | --- |
| `XMAS_COMPILE_CACHE=0` (or `false`, `off`, `no`) | no cache: nothing read, nothing written |
| `XMAS_COMPILE_CACHE_TRACE=1` | one stderr line per event: the directory in use (or why there is none), `compile <path>` each time oxc runs, `hit <path>` each time the cache answered, bad entries, failed writes, evictions |
| `XMAS_COMPILE_CACHE_MAX_MB=<n>` | the size limit above |

## Clearing it

- `rm -rf node_modules/.xmas/compile` — just the cache.
- `xmas clean` removes `node_modules`, and the cache with it.
- `xmas install` does not touch it: its prune step skips `node_modules/.xmas`, as it skips
  `node_modules/.bin`.
