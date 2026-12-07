//! xmas:pty: pseudo-terminal tests (POSIX PTY and Windows ConPTY).

use xmas_runtime::host::Host;
use xmas_runtime::host::console::Console;
use xmas_runtime::testrun::{Options, run_file};

mod common;
use common::tree;

#[cfg(unix)]
#[test]
fn posix_pty_runs_resizes_interrupts_and_closes() {
    let dir = tree(&[(
        "pty.test.ts",
        r#"
        import { describe, expect, it } from 'xmas:test';
        import { spawn } from 'xmas:pty';

        describe('xmas:pty', () => {
          it('writes commands, resizes, handles Ctrl-C, and closes', async () => {
            const pty = spawn('/bin/sh', [], { cols: 80, rows: 24, env: { ...process.env, PS1: '' } });
            let out = '';
            pty.onData((bytes) => {
              out += new TextDecoder().decode(bytes);
            });
            const until = async (pred: () => boolean) => {
              const deadline = Date.now() + 5000;
              while (!pred()) {
                if (Date.now() > deadline) throw new Error('timed out; out=' + out);
                await new Promise((r) => setTimeout(r, 20));
              }
            };
            pty.write("printf 'pty-%s\\n' ok\n");
            await until(() => out.includes('pty-ok'));
            pty.resize(100, 40);
            pty.write("stty size\n");
            await until(() => out.includes('40 100'));
            pty.write("printf 'go-%s\\n' now; sleep 30\n");
            await until(() => out.includes('go-now'));
            await new Promise((r) => setTimeout(r, 150));
            pty.write('\x03');
            await new Promise((r) => setTimeout(r, 100));
            pty.write("printf 'after-%s\\n' int\n");
            await until(() => out.includes('after-int'));
            pty.close();
            pty.kill('SIGKILL');
            const exit = await pty.exited;
            expect(exit).toBeDefined();
          }, 15_000);
        });
        "#,
    )]);
    let console = Console::capture();
    let r = run_file(
        &dir.join("pty.test.ts"),
        &Options::default(),
        Host::with_console(console.clone()),
    );
    print!("{}", console.take());
    assert_eq!((r.pass, r.fail), (1, 0), "{:?}", r.error);
}

#[cfg(windows)]
#[test]
fn windows_conpty_runs_resizes_interrupts_and_closes() {
    let dir = tree(&[(
        "pty.test.ts",
        r#"
        import { describe, expect, it } from 'xmas:test';
        import fs from 'node:fs';
        import { spawn } from 'xmas:pty';

        const until = async (
          pred: () => boolean,
          diag: () => string,
        ) => {
          const deadline = Date.now() + 15000;
          while (!pred()) {
            if (Date.now() > deadline) throw new Error('timed out; ' + diag());
            await new Promise((r) => setTimeout(r, 25));
          }
        };

        const stripAnsi = (s: string) => s.replace(/\x1b\[[0-9;?]*[ -/]*[@-~]/g, '').replace(/\x1b\][^\x07]*\x07/g, '');

        describe('xmas:pty (Windows ConPTY)', () => {
          it('writes commands, resizes, handles Ctrl-C, and closes', async () => {
            const cmd = spawn('cmd.exe', ['/Q'], { cols: 80, rows: 24 });
            let cmdOut = '';
            let cmdExitInfo: unknown = null;
            cmd.onData((bytes) => {
              cmdOut += new TextDecoder().decode(bytes);
            });
            void cmd.exited.then((info) => {
              cmdExitInfo = info;
            });
            cmd.write("echo pty-cmd-ok\r\n");
            await until(
              () => stripAnsi(cmdOut).includes('pty-cmd-ok'),
              () => 'step=cmd clean=' + JSON.stringify(stripAnsi(cmdOut)) + ' raw=' + JSON.stringify(cmdOut) + ' exit=' + JSON.stringify(cmdExitInfo),
            );
            cmd.resize(100, 40);
            cmd.write("exit 0\r\n");
            const cmdExit = await cmd.exited;
            expect(cmdExit.code).toBe(0);

            const gitSh = 'C:\\Program Files\\Git\\usr\\bin\\sh.exe';
            if (fs.existsSync(gitSh)) {
              const env: Record<string, string | undefined> = {
                ...process.env,
                TERM: 'xterm-256color',
                CHERE_INVOKING: '1',
                PS1: '',
              };
              const pathKey = Object.keys(env).find((k) => k.toUpperCase() === 'PATH') ?? 'PATH';
              env[pathKey] = 'C:\\Program Files\\Git\\usr\\bin;' + (env[pathKey] || '');
              const pty = spawn(gitSh, ['-i'], {
                cols: 80,
                rows: 24,
                env,
              });
              let out = '';
              let exitInfo: unknown = null;
              pty.onData((bytes) => {
                out += new TextDecoder().decode(bytes);
              });
              void pty.exited.then((info) => {
                exitInfo = info;
              });
              const clean = () => stripAnsi(out);
              const diag = (step: string) => () =>
                'step=' + step + ' clean=' + JSON.stringify(clean()) + ' raw=' + JSON.stringify(out) + ' exit=' + JSON.stringify(exitInfo);
              await until(() => out.length > 0, diag('sh-ready'));
              pty.write("printf 'pty-%s\\n' ok\n");
              await until(() => clean().includes('pty-ok'), diag('sh-hello'));
              pty.resize(100, 40);
              const resizeWait = Date.now() + 2000;
              while (!out.includes('\x1b[8;40;100t') && Date.now() < resizeWait) {
                await new Promise((r) => setTimeout(r, 25));
              }
              await new Promise((r) => setTimeout(r, 150));
              // MSYS2 sh.exe handling SIGWINCH after ResizePseudoConsole can swallow the first byte of the
              // next write when idle in readline; lead with a newline so `stty size` is never truncated.
              pty.write("\nstty size\n");
              await until(() => clean().includes('40 100'), diag('sh-resize'));
              pty.write("printf 'go-%s\\n' now; sleep 30\n");
              await until(() => clean().includes('go-now'), diag('sh-sleep'));
              await new Promise((r) => setTimeout(r, 1000));
              pty.write('\x03');
              await new Promise((r) => setTimeout(r, 300));
              pty.write("printf 'after-%s\\n' int\n");
              await until(() => clean().includes('after-int'), diag('sh-ctrlc'));
              pty.kill();
              pty.close();
              const exit = await pty.exited;
              expect(exit).toBeDefined();
            }
          }, 45_000);
        });
        "#,
    )]);
    let console = Console::capture();
    let r = run_file(
        &dir.join("pty.test.ts"),
        &Options::default(),
        Host::with_console(console.clone()),
    );
    print!("{}", console.take());
    assert_eq!((r.pass, r.fail), (1, 0), "{:?}", r.error);
}

