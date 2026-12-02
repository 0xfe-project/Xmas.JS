# path

Two implementations behind one module. The host flavour - `path`, `node:path`,
`path/posix` - is copied from LLRT (`modules/llrt_path/src/lib.rs`), not
rewritten. The algorithms are the fiddly part and they were already right: dot
segments, UNC roots, drive letters, trailing separators, suffixes, the
Windows/POSIX split. Most of the file is plain Rust functions; only the binding
layer at the bottom was rquickjs. `path.win32` is Node's own JavaScript (see
Shape).

    import path from 'node:path';
    import win32 from 'node:path/win32';

    path.join('/a', 'b', '../c');                 // '/a/c'
    path.parse('/home/u/file.txt').name;          // 'file'
    win32.join('C:\\a', 'b');                     // 'C:\\a\\b'
    path.matchesGlob('a/b/c.js', '**/*.js');      // true

## What changed in the copy

Three signatures, because this engine has no destructuring of Rust types into JS:

- `join(Rest<String>)` and `resolve(Rest<String>)` take `&[String]`. The JS side
  joins its arguments with NUL, which a path may not contain, so a variadic call
  stays one host call.
- `format(Object)` takes five `&str` and `parse(Ctx, String) -> Object` returns a
  JSON string that JS parses. Objects go over the boundary as JSON in this
  runtime; there is no way to build a JS object from Rust without one.
- Errors are `PathError` (a `String` plus `From<io::Error>`) instead of rquickjs'
  error type, and cross the boundary as exceptions.

Everything else, including the 10 unit tests that came with it, is unchanged and
passes as-is.

## Shape

`path` is Node's object: basename, dirname, extname, format, parse, join,
resolve, relative, normalize, isAbsolute, toNamespacedPath and matchesGlob,
plus `sep`, `delimiter`, `posix` and `win32`.
Every one of those is also a named export, so `import { join } from 'path'`
works. The module is reachable as `path`, `node:path`, `path/posix`,
`node:path/posix`, `path/win32` and `node:path/win32`.

The host flavour, which is what `path` and `path/posix` are:

- Arguments are turned into strings with `String()` first, so `path.join('a', 1)`
  is `'a/1'` where Node throws ERR_INVALID_ARG_TYPE.
- `toNamespacedPath` is the identity.
- `matchesGlob` is translated to a regexp in JS: `**` matches anything, `*`
  anything but `/`, `?` any one character (including `/`), and everything else,
  `[`, `]`, `{` and `}` included, is literal. No brace expansion and no
  character classes.
- `path.posix === path`. This build is for a POSIX host, so that is honest; a
  Windows build would hand its own flavour out under the posix name, because
  LLRT's split is `cfg(windows)` at compile time, not a runtime switch.
- There is no `_makeLong`.

`path.win32` is not the host code: it is `js/path_win32.js`, taken from Node's
`lib/path.js` (v22.12.0, MIT) with only the internal requires replaced. It has
Node's argument validation (a non-string throws ERR_INVALID_ARG_TYPE), drive
letters, UNC roots and both separators, a real `toNamespacedPath`
(`'C:\\a'` becomes `'\\\\?\\C:\\a'`) and the legacy `_makeLong`. Its
`matchesGlob` is the host one above, with `/` as the only separator. Its own
`posix` and `win32` point at Node's JS pair, so `path.win32.posix` is Node's
posix code, not the host `path`.
