# `xmas compile`

`xmas compile` makes one executable from a program: it bundles the program the way
[`xmas bundle`](bundle.md) does and appends the result to a runtime binary, the **stub**. Running the
executable runs the program. Nothing has to be installed beside it.

```bash
xmas compile src/main.ts                 # -> ./main (main.exe for a windows target)
./main --port 8080
```

The command is in the standalone build (the one with the bundler). The executable it writes is not:
by default the stub is the **full-embed** build of the same release, so the program carries the
runtime and none of the tools.

```
xmas compile [ENTRY]
  -o, --output <FILE>       default: the entry's name; for a windows target `.exe` is added
                            to a name without an extension
      --from <DIR>          pack an existing `xmas bundle` output instead of bundling; ENTRY is
                            then the entry file in DIR (default: its only top-level script, else
                            main.js or index.js). Every chunk in DIR is carried.
      --assets <DIR>        carry a directory beside the program, under its own name
      --stub <full|small|PATH>  the runtime to append to (default: full)
      --target <TRIPLE>     build for another platform (its stub is downloaded)
      --release <TAG>       the release to download stubs from (default: this xmas's own)

  and the bundle's own flags: --minify, --split, --format, --sourcemap, --define, --tsconfig,
  --packages bundle|deps|external, --external, --no-external, --external-workspace
```

## Stubs

| `--stub` | stub | has |
| -------- | ---- | --- |
| `full` (default) | `xmas-full-embed-<tag>-<target>` | all of the runtime: `xmas:ffi`, `xmas:sqlite`, `xmas:image`; no bundler |
| `small` | `xmas-small-embed-<tag>-<target>` | no FFI, no `xmas:sqlite`, no `xmas:image`, no bundler |
| a path | that file | whatever it is |

The standalone build (`xmas-<tag>-<target>`) is never downloaded as a stub: it carries rolldown and
tokio, which a packed program never runs.

A stub is downloaded from the GitHub release `<tag>` of this repository, checked against that
release's `SHA256SUMS` (a mismatch is an error, and nothing is cached), and cached under
`<cache>/xmas/stubs/<tag>/<target>/<build>/` (the cache directory is the one [below](#where-a-program-is-unpacked)).
`<tag>` is the tag the running xmas was released under, or `v<version>` for a build of your own;
`--release` names another. `XMAS_RELEASE_BASE` replaces the download location: a URL the asset names
are appended to, or a local directory holding the assets and `SHA256SUMS` (a mirror, an offline
machine).

- **`--target <triple>`** downloads the stub for that platform, so linux makes the macOS and Windows
  executables too: `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`, `x86_64-apple-darwin`,
  `aarch64-apple-darwin`, `x86_64-pc-windows-msvc`. Without it the target is this machine's.
- **`--stub <path>`** uses that binary, as it is. Its header says which platform it is for; with
  `--target` as well, the two have to agree.
- **No `--stub`, no `--target`:** the full-embed stub for this machine is downloaded. If that fails
  (no network, a build of your own whose `v<version>` was never released), the executable is made
  from the running xmas instead, and `xmas compile` says so loudly: that executable carries the
  bundler and is larger than it needs to be. Pass a stub with `--stub <path>`, or a release with
  `--release <tag>`.
- A program that imports `xmas:ffi` (or `bun:ffi`) is refused with `--stub small`.

When the running xmas is itself the embed build asked for (a build of your own with
`--features full-embed,compile`), it is its own stub for its own platform.

## What is carried

The payload is a gzip'd tar of:

- the bundle: one file by default (`--no-split`), every chunk with `--split` or `--from`, and the
  source maps if there are any;
- `--assets <DIR>`, under the directory's name: `--assets public` is `public/...` beside the
  entry, read as `new URL('./public/index.html', import.meta.url)` or
  `join(import.meta.dirname, 'public', 'index.html')`;
- **packages left as imports** (`--packages deps`, `--packages external`, `--external`): a
  `node_modules` of the payload's own, holding each such package and its production dependencies
  (`dependencies`, `optionalDependencies`, `peerDependencies`, followed transitively), each the
  copy installed above the entry -- which is what the lockfile installed. Never a
  `devDependencies` entry, never a package nothing imports. A name taken at the top by another
  version goes inside the package that needs it (`node_modules/a/node_modules/b`). The package's
  own files are copied as they are, executables keeping their executable bit.

## Running

**One file, run from memory.** A payload that is only the entry (the default: everything bundled,
no assets) is never written anywhere. The source goes to the module loader directly, under a name
beside the executable and called after it: `/usr/local/bin/eta` runs `/usr/local/bin/eta.js`
(`.mjs`/`.cjs` if the bundle was). That is what `import.meta.url`, `import.meta.filename`,
`import.meta.dirname` and a stack trace say; the file itself does not exist.

**More than one file, unpacked once.** Anything else is unpacked on the first run into

```
<cache>/xmas/apps/<xmas version>-<sha256(payload)[..16]>/
```

where `<cache>` is `$XMAS_CACHE_DIR` if set, else the platform's cache directory:

| platform | `<cache>` |
| -------- | --------- |
| linux and other unixes | `$XDG_CACHE_HOME`, else `~/.cache` |
| macOS | `~/Library/Caches` |
| Windows | `%LOCALAPPDATA%` |

The version is in the name, so two versions of xmas never share a directory, and the hash is of
the payload, so two programs (or two versions of one) never do either; any number of them run side
by side under one home. The same program compiled twice is the same payload (every timestamp in it
is zero), so it reuses its directory.

Unpacking is atomic: the payload is unpacked into a sibling temporary directory
(`.<name>.tmp-<pid>-...`), a `.xmas-complete` file holding the payload's whole SHA-256 is written
last, and the directory is renamed into place in one step. A run that is killed half way leaves
only its temporary directory, which the next run ignores (and removes once it is an hour old); runs
that start together each unpack and the first rename wins, the others use the winner's directory. A
directory found without its mark (an older xmas's unpacking, or one something removed files from) is
moved aside and replaced.

**Either way**, the working directory is the user's: `process.cwd()` is where the executable was
run from. `process.argv` is laid out as node and bun lay it out, `[execPath, <entry>, ...arguments]`,
so `process.argv.slice(2)` is the arguments. No compile cache is written (the program is JavaScript
already).

## The file

```
[ stub ][ payload: tar.gz ][ payload length: u64 LE ][ "XMASPK2\0" ]
```

The payload's first entry is `.xmas-pack.json`:

```json
{ "format": 2, "xmas": "0.10.0", "entry": "main.js", "memory": true }
```

then the entry, then the rest in name order. On startup the runtime reads the last 16 bytes of its
own file and, if they end in the magic, reads the payload (not the binary in front of it).

The stub is not modified. An ELF or Mach-O loader maps only what the headers name; a PE file keeps
the bytes after its last section as an *overlay*, which the Windows loader does not read, so the
`.exe` runs as it is. On macOS the linker's ad-hoc signature covers the stub and stops where the
payload starts, so the executable runs as it is; sign it yourself (`codesign`) only after
`xmas compile`, if you sign at all.

The format before this one, `XMASPKG\0` (`main.js` at the payload's root, written by xmas 0.10 and
earlier and by tools that copied it), still runs: unpacked under `~/.xmas/apps/<sha256[..16]>/`
-- atomically now -- and run with that directory as its working directory, which is what such a
program was written against.
