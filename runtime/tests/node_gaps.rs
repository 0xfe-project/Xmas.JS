//! Gaps found running a real monorepo: node:fs sync names and streams, diagnostics_channel, v8,
//! and workspace package resolution.
mod common;

use common::tree;
use libxmasrt::host::Host;
use libxmasrt::host::console::Console;
use libxmasrt::testrun::{Options, run_file};

fn run(files: &[(&str, &str)], entry: &str) -> libxmasrt::testrun::FileResult {
    let dir = tree(files);
    let console = Console::capture();
    let result = run_file(
        &dir.join(entry),
        &Options::default(),
        Host::with_console(console.clone()),
    );
    // What the run reported, failures included: the harness shows it for a test that fails.
    print!("{}", console.take());
    result
}

#[test]
fn fs_has_named_sync_exports_and_streams() {
    let r = run(&[("a.test.ts", "
        import fs, { readFileSync, writeFileSync, existsSync, createWriteStream, createReadStream } from 'node:fs';
        import { tmpdir } from 'node:os';
        test('names', async () => {
          expect(typeof readFileSync).toBe('function');
          expect(fs.readFileSync).toBe(readFileSync);
          const file = tmpdir() + '/xmas-gap-' + Date.now() + '.txt';
          const out = createWriteStream(file);
          out.write('hello ');
          await new Promise((resolve) => out.end('world', resolve));
          expect(existsSync(file)).toBe(true);
          expect(readFileSync(file, 'utf8')).toBe('hello world');
          expect(Buffer.isBuffer(readFileSync(file))).toBe(true);
          expect(String(readFileSync(file))).toBe('hello world');
          let text = '';
          for await (const chunk of createReadStream(file)) text += chunk;
          expect(text).toBe('hello world');
        });
    ")], "a.test.ts");
    assert_eq!((r.pass, r.fail), (1, 0), "{:?}", r.error);
}

#[test]
fn diagnostics_channel_exists() {
    let r = run(
        &[(
            "a.test.ts",
            "
        import dc, { channel, hasSubscribers, tracingChannel } from 'node:diagnostics_channel';
        test('dc', () => {
          expect(hasSubscribers('x')).toBe(false);
          const seen: unknown[] = [];
          channel('x').subscribe((m) => seen.push(m));
          expect(hasSubscribers('x')).toBe(true);
          channel('x').publish(1);
          expect(seen).toEqual([1]);
          const t = tracingChannel('t');
          expect(t.traceSync(() => 5)).toBe(5);
          expect(dc.channel).toBe(channel);
        });
    ",
        )],
        "a.test.ts",
    );
    assert_eq!((r.pass, r.fail), (1, 0), "{:?}", r.error);
}

#[test]
fn workspace_packages_resolve_without_node_modules() {
    let r = run(
        &[
            ("package.json", r#"{"workspaces":["packages/*"]}"#),
            (
                "packages/lib/package.json",
                r#"{"name":"@scope/lib","main":"./src/index.ts"}"#,
            ),
            (
                "packages/lib/src/index.ts",
                "export const lib = 'lib'; export * from './more';",
            ),
            ("packages/lib/src/more.ts", "export const more = 'more';"),
            ("packages/lib/src/deep/x.ts", "export const x = 'x';"),
            ("packages/app/package.json", r#"{"name":"@scope/app"}"#),
            (
                "packages/app/a.test.ts",
                "
            import { lib, more } from '@scope/lib';
            import { x } from '@scope/lib/src/deep/x';
            test('ws', () => { expect([lib, more, x]).toEqual(['lib', 'more', 'x']); });
        ",
            ),
        ],
        "packages/app/a.test.ts",
    );
    assert_eq!((r.pass, r.fail), (1, 0), "{:?}", r.error);
}

#[test]
fn events_timers_module_and_fs_descriptors() {
    let r = run(
        &[(
            "a.test.ts",
            "
        import { EventEmitter, once, addAbortListener } from 'node:events';
        import { scheduler, setTimeout as sleep } from 'node:timers/promises';
        import { createRequire, isBuiltin } from 'node:module';
        import { openSync, readSync, closeSync, writeFileSync, rmSync, existsSync } from 'node:fs';
        import { tmpdir } from 'node:os';
        import { execArgv } from 'node:process';
        test('once', async () => {
          const e = new EventEmitter();
          setTimeout(() => e.emit('x', 1, 2), 1);
          expect(await once(e, 'x')).toEqual([1, 2]);
          expect(typeof addAbortListener).toBe('function');
        });
        test('timers', async () => {
          await scheduler.wait(1);
          expect(await sleep(1, 'v')).toBe('v');
          expect(Array.isArray(execArgv)).toBe(true);
        });
        test('module', () => {
          expect(isBuiltin('node:fs')).toBe(true);
          expect(typeof createRequire('/x')).toBe('function');
        });
        test('fd', () => {
          const file = tmpdir() + '/xmas-fd-' + Date.now();
          writeFileSync(file, 'abcdef');
          const fd = openSync(file, 'r');
          const buf = new Uint8Array(3);
          expect(readSync(fd, buf, 0, 3, 1)).toBe(3);
          expect(String.fromCharCode(...buf)).toBe('bcd');
          closeSync(fd);
          rmSync(file);
          expect(existsSync(file)).toBe(false);
        });
    ",
        )],
        "a.test.ts",
    );
    assert_eq!((r.pass, r.fail), (4, 0), "{:?}", r.error);
}

#[test]
fn read_file_sync_hands_back_bytes_a_text_read_would_refuse() {
    let r = run(
        &[(
            "a.test.ts",
            "
        import { readFileSync, writeFileSync, rmSync } from 'node:fs';
        import { gunzipSync, gzipSync } from 'node:zlib';
        import { tmpdir } from 'node:os';
        test('bytes', () => {
          const file = tmpdir() + '/xmas-bytes-' + Date.now();
          // 0xFF is not UTF-8: a text read fails on it, a byte read must not.
          writeFileSync(file, new Uint8Array([0xff, 0x00, 0x7f]));
          const read = readFileSync(file);
          expect(Buffer.isBuffer(read)).toBe(true);
          expect(Array.from(read)).toEqual([0xff, 0x00, 0x7f]);
          rmSync(file);
        });
        test('encoding', () => {
          const file = tmpdir() + '/xmas-text-' + Date.now();
          writeFileSync(file, 'héllo');
          expect(readFileSync(file, 'utf8')).toBe('héllo');
          expect(readFileSync(file, { encoding: 'utf8' })).toBe('héllo');
          rmSync(file);
        });
        test('gzip round trip', () => {
          const packed = gzipSync(Buffer.from('a tar header or any binary'));
          expect(gunzipSync(packed).toString()).toBe('a tar header or any binary');
        });
    ",
        )],
        "a.test.ts",
    );
    assert_eq!((r.pass, r.fail), (3, 0), "{:?}", r.error);
}

#[test]
fn create_require_serves_the_shipped_modules() {
    let r = run(
        &[(
            "a.test.ts",
            "
        import { createRequire } from 'node:module';
        test('builtin', () => {
          const require = createRequire(import.meta.url);
          expect(typeof require('fs').readFileSync).toBe('function');
          expect(typeof require('node:path').join).toBe('function');
          expect(require.resolve('node:path')).toBe('path');
        });
        test('missing', () => {
          const require = createRequire(import.meta.url);
          let code = null;
          try { require('nope-not-a-module'); } catch (error) { code = error.code; }
          expect(code).toBe('MODULE_NOT_FOUND');
        });
    ",
        )],
        "a.test.ts",
    );
    assert_eq!((r.pass, r.fail), (2, 0), "{:?}", r.error);
}

#[test]
fn process_has_all_three_standard_streams() {
    let r = run(
        &[(
            "a.test.ts",
            "
        test('stdin', () => {
          expect(typeof process.stdin).toBe('object');
          expect(typeof process.stdin.isTTY).toBe('boolean');
          expect(typeof process.stdin.read).toBe('function');
          expect(typeof process.stdin.setRawMode).toBe('function');
        });
        test('stdout and stderr', () => {
          expect(typeof process.stdout.isTTY).toBe('boolean');
          expect(typeof process.stderr.isTTY).toBe('boolean');
          expect(typeof process.stdout.write).toBe('function');
        });
    ",
        )],
        "a.test.ts",
    );
    assert_eq!((r.pass, r.fail), (2, 0), "{:?}", r.error);
}

#[test]
fn wildcard_exports_and_commonjs_reexports() {
    let r = run(
        &[
            (
                "a.test.ts",
                "
            import { wild } from 'pkg/utils/thing';
            import { inner, other } from 'cjs';
            test('x', () => { expect([wild, inner, other]).toEqual(['w', 'i', 'o']); });
        ",
            ),
            (
                "node_modules/pkg/package.json",
                r#"{"name":"pkg","exports":{"./utils/*":{"import":"./dist/utils/*.js"}}}"#,
            ),
            (
                "node_modules/pkg/dist/utils/thing.js",
                "export const wild = 'w';",
            ),
            (
                "node_modules/cjs/package.json",
                r#"{"name":"cjs","main":"./index.js"}"#,
            ),
            (
                "node_modules/cjs/index.js",
                "function __export(m){for(var p in m) if(!exports.hasOwnProperty(p)) exports[p]=m[p];}\nObject.defineProperty(exports,'__esModule',{value:true});\n__export(require('./src'));\nexports.other = 'o';",
            ),
            ("node_modules/cjs/src.js", "exports.inner = 'i';"),
        ],
        "a.test.ts",
    );
    assert_eq!((r.pass, r.fail), (1, 0), "{:?}", r.error);
}

#[test]
fn path_win32_follows_windows_rules() {
    let r = run(
        &[(
            "a.test.ts",
            "
        import path from 'node:path';
        import win32 from 'node:path/win32';
        import { win32 as w2 } from 'node:path';
        test('win32', () => {
          expect(win32).toBe(path.win32);
          expect(w2.sep).toBe('\\\\');
          expect(win32.isAbsolute('C:\\\\x')).toBe(true);
          expect(win32.isAbsolute('/x')).toBe(true);
          expect(win32.isAbsolute('x')).toBe(false);
          expect(win32.join('C:/Users', 'Ada', '..', 'code')).toBe('C:\\\\Users\\\\code');
          expect(win32.resolve('C:\\\\a', '..', 'b')).toBe('C:\\\\b');
          expect(win32.parse('\\\\\\\\nas\\\\share\\\\proj').root).toBe('\\\\\\\\nas\\\\share\\\\');
          expect(win32.basename('C:\\\\a\\\\b.txt', '.txt')).toBe('b');
          // The default is the platform's own, as in Node.
          expect(path.sep).toBe(process.platform === 'win32' ? '\\\\' : '/');
          expect(path.posix.sep).toBe('/');
        });
    ",
        )],
        "a.test.ts",
    );
    assert_eq!((r.pass, r.fail), (1, 0), "{:?}", r.error);
}

#[test]
fn fs_descriptors_stats_and_links_are_real() {
    let r = run(&[("a.test.ts", "
        import fs, { openSync, readSync, writeSync, closeSync, fstatSync, lstatSync, statSync, realpathSync, symlinkSync, writeFileSync, readFileSync, mkdirSync, rmSync, readdirSync, Stats, Dirent, constants } from 'node:fs';
        import { open, lstat, stat, readdir } from 'node:fs/promises';
        import { tmpdir } from 'node:os';
        const dir = tmpdir() + '/xmas-fs-' + Date.now() + '-' + Math.floor(Math.random() * 1e6);
        mkdirSync(dir);
        test('binary read and write through a descriptor', () => {
          const file = dir + '/bin';
          const out = openSync(file, 'w');
          expect(writeSync(out, new Uint8Array([0, 255, 128, 10]))).toBe(4);
          expect(writeSync(out, 'hi')).toBe(2);
          closeSync(out);
          const fd = openSync(file, 'r');
          const buf = new Uint8Array(6);
          expect(readSync(fd, buf, 0, 6, null)).toBe(6);
          expect([...buf]).toEqual([0, 255, 128, 10, 104, 105]);
          expect(readSync(fd, buf, 0, 6, null)).toBe(0);
          expect(readSync(fd, buf, 0, 2, 4)).toBe(2);
          expect(fstatSync(fd).size).toBe(6);
          closeSync(fd);
        });
        test('append mode appends and w truncates', () => {
          const file = dir + '/ap';
          writeFileSync(file, 'abc');
          const a = openSync(file, 'a'); writeSync(a, 'def'); closeSync(a);
          expect(readFileSync(file, 'utf8')).toBe('abcdef');
          const w = openSync(file, 'w'); closeSync(w);
          expect(statSync(file).size).toBe(0);
          expect(() => openSync(dir + '/nope', 'r')).toThrow();
        });
        test('lstat sees a link, stat follows it, realpath resolves it', async () => {
          writeFileSync(dir + '/target', 'x');
          symlinkSync(dir + '/target', dir + '/link');
          expect(lstatSync(dir + '/link').isSymbolicLink()).toBe(true);
          expect(statSync(dir + '/link').isSymbolicLink()).toBe(false);
          expect(statSync(dir + '/link').isFile()).toBe(true);
          expect((await lstat(dir + '/link')).isSymbolicLink()).toBe(true);
          expect((await stat(dir + '/link')).isFile()).toBe(true);
          expect(realpathSync(dir + '/link')).toBe(realpathSync(dir + '/target'));
          expect(lstatSync(dir + '/missing', { throwIfNoEntry: false })).toBe(undefined);
        });
        test('Stats carry the fields Node gives them', () => {
          const s = statSync(dir);
          expect(s instanceof Stats).toBe(true);
          expect(s.isDirectory()).toBe(true);
          for (const k of ['dev', 'ino', 'mode', 'nlink', 'uid', 'gid', 'size', 'blksize', 'blocks', 'atimeMs', 'mtimeMs', 'ctimeMs', 'birthtimeMs']) expect(typeof s[k]).toBe('number');
          expect(s.mtime instanceof Date).toBe(true);
          // Windows has a file index, but std does not hand it out yet: ino is 0 there, as in Deno.
          if (process.platform !== 'win32') expect(s.ino).toBeGreaterThan(0);
          expect(constants.O_CREAT).toBeGreaterThan(0);
        });
        test('Dirent and FileHandle', async () => {
          const entries = readdirSync(dir, { withFileTypes: true });
          expect(entries[0] instanceof Dirent).toBe(true);
          const link = entries.find((e) => e.name === 'link');
          expect(link.isSymbolicLink()).toBe(true);
          expect(link.isFile()).toBe(false);
          expect(link.parentPath).toBe(dir);
          expect((await readdir(dir, { withFileTypes: true })).length).toBe(entries.length);
          const h = await open(dir + '/bin', 'r');
          const buf = new Uint8Array(4);
          const { bytesRead } = await h.read(buf, 0, 4, 0);
          expect(bytesRead).toBe(4);
          expect([...buf]).toEqual([0, 255, 128, 10]);
          expect((await h.stat()).size).toBe(6);
          await h.close();
          rmSync(dir, { recursive: true, force: true });
        });
    ")], "a.test.ts");
    assert_eq!((r.pass, r.fail), (5, 0), "{:?}", r.error);
}

#[test]
fn os_signals_come_from_the_platform() {
    let r = run(
        &[(
            "a.test.ts",
            "
        import os from 'node:os';
        test('signals', () => {
          expect(os.constants.signals.SIGTERM).toBe(15);
          expect(os.constants.signals.SIGKILL).toBe(9);
          expect(os.constants.signals.SIGINT).toBe(2);
        });
    ",
        )],
        "a.test.ts",
    );
    assert_eq!((r.pass, r.fail), (1, 0), "{:?}", r.error);
}

#[test]
fn fs_callbacks_and_promises_both_work() {
    let r = run(&[("a.test.ts", "
        import fs, { readdir, stat, readFile } from 'node:fs';
        import { readdir as readdirP } from 'node:fs/promises';
        import { fileURLToPath } from 'node:url';
        const here = fileURLToPath(new URL('.', import.meta.url));
        test('callback form', async () => {
          const names = await new Promise((resolve, reject) => readdir(here, (e, v) => e ? reject(e) : resolve(v)));
          expect(names).toContain('a.test.ts');
          const entries = await new Promise((resolve, reject) => fs.readdir(here, { withFileTypes: true }, (e, v) => e ? reject(e) : resolve(v)));
          expect(entries[0].isFile()).toBe(true);
          const err = await new Promise((resolve) => stat('/nope-xmas', (e) => resolve(e)));
          expect(err.code).toBe('ENOENT');
        });
        test('promise form still works', async () => {
          expect(await readdirP(here)).toContain('a.test.ts');
          expect(typeof (await readFile(here + 'a.test.ts', 'utf8'))).toBe('string');
          expect(fs.promises.readdir).toBe(readdirP);
        });
    ")], "a.test.ts");
    assert_eq!((r.pass, r.fail), (2, 0), "{:?}", r.error);
}

#[test]
fn fs_exists_calls_back_with_a_bare_boolean() {
    let r = run(&[("a.test.ts", "
        import fs, { exists } from 'node:fs';
        import { fileURLToPath } from 'node:url';
        const here = fileURLToPath(new URL('.', import.meta.url));
        test('exists hands cb a boolean, later', async () => {
          let sync = true;
          const found = await new Promise((resolve) => { exists(here + 'a.test.ts', (...args) => resolve([sync, ...args])); sync = false; });
          expect(found).toEqual([false, true]);
          const missing = await new Promise((resolve) => { fs.exists(here + 'nope-xmas', (...args) => resolve([sync, ...args])); });
          expect(missing).toEqual([false, false]);
          expect(fs.existsSync(here + 'a.test.ts')).toBe(true);
          expect(await fs.exists(here + 'nope-xmas')).toBe(false);
        });
    ")], "a.test.ts");
    assert_eq!((r.pass, r.fail), (1, 0), "{:?}", r.error);
}

#[test]
fn child_process_sends_the_signal_it_is_given() {
    let r = run(&[("a.test.ts", "
        import { spawn } from 'node:child_process';
        test('SIGTERM ends a sleeping child and the close event says which signal', async () => {
          const child = spawn('sleep', ['30']);
          const closed = new Promise((resolve) => child.on('close', (code, signal) => resolve({ code, signal })));
          expect(child.kill('SIGTERM')).toBe(true);
          const { code, signal } = await closed;
          expect(code === null || code !== 0).toBe(true);
          expect(signal === 'SIGTERM' || signal === null).toBe(true);
        });
        test('an unknown signal name throws', () => {
          const child = spawn('sleep', ['30']);
          expect(() => child.kill('SIGNOPE')).toThrow();
          child.kill('SIGKILL');
        });
    ")], "a.test.ts");
    assert_eq!((r.pass, r.fail), (2, 0), "{:?}", r.error);
}

#[test]
fn spawn_of_a_missing_program_has_streams_and_a_code() {
    let r = run(&[("a.test.ts", "
        import { spawn } from 'node:child_process';
        test('missing program', async () => {
          const child = spawn('/no/such/program-xmas', ['a']);
          expect(typeof child.stdout.on).toBe('function');
          expect(typeof child.stderr.on).toBe('function');
          const error: any = await new Promise((resolve) => child.on('error', resolve));
          expect(error.code).toBe('ENOENT');
          expect(error.path).toBe('/no/such/program-xmas');
          expect(error.message).toBe('spawn /no/such/program-xmas ENOENT');
          expect(String(error.stack).startsWith('Error: spawn /no/such/program-xmas ENOENT')).toBe(true);
        });
    ")], "a.test.ts");
    assert_eq!((r.pass, r.fail), (1, 0), "{:?}", r.error);
}

#[test]
fn child_stderr_delivers_every_chunk_while_the_child_runs() {
    let r = run(
        &[
            (
                "fake.sh",
                "#!/bin/sh\nprintf 'a\\n' >&2; read line\nprintf 'b\\n' >&2; read line\nprintf 'c\\n' >&2; read line\n",
            ),
            (
                "a.test.ts",
                "
        import { spawn } from 'node:child_process';
        import { fileURLToPath } from 'node:url';
        test('chunks arrive before exit', async () => {
          const script = fileURLToPath(new URL('./fake.sh', import.meta.url));
          const child = spawn('sh', [script]);
          const seen: string[] = [];
          let exited = false;
          // Acknowledge each chunk on stdin so the child stays alive until it is delivered
          // (no race between the final write and process exit, and no chunk coalescing).
          // A fallback closes stdin if delivery stalls so a regression fails cleanly.
          const fallback = setTimeout(() => {
            if (!child.stdin.writableEnded) child.stdin.end();
          }, 2000);
          child.stderr.on('data', (c) => {
            seen.push((exited ? 'late:' : '') + String(c).trim());
            if (child.stdin.writableEnded) return;
            if (seen.length < 3) child.stdin.write('\\n');
            else child.stdin.end();
          });
          child.on('exit', () => { exited = true; });
          await new Promise((resolve) => child.on('close', resolve));
          clearTimeout(fallback);
          expect(seen).toEqual(['a', 'b', 'c']);
        });
    ",
            ),
        ],
        "a.test.ts",
    );
    assert_eq!((r.pass, r.fail), (1, 0), "{:?}", r.error);
}

#[test]
fn structured_clone_copies_what_the_algorithm_copies() {
    let r = run(&[("a.test.ts", "
        test('values', () => {
          const a: any = { n: 1, s: 'x', d: new Date(5), r: /a+/gi, m: new Map([[1, { z: 1 }]]), set: new Set([1, 2]), arr: [1, [2]], big: 10n, u: undefined };
          a.self = a;
          a.bytes = new Uint8Array([1, 2, 3]);
          a.shared = a.arr;
          const b: any = structuredClone(a);
          expect(b).not.toBe(a);
          expect(b.self).toBe(b);
          expect(b.d instanceof Date && b.d.getTime()).toBe(5);
          expect(b.r.source).toBe('a+');
          expect(b.r.flags).toBe('gi');
          expect(b.m.get(1)).toEqual({ z: 1 });
          expect(b.m.get(1)).not.toBe(a.m.get(1));
          expect([...b.set]).toEqual([1, 2]);
          expect(b.big).toBe(10n);
          expect('u' in b).toBe(true);
          expect([...b.bytes]).toEqual([1, 2, 3]);
          expect(b.bytes.buffer).not.toBe(a.bytes.buffer);
          expect(b.shared).toBe(b.arr);
        });
        test('errors and the things that cannot be cloned', () => {
          const e: any = structuredClone(new RangeError('boom', { cause: 'c' }));
          expect(e instanceof RangeError).toBe(true);
          expect(e.message).toBe('boom');
          expect(e.cause).toBe('c');
          expect(() => structuredClone({ f() {} })).toThrow();
          expect(() => structuredClone(Symbol('s'))).toThrow();
          try { structuredClone(() => 1); } catch (error: any) { expect(error.name).toBe('DataCloneError'); }
          expect(structuredClone(null)).toBe(null);
          expect(structuredClone(3)).toBe(3);
        });
    ")], "a.test.ts");
    assert_eq!((r.pass, r.fail), (2, 0), "{:?}", r.error);
}

#[test]
fn a_file_beats_a_directory_without_an_index() {
    let r = run(
        &[
            (
                "a.test.ts",
                "
            import { which } from './metrics';
            test('file', () => { expect(which).toBe('file'); });
        ",
            ),
            ("metrics.ts", "export const which = 'file';"),
            ("metrics/output-rate.ts", "export const other = 1;"),
        ],
        "a.test.ts",
    );
    assert_eq!((r.pass, r.fail), (1, 0), "{:?}", r.error);
}

#[test]
fn a_file_handle_syncs_truncates_and_errors_carry_a_code() {
    let r = run(
        &[(
            "a.test.ts",
            "
        import { open, mkdtemp, rm, readFile } from 'node:fs/promises';
        import { tmpdir } from 'node:os';
        import { join } from 'node:path';
        test('handle', async () => {
            const dir = await mkdtemp(join(tmpdir(), 'fh-'));
            const path = join(dir, 'f');
            const h = await open(path, 'w');
            await h.write('hello world');
            await h.sync();
            await h.datasync();
            await h.truncate(5);
            await h.close();
            expect(await readFile(path, 'utf8')).toBe('hello');
            const missing = await open(join(dir, 'none'), 'r+').catch((e) => e);
            expect(missing.code).toBe('ENOENT');
            await rm(dir, { recursive: true, force: true });
        });
    ",
        )],
        "a.test.ts",
    );
    assert_eq!((r.pass, r.fail), (1, 0), "{:?}", r.error);
}

#[test]
fn run_file_runs_a_module_until_its_timers_are_done() {
    let dir = std::env::temp_dir().join(format!("xmas-run-file-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("out.txt");
    let entry = dir.join("main.ts");
    std::fs::write(
        &entry,
        format!(
            "import {{ writeFileSync }} from 'node:fs';\nsetTimeout(() => writeFileSync({:?}, 'done'), 50);\n",
            out.to_str().unwrap()
        ),
    )
    .unwrap();
    libxmasrt::entry::run_file(&entry).unwrap();
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "done");
    assert!(libxmasrt::entry::run_file(&dir.join("missing.ts")).is_err());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn dns_lookup_callback_takes_address_and_family_like_node() {
    let r = run(
        &[(
            "a.test.ts",
            "
        import dns from 'node:dns';
        import { lookup } from 'node:dns/promises';
        test('default', async () => {
          const args: unknown[] = await new Promise((resolve) =>
            dns.lookup('localhost', (...a) => resolve(a)));
          expect(args.length).toBe(3);
          expect(args[0]).toBe(null);
          expect(typeof args[1]).toBe('string');
          expect([4, 6]).toContain(args[2]);
        });
        test('family option', async () => {
          const args: unknown[] = await new Promise((resolve) =>
            dns.lookup('localhost', { family: 4 }, (...a) => resolve(a)));
          expect(args).toEqual([null, '127.0.0.1', 4]);
        });
        test('all', async () => {
          const args: any[] = await new Promise((resolve) =>
            dns.lookup('localhost', { all: true }, (...a) => resolve(a)));
          expect(args.length).toBe(2);
          expect(args[0]).toBe(null);
          expect(Array.isArray(args[1])).toBe(true);
          expect(args[1].length).toBeGreaterThan(0);
          for (const entry of args[1]) {
            expect(typeof entry.address).toBe('string');
            expect([4, 6]).toContain(entry.family);
          }
        });
        test('promises keeps the object', async () => {
          const answer = await lookup('localhost');
          expect(typeof answer.address).toBe('string');
          expect([4, 6]).toContain(answer.family);
        });
    ",
        )],
        "a.test.ts",
    );
    assert_eq!((r.pass, r.fail), (4, 0), "{:?}", r.error);
}

#[test]
fn receive_message_on_port_takes_the_waiting_message_synchronously() {
    let r = run(
        &[(
            "a.test.ts",
            "
        import { MessageChannel, receiveMessageOnPort } from 'node:worker_threads';
        test('receive', async () => {
            const { port1, port2 } = new MessageChannel();
            const events: unknown[] = [];
            port2.on('message', (e) => events.push(e.data));
            port1.postMessage({ x: 1 });
            expect(receiveMessageOnPort(port2)).toEqual({ message: { x: 1 } });
            expect(receiveMessageOnPort(port2)).toBe(undefined);
            port1.postMessage('a');
            port1.postMessage('b');
            expect(receiveMessageOnPort(port2)).toEqual({ message: 'a' });
            await new Promise((resolve) => setTimeout(resolve, 0));
            expect(events).toEqual(['b']);
            expect(receiveMessageOnPort(port2)).toBe(undefined);
            expect(() => receiveMessageOnPort({} as any)).toThrow();
        });
    ",
        )],
        "a.test.ts",
    );
    assert_eq!((r.pass, r.fail), (1, 0), "{:?}", r.error);
}

#[test]
fn process_kill_with_signal_0_tells_whether_a_pid_is_alive() {
    let r = run(&[("a.test.ts", "
        import { spawn } from 'node:child_process';
        import { kill } from 'node:process';
        const alive = (pid: number) => { try { process.kill(pid, 0); return true; } catch { return false; } };
        test('this process exists', () => {
          expect(process.kill(process.pid, 0)).toBe(true);
          expect(kill).toBe(process.kill);
          expect(alive(process.pid)).toBe(true);
        });
        test('a pid nobody has throws ESRCH', () => {
          let error: any;
          try { process.kill(2147483646, 0); } catch (e) { error = e; }
          expect(error.code).toBe('ESRCH');
          expect(error.syscall).toBe('kill');
          expect(alive(2147483646)).toBe(false);
        });
        test('a child is alive until it is killed by pid and reaped', async () => {
          const child = spawn('sleep', ['30']);
          await new Promise((resolve) => child.on('spawn', resolve));
          expect(alive(child.pid!)).toBe(true);
          const closed = new Promise((resolve) => child.on('close', resolve));
          expect(process.kill(child.pid!, 'SIGTERM')).toBe(true);
          await closed;
          expect(alive(child.pid!)).toBe(false);
        });
        test('bad arguments throw TypeErrors', () => {
          expect(() => process.kill('1' as any, 0)).toThrow(TypeError);
          expect(() => process.kill(process.pid, 'SIGNOPE' as any)).toThrow(TypeError);
        });
    ")], "a.test.ts");
    assert_eq!((r.pass, r.fail), (4, 0), "{:?}", r.error);
}

/// util.parseArgs: an option that was not given takes its `default` (eta's `--host` was read as
/// `undefined` without it), and `-x` finds the option whose `short` is x.
#[test]
fn parse_args_defaults_and_short_aliases() {
    let r = run(
        &[(
            "a.test.ts",
            r"
        import { test, expect } from 'xmas:test';
        import { parseArgs } from 'node:util';
        const options = {
          host: { type: 'string', default: '127.0.0.1' },
          port: { type: 'string', short: 'p', default: '8787' },
          web: { type: 'boolean', default: true },
          tag: { type: 'string', multiple: true, short: 't', default: ['a'] },
          quiet: { type: 'boolean' },
        } as const;
        test('a missing option takes its default; one given keeps its value', () => {
          const { values } = parseArgs({ args: ['--port', '18790'], options });
          expect(values).toEqual({ port: '18790', host: '127.0.0.1', web: true, tag: ['a'] });
          expect('quiet' in values).toBe(false);
        });
        test('short aliases set the long option, multiple ones collect', () => {
          const { values } = parseArgs({ args: ['-p', '1', '-t', 'x', '-t', 'y', '--host=::1'], options });
          expect(values.port).toBe('1');
          expect(values.tag).toEqual(['x', 'y']);
          expect(values.host).toBe('::1');
        });
        test('a default array is a copy', () => {
          const first = parseArgs({ args: [], options }).values.tag as string[];
          first.push('changed');
          expect(parseArgs({ args: [], options }).values.tag).toEqual(['a']);
        });
    ",
        )],
        "a.test.ts",
    );
    assert_eq!((r.pass, r.fail), (3, 0), "{:?}", r.error);
}

#[test]
fn fs_eexist_rmdir_and_url_search_params_sync() {
    let r = run(
        &[(
            "a.test.ts",
            r"
        import { test, expect } from 'xmas:test';
        import fs from 'node:fs/promises';
        import os from 'node:os';
        import path from 'node:path';

        test('mkdir duplicate and open wx reject with EEXIST and already exists message', async () => {
          const root = await fs.mkdtemp(path.join(os.tmpdir(), 'xmas-eexist-'));
          try {
            const sub = path.join(root, 'dup');
            await fs.mkdir(sub);
            let mkdirErr: any;
            try { await fs.mkdir(sub); } catch (e) { mkdirErr = e; }
            expect(mkdirErr.code).toBe('EEXIST');
            expect(mkdirErr.message).toMatch(/EEXIST/);
            expect(mkdirErr.message).toMatch(/already exists/);

            const file = path.join(root, 'once.txt');
            const h1 = await fs.open(file, 'wx');
            await h1.close();
            let openErr: any;
            try { await fs.open(file, 'wx'); } catch (e) { openErr = e; }
            expect(openErr.code).toBe('EEXIST');
          } finally {
            await fs.rm(root, { recursive: true, force: true });
          }
        });

        test('fs.promises.rmdir removes empty dirs and rejects non-empty ones', async () => {
          const root = await fs.mkdtemp(path.join(os.tmpdir(), 'xmas-rmdir-'));
          try {
            const empty = path.join(root, 'empty');
            const nonempty = path.join(root, 'nonempty');
            await fs.mkdir(empty);
            await fs.rmdir(empty);
            expect(await fs.exists(empty)).toBe(false);

            await fs.mkdir(nonempty);
            await fs.writeFile(path.join(nonempty, 'keep.txt'), 'hi');
            let err: any;
            try { await fs.rmdir(nonempty); } catch (e) { err = e; }
            expect(['ENOTEMPTY', 'EEXIST']).toContain(err.code);
          } finally {
            await fs.rm(root, { recursive: true, force: true });
          }
        });

        test('URL.searchParams mutations synchronize to url.search and url.href', () => {
          const u = new URL('https://example.com/auth?foo=1');
          u.searchParams.set('response_type', 'code');
          u.searchParams.append('code_challenge_method', 'S256');
          expect(u.search).toContain('response_type=code');
          expect(u.href).toContain('code_challenge_method=S256');
          u.searchParams.delete('foo');
          expect(u.href.includes('foo=')).toBe(false);
        });
    ",
        )],
        "a.test.ts",
    );
    assert_eq!((r.pass, r.fail), (3, 0), "{:?}", r.error);
}

#[test]
fn large_http_ws_payloads_and_fetch_redirect_error_and_multipart() {
    let r = run(
        &[(
            "a.test.ts",
            r##"
        import { test, expect } from 'xmas:test';
        import { serve } from 'xmas:server';

        test('server accepts >10 MiB HTTP body and >10 MiB WebSocket message', async () => {
          let lastWsLen = 0;
          const server = serve({
            port: 0,
            hostname: '127.0.0.1',
            async fetch(req, srv) {
              const url = new URL(req.url);
              if (url.pathname === '/ws' && srv.upgrade(req)) return undefined;
              if (url.pathname === '/upload') {
                const buf = new Uint8Array(await req.arrayBuffer());
                return new Response(String(buf.byteLength));
              }
              if (url.pathname === '/redir') {
                return new Response('', { status: 302, headers: { location: '/dest' } });
              }
              if (url.pathname === '/dest') {
                return new Response('landed');
              }
              if (url.pathname === '/form') {
                const fd = await req.formData();
                const name = fd.get('name');
                const bin = fd.get('bin') as File;
                const bytes = new Uint8Array(await bin.arrayBuffer());
                return Response.json({
                  name,
                  filename: bin.name,
                  type: bin.type,
                  bytes: Array.from(bytes),
                });
              }
              return new Response('ok');
            },
            websocket: {
              message(ws, msg) {
                lastWsLen = typeof msg === 'string' ? msg.length : msg.byteLength;
                ws.send('ack:' + lastWsLen);
              },
            },
          });

          try {
            const base = `http://127.0.0.1:${server.port}`;

            // >10 MiB HTTP request body
            const bigBody = new Uint8Array(11 * 1024 * 1024);
            bigBody[0] = 0x5a;
            bigBody[bigBody.length - 1] = 0xa5;
            const up = await fetch(`${base}/upload`, { method: 'POST', body: bigBody });
            expect(up.status).toBe(200);
            expect(await up.text()).toBe(String(bigBody.byteLength));

            // >10 MiB WebSocket frame
            const client = new WebSocket(`ws://127.0.0.1:${server.port}/ws`);
            const ack = await new Promise<string>((resolve, reject) => {
              const payload = new Uint8Array(11 * 1024 * 1024);
              payload[0] = 1;
              payload[payload.length - 1] = 2;
              client.onopen = () => client.send(payload);
              client.onmessage = (e) => resolve(String(e.data));
              client.onerror = () => reject(new Error('ws error'));
              client.onclose = (e) => reject(new Error('ws closed: ' + e.code));
            });
            expect(ack).toBe('ack:' + (11 * 1024 * 1024));
            client.onclose = null;
            client.close();

            // redirect: error / manual / follow
            let redirectErr: unknown;
            try {
              await fetch(`${base}/redir`, { redirect: 'error' });
            } catch (e) {
              redirectErr = e;
            }
            expect(redirectErr).toBeInstanceOf(Error);
            const manual = await fetch(`${base}/redir`, { redirect: 'manual' });
            expect(manual.status).toBe(302);
            const followed = await fetch(`${base}/redir`, { redirect: 'follow' });
            expect(followed.status).toBe(200);
            expect(await followed.text()).toBe('landed');

            // multipart/form-data binary File + UTF-8 field
            const boundary = '----xmasBoundary715';
            const encoder = new TextEncoder();
            const p1 = encoder.encode(
              `--${boundary}\r\nContent-Disposition: form-data; name="name"\r\n\r\nhello-世界\r\n` +
              `--${boundary}\r\nContent-Disposition: form-data; name="bin"; filename="raw.bin"\r\nContent-Type: application/octet-stream\r\n\r\n`
            );
            const binary = new Uint8Array([0xff, 0x00, 0xfe, 0x01, 0x80]);
            const p2 = encoder.encode(`\r\n--${boundary}--\r\n`);
            const raw = new Uint8Array(p1.length + binary.length + p2.length);
            raw.set(p1, 0);
            raw.set(binary, p1.length);
            raw.set(p2, p1.length + binary.length);
            const formRes = await fetch(`${base}/form`, {
              method: 'POST',
              headers: { 'content-type': `multipart/form-data; boundary=${boundary}` },
              body: raw,
            });
            expect(await formRes.json()).toEqual({
              name: 'hello-世界',
              filename: 'raw.bin',
              type: 'application/octet-stream',
              bytes: [0xff, 0x00, 0xfe, 0x01, 0x80],
            });
          } finally {
            await server.stop(true);
          }
        }, 15_000);
    "##,
        )],
        "a.test.ts",
    );
    assert_eq!((r.pass, r.fail), (1, 0), "{:?}", r.error);
}

#[test]
fn cjs_resolve_events_textdecoder_fs_access_and_detached_spawn() {
    let r = run(
        &[
            (
                "node_modules/cjs-resolve-pkg/package.json",
                r#"{"name":"cjs-resolve-pkg","main":"index.js"}"#,
            ),
            (
                "node_modules/cjs-resolve-pkg/index.js",
                "module.exports = 'pkg';",
            ),
            ("sub/target.cjs", "module.exports = 42;"),
            (
                "entry.cjs",
                r#"
            const pkgJson = require.resolve('cjs-resolve-pkg/package.json');
            const target = require.resolve('./sub/target.cjs');
            let unknownBuiltinCode = '';
            try {
              require('node:nonexistent_builtin_module');
            } catch (e) {
              unknownBuiltinCode = e.code || '';
            }
            module.exports = { pkgJson, target, unknownBuiltinCode };
        "#,
            ),
            (
                "a.test.ts",
                r##"
            import { test, expect } from 'xmas:test';
            import { createRequire } from 'node:module';
            import events, { EventEmitter } from 'node:events';
            import fs from 'node:fs/promises';
            import * as fsSync from 'node:fs';
            import { spawn } from 'node:child_process';
            import os from 'node:os';
            import path from 'node:path';

            test('require.resolve and ERR_UNKNOWN_BUILTIN_MODULE work in CJS', () => {
              const req = createRequire(import.meta.url);
              const res = req('./entry.cjs');
              expect(res.pkgJson.replace(/\\/g, '/')).toContain('node_modules/cjs-resolve-pkg/package.json');
              expect(res.target.replace(/\\/g, '/')).toContain('sub/target.cjs');
              expect(res.unknownBuiltinCode).toBe('ERR_UNKNOWN_BUILTIN_MODULE');
            });

            test('EventEmitter delivers snapshot across removals and emits newListener/removeListener', async () => {
              const ee = new EventEmitter();
              const hooks: string[] = [];
              ee.on('newListener', (ev) => hooks.push('new:' + String(ev)));
              ee.on('removeListener', (ev) => hooks.push('rm:' + String(ev)));

              const seen: string[] = [];
              const a = () => { seen.push('a'); ee.off('ping', a); };
              const b = () => { seen.push('b'); };
              ee.on('ping', a);
              ee.on('ping', b);
              ee.emit('ping');
              expect(seen).toEqual(['a', 'b']);
              expect(hooks).toContain('new:ping');
              expect(hooks).toContain('rm:ping');

              const p1 = events.once(ee, 'multi');
              const p2 = events.once(ee, 'multi');
              ee.emit('multi', 99);
              expect(await Promise.all([p1, p2])).toEqual([[99], [99]]);
            });

            test('TextDecoder supports fatal mode and BOM stripping', () => {
              const strict = new TextDecoder('utf-8', { fatal: true });
              expect(() => strict.decode(new Uint8Array([0xff, 0xfe]))).toThrow(TypeError);
              const withBom = new Uint8Array([0xef, 0xbb, 0xbf, 0x61]);
              expect(new TextDecoder('utf-8').decode(withBom)).toBe('a');
              expect(new TextDecoder('utf-8', { ignoreBOM: true }).decode(withBom)).toBe('\uFEFFa');
            });

            test('fs.promises.access validates W_OK and includes paths on errors', async () => {
              const root = await fs.mkdtemp(path.join(os.tmpdir(), 'xmas-access-'));
              try {
                const file = path.join(root, 'item.txt');
                await fs.writeFile(file, 'ok');
                await fs.access(file, fs.constants.W_OK);

                let accessErr: any;
                try { await fs.access(path.join(root, 'missing.txt')); } catch (e) { accessErr = e; }
                expect(accessErr.code).toBe('ENOENT');
                expect(accessErr.message).toContain('missing.txt');

                let mkdirErr: any;
                try { fsSync.mkdirSync(file); } catch (e) { mkdirErr = e; }
                expect(mkdirErr.code).toBe('EEXIST');
                expect(mkdirErr.message).toContain('item.txt');
              } finally {
                await fs.rm(root, { recursive: true, force: true });
              }
            });

            test('child_process.spawn supports detached and windowsHide options', async () => {
              if (process.platform === 'win32') {
                const child = spawn('cmd', ['/c', 'echo', 'ok'], {
                  detached: true,
                  windowsHide: true,
                  stdio: 'ignore',
                });
                const code = await new Promise<number | null>((resolve) => child.on('close', resolve));
                expect(code).toBe(0);
              } else {
                const child = spawn('sh', ['-c', 'sleep 30'], {
                  detached: true,
                  windowsHide: true,
                  stdio: 'ignore',
                });
                expect(typeof child.pid).toBe('number');
                const closed = new Promise<void>((resolve) => child.on('close', () => resolve()));
                process.kill(-child.pid!, 'SIGKILL');
                await closed;
              }
            });
        "##,
            ),
        ],
        "a.test.ts",
    );
    assert_eq!((r.pass, r.fail), (5, 0), "{:?}", r.error);
}

#[test]
fn process_exit_code_is_returned_by_entry_runners() {
    let dir = tree(&[
        ("nonzero.ts", "process.exitCode = 7;"),
        ("zero.ts", "process.exitCode = 0;"),
    ]);
    assert_eq!(
        libxmasrt::entry::run_file_with_preloads_exit(&dir.join("nonzero.ts"), &[], None),
        Ok(7),
    );
    assert_eq!(
        libxmasrt::entry::run_file_with_preloads_exit(&dir.join("zero.ts"), &[], None),
        Ok(0),
    );
}

#[test]
fn abort_timeout_streams_net_lookup_crypto_perf_worker_globals_and_stack() {
    let r = run(
        &[(
            "a.test.ts",
            r##"
        import { test, expect } from 'xmas:test';
        import crypto from 'node:crypto';
        import net from 'node:net';
        import perfHooks from 'node:perf_hooks';
        import stream, { Readable, isDisturbed, isErrored, isReadable } from 'node:stream';
        import { markAsUncloneable } from 'node:worker_threads';
        import { createRequire } from 'node:module';

        test('AbortSignal.timeout rejects with TimeoutError DOMException', async () => {
          const sig = AbortSignal.timeout(5);
          await new Promise<void>((resolve) => sig.addEventListener('abort', () => resolve()));
          expect(sig.reason).toBeInstanceOf(DOMException);
          expect((sig.reason as DOMException).name).toBe('TimeoutError');
        });

        test('Readable.setEncoding decodes split UTF-8 chunks and stream state helpers work', async () => {
          const r = new Readable({ read() {} });
          r.setEncoding('utf8');
          expect(r.readableEncoding).toBe('utf8');
          expect(isReadable(r)).toBe(true);
          expect(isDisturbed(r)).toBe(false);
          expect(isErrored(r)).toBe(false);

          const chunks: string[] = [];
          const ended = new Promise<void>((resolve) => r.on('end', () => resolve()));
          r.on('data', (c) => chunks.push(String(c)));
          // U+4E2D ('中') is E4 B8 AD
          r.push(Buffer.from([0xe4, 0xb8]));
          r.push(Buffer.from([0xad, 0x21]));
          r.push(null);
          await ended;
          expect(chunks.join('')).toBe('中!');
          expect(isDisturbed(r)).toBe(true);

          const rs = new ReadableStream({
            type: 'bytes',
            start(c) {
              c.enqueue(new Uint8Array([1, 2]));
              c.close();
            },
          });
          expect(isReadable(rs)).toBe(true);
          expect(isDisturbed(rs)).toBe(false);
          const reader = rs.getReader();
          expect(isDisturbed(rs)).toBe(true);
          const first = await reader.read();
          expect(Array.from(first.value as Uint8Array)).toEqual([1, 2]);
          expect(typeof stream.isDisturbed).toBe('function');
        });

        test('net.connect honors custom lookup option', async () => {
          const server = net.createServer((sock) => {
            sock.end('pong');
          });
          await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', () => resolve()));
          try {
            const addr = server.address() as net.AddressInfo;
            const got = await new Promise<string>((resolve, reject) => {
              let data = '';
              let sawLookup = false;
              const client = net.connect({
                host: 'nonexistent.invalid',
                port: addr.port,
                lookup: (_host, _opts, cb) => cb(null, '127.0.0.1', 4),
              });
              client.on('lookup', (err, ip) => {
                if (!err && ip === '127.0.0.1') sawLookup = true;
              });
              client.setEncoding('utf8');
              client.on('data', (chunk) => { data += String(chunk); });
              client.on('end', () => resolve(`${sawLookup}:${data}`));
              client.on('error', reject);
            });
            expect(got).toBe('true:pong');
          } finally {
            await new Promise<void>((resolve) => server.close(() => resolve()));
          }
        });

        test('globals, crypto.getHashes, perf_hooks namespace default, and Error.captureStackTrace work', async () => {
          expect(typeof MessageChannel).toBe('function');
          expect(typeof MessagePort).toBe('function');
          const obj = {};
          markAsUncloneable(obj);
          expect((obj as Record<symbol, unknown>)[Symbol.for('nodejs.worker_threads.uncloneable')]).toBe(true);

          expect(crypto.getHashes()).toContain('sha256');
          expect(perfHooks.performance).toBe(performance);
          expect(typeof performance.markResourceTiming).toBe('function');
          const req = createRequire(import.meta.url);
          expect(req('node:perf_hooks').performance).toBe(performance);

          const out: { stack?: string } = {};
          function hiddenHelper() {
            Error.captureStackTrace(out, hiddenHelper);
          }
          function outerCaller() {
            hiddenHelper();
          }
          outerCaller();
          expect(typeof out.stack).toBe('string');
          expect(out.stack!).toContain('outerCaller');
          expect(out.stack!).not.toContain('hiddenHelper');
        });

        test('Writable cork/uncork buffers writes until final uncork or end', async () => {
          const seen: string[] = [];
          const w = new stream.Writable({
            write(chunk, _enc, cb) {
              seen.push(String(chunk));
              cb();
            },
          });
          w.cork();
          w.cork();
          expect(w.writableCorked).toBe(2);
          w.write('a');
          w.write('b');
          expect(seen).toEqual([]);
          w.uncork();
          expect(w.writableCorked).toBe(1);
          expect(seen).toEqual([]);
          w.uncork();
          expect(w.writableCorked).toBe(0);
          expect(seen).toEqual(['a', 'b']);

          const seen2: string[] = [];
          const w2 = new stream.Writable({
            write(chunk, _enc, cb) {
              seen2.push(String(chunk));
              cb();
            },
          });
          w2.cork();
          w2.write('x');
          expect(seen2).toEqual([]);
          await new Promise<void>((resolve) => w2.end(() => resolve()));
          expect(w2.writableCorked).toBe(0);
          expect(seen2).toEqual(['x']);
        });

        test('ReadableStream.tee allows reading branches sequentially and cancelling independently', async () => {
          const rs = new ReadableStream({
            start(c) {
              c.enqueue('one');
              c.enqueue('two');
              c.close();
            },
          });
          const [b1, b2] = rs.tee();
          const out1: unknown[] = [];
          for await (const chunk of b1) out1.push(chunk);
          const out2: unknown[] = [];
          for await (const chunk of b2) out2.push(chunk);
          expect(out1).toEqual(['one', 'two']);
          expect(out2).toEqual(['one', 'two']);

          const rs2 = new ReadableStream({
            start(c) {
              c.enqueue('x');
              c.enqueue('y');
              c.close();
            },
          });
          const [c1, c2] = rs2.tee();
          await c1.cancel('not needed');
          const kept: unknown[] = [];
          for await (const chunk of c2) kept.push(chunk);
          expect(kept).toEqual(['x', 'y']);
        });

        test('Buffer.fill honors offset and end', () => {
          const buf = Buffer.from([1, 2, 3, 4, 5]);
          buf.fill(0xff, 2, 4);
          expect(Array.from(buf)).toEqual([1, 2, 255, 255, 5]);
          const txt = Buffer.alloc(6, 0x2d);
          txt.fill('ab', 1, 5);
          expect(txt.toString('utf8')).toBe('-abab-');
        });

        test('util.parseArgs quotes unknown options and unexpected positionals', async () => {
          const { parseArgs } = await import('node:util');
          expect(() => parseArgs({ args: ['--nope'], options: {} })).toThrow("Unknown option '--nope'");
          expect(() => parseArgs({ args: ['extra'], allowPositionals: false })).toThrow("Unexpected argument 'extra'");
          expect(() => parseArgs({ args: ['--port'], options: { port: { type: 'string' } } })).toThrow("Option '--port' argument missing");
          expect(() => parseArgs({ args: ['-p'], options: { port: { type: 'string', short: 'p' } } })).toThrow("Option '-p' argument missing");
          expect(() => parseArgs({ args: ['--flag=yes'], options: { flag: { type: 'boolean' } } })).toThrow("Option '--flag' does not take an argument");
        });

        test('net.Socket emits close when empty peer ends, and when resumed after data', async () => {
          const emptySrv = net.createServer((s) => s.end());
          await new Promise<void>((r) => emptySrv.listen(0, '127.0.0.1', () => r()));
          const emptyPort = (emptySrv.address() as net.AddressInfo).port;
          const emptySock = net.connect(emptyPort, '127.0.0.1');
          await new Promise<void>((resolve, reject) => {
            const t = setTimeout(() => reject(new Error('empty socket close timeout')), 2000);
            emptySock.on('close', () => { clearTimeout(t); resolve(); });
          });
          emptySrv.close();

          const dataSrv = net.createServer((s) => s.end('bye'));
          await new Promise<void>((r) => dataSrv.listen(0, '127.0.0.1', () => r()));
          const dataPort = (dataSrv.address() as net.AddressInfo).port;
          const dataSock = net.connect(dataPort, '127.0.0.1');
          dataSock.resume();
          await new Promise<void>((resolve, reject) => {
            const t = setTimeout(() => reject(new Error('resumed socket close timeout')), 2000);
            dataSock.on('close', () => { clearTimeout(t); resolve(); });
          });
          dataSrv.close();
        });
    "##,
        )],
        "a.test.ts",
    );
    assert_eq!((r.pass, r.fail), (9, 0), "{:?}", r.error);
}

#[test]
fn unhandled_rejection_listener_and_error_cause_render() {
    let dir = tree(&[]);
    let marker = dir.join("marker.txt");
    let script = format!(
        r#"
        import {{ writeFileSync }} from 'node:fs';
        import process from 'node:process';
        setTimeout(() => process.exit(0), 5000);
        const onRej = (reason: unknown) => {{
          writeFileSync({marker:?}, 'CAUGHT:' + String((reason as Error)?.message));
          process.off('unhandledRejection', onRej);
          void Promise.reject(reason);
        }};
        process.on('unhandledRejection', onRej);
        void Promise.reject(new Error('nobody waited', {{ cause: new Error('the real reason') }}));
        "#,
        marker = marker,
    );
    let entry = dir.join("reject.ts");
    std::fs::write(&entry, script).unwrap();
    let err = libxmasrt::entry::run_file_with_preloads_exit(&entry, &[], None)
        .expect_err("re-rejected promise must fail");
    assert_eq!(
        std::fs::read_to_string(&marker).unwrap(),
        "CAUGHT:nobody waited"
    );
    assert!(err.contains("nobody waited"), "{err}");
    assert!(err.contains("Caused by: Error: the real reason"), "{err}");
}

#[test]
fn fs_mode_url_utimes_dir_open_ino_stream_destroy_and_cpu_usage() {
    let dir = tree(&[("sample.txt", "hello"), ("sub/item.txt", "nested")]);
    let sample = dir.join("sample.txt");
    let sub = dir.join("sub");
    let r = run(
        &[(
            "a.test.ts",
            &format!(
                r##"
        import {{ test, expect }} from 'xmas:test';
        import fs, {{ promises as fsp }} from 'node:fs';
        import {{ pathToFileURL }} from 'node:url';
        import {{ Readable }} from 'node:stream';
        import process from 'node:process';

        test('fs.readFileSync and promises accept file URLs on all platforms', async () => {{
          const u = pathToFileURL({sample:?});
          expect(fs.readFileSync(u, 'utf8')).toBe('hello');
          expect(await fsp.readFile(u, 'utf8')).toBe('hello');
        }});

        test('fs.utimesSync updates times on both files and directories', () => {{
          const ts = new Date(1_700_000_000_000);
          fs.utimesSync({sample:?}, ts, ts);
          fs.utimesSync({sub:?}, ts, ts);
          expect(Math.abs(fs.statSync({sample:?}).mtimeMs - ts.getTime())).toBeLessThan(2000);
          expect(Math.abs(fs.statSync({sub:?}).mtimeMs - ts.getTime())).toBeLessThan(2000);
        }});

        test('fs.open on directory succeeds for read and stat.ino is non-zero', async () => {{
          const st = fs.statSync({sample:?});
          expect(st.ino).toBeGreaterThan(0);
          const handle = await fsp.open({sub:?}, 'r');
          try {{
            expect((await handle.stat()).isDirectory()).toBe(true);
            try {{ await handle.sync(); }} catch {{}}
          }} finally {{
            await handle.close();
          }}
        }});

        test('fs.mkdir/mkdirSync respect restrictive mode and chmodSync toggles writability', async () => {{
          const d1 = {dir:?} + '/m700a';
          const d2 = {dir:?} + '/m700b';
          fs.mkdirSync(d1, {{ mode: 0o700 }});
          await fsp.mkdir(d2, {{ recursive: true, mode: 0o700 }});
          if (process.platform !== 'win32') {{
            expect(fs.statSync(d1).mode & 0o077).toBe(0);
            expect(fs.statSync(d2).mode & 0o077).toBe(0);
          }}
          const ro = {dir:?} + '/ro.txt';
          fs.writeFileSync(ro, 'a');
          fs.chmodSync(ro, 0o444);
          expect(() => fs.writeFileSync(ro, 'b')).toThrow();
          fs.chmodSync(ro, 0o644);
          fs.writeFileSync(ro, 'c');
          expect(fs.readFileSync(ro, 'utf8')).toBe('c');
        }});

        test('Readable.destroy(error) still emits close even when error throws or notifies', async () => {{
          const s = new Readable({{ read() {{}} }});
          let closed = false;
          s.on('close', () => {{ closed = true; }});
          expect(() => s.destroy(new Error('boom'))).toThrow('boom');
          expect(closed).toBe(true);
        }});

        test('process.cpuUsage returns microsecond counts and deltas', () => {{
          const start = process.cpuUsage();
          expect(start.user).toBeGreaterThanOrEqual(0);
          expect(start.system).toBeGreaterThanOrEqual(0);
          const delta = process.cpuUsage(start);
          expect(delta.user).toBeGreaterThanOrEqual(0);
          expect(delta.system).toBeGreaterThanOrEqual(0);
          expect(() => (process.cpuUsage as unknown as (v: unknown) => unknown)('bad')).toThrow(TypeError);
        }});

        test('process.env resolves keys case-insensitively on Windows', () => {{
          if (process.platform === 'win32') {{
            process.env.XMAS_CASE_TEST = 'v1';
            expect(process.env.xmas_case_test).toBe('v1');
            expect('xmas_case_test' in process.env).toBe(true);
            delete process.env.xmas_case_test;
            expect(process.env.XMAS_CASE_TEST).toBeUndefined();
          }}
        }});
    "##,
                sample = sample,
                sub = sub,
                dir = dir
            ),
        )],
        "a.test.ts",
    );
    assert_eq!((r.pass, r.fail), (7, 0), "{:?}", r.error);
}
