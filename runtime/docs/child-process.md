# node:child_process

`import { spawn, exec, execFile, execSync, execFileSync, spawnSync } from 'node:child_process'`.
The shape is Node's: `spawn` hands back a ChildProcess with a Readable `stdout`, a Readable
`stderr` and a Writable `stdin`; `exec` and `execFile` collect the output and call back; the
three `*Sync` calls block the realm thread until the command is gone.

    const child = spawn('git', ['rev-parse', '--short', 'HEAD']);
    child.stdout.on('data', (chunk) => process.stdout.write(chunk));
    child.on('close', (code, signal) => console.log(code, signal));

    exec('ls -la | wc -l', { encoding: 'utf8' }, (error, stdout) => console.log(stdout));
    const head = execSync('git rev-parse HEAD', { encoding: 'utf8' });

`spawn` and `execFile` take an argv: nothing between them and the program, so an argument is
one argument whatever it contains. `exec` and `execSync` put the line through the platform shell,
so `|`, `&&` and redirection work there and nowhere else.

The options that are read: `cwd`, `env`, `shell`, `stdio`, `encoding`, `maxBuffer`, and
`failOnError` (the last two on the `*Sync` calls).

## `env` replaces the environment

`env` is the child's **whole** environment, as in Node: nothing of this process's environment is
put underneath it. Leave `env` out and the child gets the current `process.env`, including
whatever the script has set or deleted on it since it started. To add a variable, spread
`process.env` in yourself:

    spawn('make', [], { env: { ...process.env, FOO: '1' } });   // everything, plus FOO
    spawn('make', [], { env: { FOO: '1' } });                   // FOO and nothing else
    execFileSync('/usr/bin/env', [], { env: {} });              // no variables at all

As in Node, an `undefined` value is left out and any other value becomes a string. `env: {}`
really is empty when the program is started directly; `exec`/`execSync` go through `/bin/sh`,
which sets a few of its own (`PWD`, `SHLVL`, and on some systems `_`). Nothing is added on
Windows either: Node does not slip `SystemRoot` and friends in, and neither does this runtime, so a
program that needs them needs them in `env`.

**Changed:** before this, `env` was added on top of this process's environment, so the parent's
tokens and keys reached every child even when the caller passed a short `env`. Code that relied on
that has to spread `process.env` as above.

`stdio` is one answer for all three streams: `'inherit'` lets the child write to this process's
own descriptors, `'ignore'` gives it nothing, and `'pipe'` (the default) is what makes
`stdout` and `stderr` readable. An array is honoured when every entry agrees; a mix keeps the
pipes. `'inherit'` is what a program that talks to the terminal needs, and with it the two
readers report end at once because there is nothing of ours to read:

    spawn('git', ['status'], { stdio: 'inherit' });

## Where it lives

`src/host/exec.rs` holds the process, the same file `$` runs on: a thread per pipe pushing
chunks into a bounded channel, a watcher thread polling the child, and a thread feeding input
into stdin. `js/child_process.js` builds the streams and the events out of those, and
`src/modules/child_process.rs` is the bridge. Nothing blocks the realm except the `*Sync` calls,
which is what they are for.

## What is not here

- **Signals are real on unix.** `kill('SIGTERM')` (a name, a number, or nothing, which means SIGTERM) is `kill(2)` on the child. Windows has no signals, so any of them ends the process.
- **No `ipc` and no file descriptors in `stdio`.** A socket or a FileHandle handed to a child
  would mean passing a descriptor through by hand; `'inherit'`, `'ignore'` and `'pipe'` are
  the three that are implemented.
- **No `detached`, no `input` option, no `uid`/`gid`.** Same reason as the signal one: they are
  process attributes that need the platform's own API.
- **`pid` is the operating system's.** It is set by the time `spawn()` returns (fork's pid on
  unix, CreateProcess's process id on windows), as in Node; a failed spawn leaves it undefined.
  `spawnSync` reports the pid its child ran as. `process.kill(child.pid, 0)` checks the child is alive.
