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

        const until = async (pred: () => boolean, label: () => string) => {
          const deadline = Date.now() + 15000;
          while (!pred()) {
            if (Date.now() > deadline) throw new Error('timed out; out=' + JSON.stringify(label()));
            await new Promise((r) => setTimeout(r, 25));
          }
        };

        const stripAnsi = (s: string) => s.replace(/\x1b\[[0-9;?]*[ -/]*[@-~]/g, '').replace(/\x1b\][^\x07]*\x07/g, '');

        describe('xmas:pty (Windows ConPTY)', () => {
          it('writes commands, resizes, handles Ctrl-C, and closes', async () => {
            const gitSh = 'C:\\Program Files\\Git\\usr\\bin\\sh.exe';
            if (fs.existsSync(gitSh)) {
              const pty = spawn(gitSh, [], {
                cols: 80,
                rows: 24,
                env: {
                  ...process.env,
                  PATH: 'C:\\Program Files\\Git\\usr\\bin;' + (process.env.PATH || ''),
                  PS1: '',
                },
              });
              let out = '';
              pty.onData((bytes) => {
                out += new TextDecoder().decode(bytes);
              });
              const clean = () => stripAnsi(out);
              pty.write("printf 'pty-%s\\n' ok\r\n");
              await until(() => clean().includes('pty-ok'), clean);
              pty.resize(100, 40);
              pty.write("stty size\r\n");
              await until(() => clean().includes('40 100'), clean);
              pty.write("printf 'go-%s\\n' now; sleep 30\r\n");
              await until(() => clean().includes('go-now'), clean);
              await new Promise((r) => setTimeout(r, 500));
              pty.write('\x03');
              await new Promise((r) => setTimeout(r, 300));
              pty.write("printf 'after-%s\\n' int\r\n");
              await until(() => clean().includes('after-int'), clean);
              pty.kill();
              pty.close();
              const exit = await pty.exited;
              expect(exit).toBeDefined();
            } else {
              const pty = spawn('cmd.exe', ['/Q'], { cols: 80, rows: 24 });
              let out = '';
              pty.onData((bytes) => {
                out += new TextDecoder().decode(bytes);
              });
              const clean = () => stripAnsi(out);
              pty.write("echo pty-cmd-ok\r\n");
              await until(() => clean().includes('pty-cmd-ok'), clean);
              pty.resize(100, 40);
              pty.write("exit 0\r\n");
              const exit = await pty.exited;
              expect(exit.code).toBe(0);
            }
          }, 30_000);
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
