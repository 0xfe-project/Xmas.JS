//! xmas:pty: POSIX pseudo-terminal tests.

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

#[cfg(not(unix))]
#[test]
fn non_unix_pty_refuses_cleanly() {
    let dir = tree(&[(
        "pty.test.ts",
        r#"
        import { expect, it } from 'xmas:test';
        import { spawn } from 'xmas:pty';

        it('throws on non-POSIX', () => {
          expect(() => spawn('cmd.exe')).toThrow('POSIX');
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
