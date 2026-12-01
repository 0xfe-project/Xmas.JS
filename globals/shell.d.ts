// The xmas:shell exports as globals.
//
// runtime/js/exec.js copies every export of xmas:shell onto globalThis, so a one-file script uses
// `$`, `cd`, `glob`, ... without an import. That copy runs after fs.js, os.js and path.js, so the
// globals `fs`, `os` and `path` are the shell's versions: `fs` is the merged sync + promises object
// with readJson/ensureDir (not the node:fs module), `os` is the node:os object, `path` node:path.
//
// Not declared: the global `read` (and `brand`, `fields`, `integer`, `op`, `record`, `tagged`) that a
// live runtime shows. They are helper functions of runtime/js/temporal.js, a top-level script whose
// function declarations leak onto globalThis; they are not API.

/** Global copy of `xmas:shell`'s `$`. */
declare var $: typeof import("xmas:shell").$;
/** Global copy of `xmas:shell`'s `cd`. */
declare var cd: typeof import("xmas:shell").cd;
/** Global copy of `xmas:shell`'s `within`. */
declare var within: typeof import("xmas:shell").within;
/** Global copy of `xmas:shell`'s `syncProcessCwd`. */
declare var syncProcessCwd: typeof import("xmas:shell").syncProcessCwd;
/** Global copy of `xmas:shell`'s `sleep`. */
declare var sleep: typeof import("xmas:shell").sleep;
/** Global copy of `xmas:shell`'s `echo`. */
declare var echo: typeof import("xmas:shell").echo;
/** Global copy of `xmas:shell`'s `stdin`. */
declare var stdin: typeof import("xmas:shell").stdin;
/** Global copy of `xmas:shell`'s `question`. */
declare var question: typeof import("xmas:shell").question;
/** Global copy of `xmas:shell`'s `retry`. */
declare var retry: typeof import("xmas:shell").retry;
/** Global copy of `xmas:shell`'s `expBackoff`. */
declare var expBackoff: typeof import("xmas:shell").expBackoff;
/** Global copy of `xmas:shell`'s `spinner`. */
declare var spinner: typeof import("xmas:shell").spinner;
/** Global copy of `xmas:shell`'s `glob`. */
declare var glob: typeof import("xmas:shell").glob;
/** Global copy of `xmas:shell`'s `which`. */
declare var which: typeof import("xmas:shell").which;
/** Global copy of `xmas:shell`'s `tmpdir`. */
declare var tmpdir: typeof import("xmas:shell").tmpdir;
/** Global copy of `xmas:shell`'s `tmpfile`. */
declare var tmpfile: typeof import("xmas:shell").tmpfile;
/** Global copy of `xmas:shell`'s `minimist`. */
declare var minimist: typeof import("xmas:shell").minimist;
/** Global copy of `xmas:shell`'s `argv`. */
declare var argv: typeof import("xmas:shell").argv;
/** Global copy of `xmas:shell`'s `dotenv`. */
declare var dotenv: typeof import("xmas:shell").dotenv;
/** Global copy of `xmas:shell`'s `chalk`. */
declare var chalk: typeof import("xmas:shell").chalk;
/** Global copy of `xmas:shell`'s `ps`. */
declare var ps: typeof import("xmas:shell").ps;
/** Global copy of `xmas:shell`'s `kill`. */
declare var kill: typeof import("xmas:shell").kill;
/** Global copy of `xmas:shell`'s `fs`. */
declare var fs: typeof import("xmas:shell").fs;
/** Global copy of `xmas:shell`'s `os`. */
declare var os: typeof import("xmas:shell").os;
/** Global copy of `xmas:shell`'s `path`. */
declare var path: typeof import("xmas:shell").path;
/** Global copy of `xmas:shell`'s `quote`. */
declare var quote: typeof import("xmas:shell").quote;
/** Global copy of `xmas:shell`'s `quotePowerShell`. */
declare var quotePowerShell: typeof import("xmas:shell").quotePowerShell;
/** Global copy of `xmas:shell`'s `useBash`. */
declare var useBash: typeof import("xmas:shell").useBash;
/** Global copy of `xmas:shell`'s `usePowerShell`. */
declare var usePowerShell: typeof import("xmas:shell").usePowerShell;
/** Global copy of `xmas:shell`'s `usePwsh`. */
declare var usePwsh: typeof import("xmas:shell").usePwsh;
/** Global copy of `xmas:shell`'s `versions`. */
declare var versions: typeof import("xmas:shell").versions;
/** Global copy of `xmas:shell`'s `ProcessOutput` class. */
declare var ProcessOutput: typeof import("xmas:shell").ProcessOutput;
type ProcessOutput = import("xmas:shell").ProcessOutput;
/** Global copy of `xmas:shell`'s `ProcessError` class. */
declare var ProcessError: typeof import("xmas:shell").ProcessError;
type ProcessError = import("xmas:shell").ProcessError;
/** Global copy of `xmas:shell`'s `ProcessPromise` class. */
declare var ProcessPromise: typeof import("xmas:shell").ProcessPromise;
type ProcessPromise = import("xmas:shell").ProcessPromise;
