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
      --asset <GLOB>        carry these files too, at their place in the source tree (repeatable;
                            see bundle.md)
      --assets <DIR>        carry a directory beside the program, under its own name
      --split / --no-split  chunks (the default), or one file
      --stub <full|small|PATH>  the runtime to append to (default: full)
      --target <TRIPLE>     build for another platform (its stub is downloaded)
      --release <TAG>       the release to download stubs from (default: this xmas's own)

  and the bundle's own flags: --minify, --format, --sourcemap, --define, --tsconfig,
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
`<cache>/xmas/stubs/<tag>/<target>/<build>/` (the cache directory is the one [below](#running-the-embedded-file-system)).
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

Everything `xmas bundle` writes, and a little more:

- the bundle: **every chunk** (`--split` is the default here: a chunk is read when it is first
  imported, so a start compiles only the code it reaches; `--no-split` makes one file, which is
  compiled whole before the first line runs), the workers, and the source maps if there are any;
- **the asset tree**, `_assets/`: every file and directory the program's modules and its packages
  read beside themselves, found and copied by the bundler (see
  [bundle.md](bundle.md#files-a-module-reads-beside-itself)), plus `--asset <glob>`;
- `--assets <DIR>`, under the directory's name: `--assets public` is `public/...` beside the
  entry, read as `new URL('./public/index.html', import.meta.url)` from the entry;
- **packages left as imports** (`--packages deps`, `--packages external`, `--external`): a
  `node_modules` of the payload's own, holding each such package and its production dependencies
  (`dependencies`, `optionalDependencies`, `peerDependencies`, followed transitively), each the
  copy installed above the entry -- which is what the lockfile installed. Never a
  `devDependencies` entry, never a package nothing imports. A name taken at the top by another
  version goes inside the package that needs it (`node_modules/a/node_modules/b`). The package's
  own files are copied as they are, executables keeping their executable bit.

## Running: the embedded file system

Nothing is unpacked. The files are an **embedded, read-only file system** under one directory that
is not on disk, the executable's path with `.xmasfs` added:

```
/usr/local/bin/eta                        the executable
/usr/local/bin/eta.xmasfs/main.js         the entry, as process.argv[1] and import.meta.url name it
/usr/local/bin/eta.xmasfs/main-3f2a.js    a chunk
/usr/local/bin/eta.xmasfs/_assets/...     the asset tree
```

(`C:\tools\eta.exe.xmasfs\main.js` on Windows.) At startup only the end of the file and the index
are read; a file's bytes are read from the executable, and inflated, when something asks for them.
Every reader in the runtime asks the embedded file system first:

| what | under `<exe>.xmasfs/` |
| ---- | -------------------- |
| `fs`, `fs/promises`: `readFile`, `readdir` (with `withFileTypes`), `stat`, `lstat`, `exists`, `existsSync`, `access`, `realpath`, `open` + `read`/`fstat`, `FileHandle.readFile`, `createReadStream`, `copyFile` out of it, `fetch('file://...')` | read from the executable |
| `import`, `require`, `import()` of a computed name, a chunk, `new Worker(url)`, `import.meta.*`, `__dirname` | loaded from the executable |
| `writeFile`, `appendFile`, `mkdir`, `rm`, `unlink`, `rmdir`, `rename`, `copyFile` into it, `truncate`, `utimes`, `chmod`, `symlink`, `link`, `open` for writing | `EROFS` |
| spawning a program (`child_process`, `xmas:exec`, a pty), `dlopen` in `xmas:ffi` | the file is written out first, see below |

Stats of an embedded file say mode `0444` (`0555` if it is executable, `040555` for a directory),
owner 0, every time the epoch. Nothing under the root is a link.

**Written out on demand.** What another program or the OS has to open -- a program to spawn, a
library to `dlopen`, and a spawn's working directory or an argument that is exactly an embedded
file's path -- is written out, one file at a time, when it is asked for:

```
<cache>/xmas/embed/<xmas version>-<payload hash, 16 hex>/<its path under the root>
```

through a temporary file beside it and one rename, so a file there is always whole; processes
starting together each write the same bytes and the last rename wins. Its executable bit is kept.
A later run finds it (by its size) and uses it. A program that only reads writes nothing to the
cache, or anywhere else. The program is never unpacked whole, and the working directory is never
changed.

`<cache>` is `$XMAS_CACHE_DIR` if set, else the platform's cache directory:

| platform | `<cache>` |
| -------- | --------- |
| linux and other unixes | `$XDG_CACHE_HOME`, else `~/.cache` |
| macOS | `~/Library/Caches` |
| Windows | `%LOCALAPPDATA%` |

**The working directory** is the user's: `process.cwd()` is where the executable was run from.
`process.argv` is laid out as node and bun lay it out, `[execPath, <root>/<entry>, ...arguments]`,
so `process.argv.slice(2)` is the arguments. No compile cache is written (the program is JavaScript
already), and an import that names a package the executable does not carry fails rather than
download it.

**What does not work.** A shell command line (`exec('…/eta.xmasfs/_assets/bin/tool')`,
`spawn(..., { shell: true })`) is passed to the shell as it is, so an embedded path inside it is not
written out: spawn the program with an argument list instead. `xmas:sqlite` opens a real file only.
A program the executable spawns with `process.execPath` runs the executable again, which runs the
embedded program, not a script given to it.

## The file

```
[ stub ][ payload ][ payload length: u64 LE ][ "XMASPK3\0" ]
payload = [ index length: u64 LE ][ index: JSON ][ every file's bytes, one after the other ]
```

The index:

```json
{ "format": 3, "xmas": "0.10.0", "entry": "main.js", "hash": "<sha256 of names and contents>",
  "files": [ { "path": "main.js", "offset": 0, "size": 52113, "stored": 11872, "deflate": true, "exec": false }, ... ],
  "dirs": [ "empty/dir" ] }
```

Each file is stored as a raw deflate stream when that saves a twentieth or more, else as it is. The
files are in name order and nothing has a time in it, so the same program compiled twice is the
same payload. On startup the runtime reads the last 16 bytes of its own file and, if they end in the
magic, the index (not the binary in front of it, not the files).

The stub is not modified. An ELF or Mach-O loader maps only what the headers name; a PE file keeps
the bytes after its last section as an *overlay*, which the Windows loader does not read, so the
`.exe` runs as it is. On macOS the linker's ad-hoc signature covers the stub and stops where the
payload starts, so the executable runs as it is; sign it yourself (`codesign`) only after
`xmas compile`, if you sign at all.

### Older executables

`XMASPK2\0` (a tar.gz whose first entry is `.xmas-pack.json`, written by `xmas compile` before the
embedded file system) still runs as it did: one file from memory, more unpacked atomically into
`<cache>/xmas/apps/<xmas version>-<sha256(payload)[..16]>/` (a sibling temporary directory, a
`.xmas-complete` mark, one rename).

The format before this one, `XMASPKG\0` (`main.js` at the payload's root, written by xmas 0.10 and
earlier and by tools that copied it), still runs: unpacked under `~/.xmas/apps/<sha256[..16]>/`
-- atomically now -- and run with that directory as its working directory, which is what such a
program was written against.