#[cfg(not(any(unix, windows)))]
#[test]
fn unsupported_pty_refuses_cleanly() {
    let dir = tree(&[(
        "pty.test.ts",
        r#"
        import { expect, it } from 'xmas:test';
        import { spawn } from 'xmas:pty';

        it('throws on unsupported platform', () => {
          expect(() => spawn('cmd.exe')).toThrow('not supported');
        });
        "#,
    )]);
    let console = Console::capture();
    let r = run_file(
        &dir.join("pty.test.ts"),
        &Options::default(),
        Host::with_console(console.clone()),
    );
    print!("{}", console.take());
    assert_eq!((r.pass, r.fail), (1, 0), "{:?}", r.error);
}

#[cfg(any(unix, windows))]
#[test]
fn closing_pty_with_unread_backlog_does_not_deadlock() {
    let dir = tree(&[("blob.txt", &"x".repeat(700 * 1024))]);
    let blob = dir.join("blob.txt").to_string_lossy().into_owned();
    let test_src = format!(
        r#"
        import {{ expect, it }} from 'xmas:test';
        import {{ spawn }} from 'xmas:pty';

        it('closes cleanly even when unread output fills the backlog', async () => {{
          const blob = {blob:?};
          const file = process.platform === 'win32' ? 'cmd.exe' : '/bin/sh';
          const args = process.platform === 'win32'
            ? ['/Q', '/C', 'type "' + blob + '" & ping -n 6 127.0.0.1 >nul']
            : ['-c', 'cat "$1"; sleep 10', 'sh', blob];
          const pty = spawn(file, args, {{ cols: 80, rows: 24 }});
          // Hold the JS thread so ConPTY/PTY output fills the channel backlog before closing.
          const until = Date.now() + 250;
          while (Date.now() < until) {{}}
          pty.kill(process.platform === 'win32' ? undefined : 'SIGKILL');
          pty.close();
          const exit = await pty.exited;
          expect(exit).toBeDefined();
        }}, 15_000);
        "#
    );
    let dir2 = tree(&[("backlog.test.ts", &test_src)]);
    let console = Console::capture();
    let r = run_file(
        &dir2.join("backlog.test.ts"),
        &Options::default(),
        Host::with_console(console.clone()),
    );
    print!("{}", console.take());
    assert_eq!((r.pass, r.fail), (1, 0), "{:?}", r.error);
}

#[cfg(windows)]
#[test]
fn windows_conpty_git_sh_login_resize_and_long_output() {
    let dir = tree(&[(
        "pty-login.test.ts",
        r#"
        import { describe, expect, it } from 'xmas:test';
        import fs from 'node:fs';
        import { spawn } from 'xmas:pty';

        const stripAnsi = (s: string) =>
          s.replace(/\x1b\[[0-9;?]*[ -/]*[@-~]/g, '').replace(/\x1b\][^\x07]*\x07/g, '');

        const until = async (
          pred: () => boolean,
          timeoutMs: number,
          step: string,
          state: () => { out: string; exit: unknown },
        ) => {
          const started = Date.now();
          while (!pred()) {
            const elapsed = Date.now() - started;
            if (elapsed > timeoutMs) {
              const { out, exit } = state();
              throw new Error(
                `timed out step=${step} elapsed=${elapsed}ms len=${out.length} exit=${JSON.stringify(exit)} cleanTail=${JSON.stringify(stripAnsi(out).slice(-600))} rawTail=${JSON.stringify(out.slice(-600))}`,
              );
            }
            await new Promise((r) => setTimeout(r, 25));
          }
        };

        describe('xmas:pty (Windows ConPTY Git login shell)', () => {
          it('handles login shell resize without delay, Ctrl-C, and 800-line output', async () => {
            const gitSh = 'C:\\Program Files\\Git\\usr\\bin\\sh.exe';
            if (!fs.existsSync(gitSh)) return;

            const env: Record<string, string> = {};
            for (const [k, v] of Object.entries(process.env)) {
              if (typeof v === 'string') env[k] = v;
            }
            const pathKey = Object.keys(env).find((k) => k.toUpperCase() === 'PATH') ?? 'PATH';
            env[pathKey] = 'C:\\Program Files\\Git\\usr\\bin;C:\\Program Files\\Git\\bin;' + (env[pathKey] ?? '');
            env.TERM = 'xterm-256color';
            env.CHERE_INVOKING = '1';

            // Part A: immediate --login -i writes, resize + immediate stty size, and Ctrl-C.
            {
              const pty = spawn(gitSh, ['--login', '-i'], { cols: 80, rows: 24, env });
              let out = '';
              let exitInfo: unknown = null;
              pty.onData((bytes) => {
                out += new TextDecoder().decode(bytes);
              });
              void pty.exited.then((info) => {
                exitInfo = info;
              });
              const state = () => ({ out, exit: exitInfo });
              pty.write('\n');
              pty.write("printf 'hello-%s\\n' pty\n");
              await until(() => stripAnsi(out).includes('hello-pty'), 15_000, 'partA-hello', state);
              pty.resize(100, 40);
              pty.write('stty size\n');
              await until(() => stripAnsi(out).includes('40 100'), 10_000, 'partA-resize', state);
              pty.write("printf 'ready-%s\\n' go; sleep 30\n");
              await until(() => stripAnsi(out).includes('ready-go'), 10_000, 'partA-sleep', state);
              await new Promise((r) => setTimeout(r, 1000));
              pty.write('\x03');
              await new Promise((r) => setTimeout(r, 300));
              pty.write("printf 'marker-%s\\n' ok\n");
              await until(() => stripAnsi(out).includes('marker-ok'), 10_000, 'partA-ctrlc', state);
              pty.kill();
              pty.close();
              const exit = await pty.exited;
              expect(exit).toBeDefined();
            }

            // Part B: immediate 80KB pipeline output + exit 3.
            {
              const pty = spawn(gitSh, ['--login', '-i'], { cols: 80, rows: 24, env });
              let out = '';
              let exitInfo: unknown = null;
              pty.onData((bytes) => {
                out += new TextDecoder().decode(bytes);
              });
              void pty.exited.then((info) => {
                exitInfo = info;
              });
              const state = () => ({ out, exit: exitInfo });
              pty.write(
                "yes 0123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789 | head -n 800; printf 'tail-%s\\n' end\n",
              );
              await until(() => stripAnsi(out).includes('tail-end'), 30_000, 'partB-tail', state);
              pty.write('exit 3\n');
              const exit = await pty.exited;
              expect(exit.code).toBe(3);
            }
          }, 90_000);
        });
        "#,
    )]);
    let console = Console::capture();
    let r = run_file(
        &dir.join("pty-login.test.ts"),
        &Options::default(),
        Host::with_console(console.clone()),
    );
    print!("{}", console.take());
    assert_eq!((r.pass, r.fail), (1, 0), "{:?}", r.error);
}
