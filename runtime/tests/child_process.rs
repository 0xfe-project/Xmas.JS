//! node:child_process against real commands: the streams spawn hands back, the callbacks exec and
//! execFile take, the blocking calls, a kill, and the input a child reads.

use libxmasrt::testkit::Harness;

/// Drive the loop until this global reads "yes".
fn run(h: &mut Harness, flag: &str) {
    for _ in 0..600 {
        h.driver().run_until_idle_blocking().expect("pump");
        if h.expect_text(&format!("String(globalThis.{flag})")) == "yes" {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    panic!("timed out waiting for {flag}");
}

/// Two commands as one line of the platform's shell, which exec runs as Node does: `;` separates
/// them in sh, `&` in cmd.exe.
fn shell_line(first: &str, second: &str) -> String {
    if cfg!(windows) {
        format!("{first}& {second}")
    } else {
        format!("{first}; {second}")
    }
}

fn harness() -> Harness {
    let mut h = Harness::with_modules();
    h.module(
        "app",
        r#"import { spawn, exec, execFile, spawnSync, execSync, execFileSync } from 'node:child_process';
           Object.assign(globalThis, { spawn, exec, execFile, spawnSync, execSync, execFileSync });"#,
    )
    .expect("module");
    h
}

#[test]
fn spawn_with_inherit_hands_the_output_to_this_process() {
    let mut h = harness();
    // The child writes to the descriptors this process already has, so nothing comes back on a
    // stream: the two readers report end at once, which is what a caller waiting on them sees.
    h.eval(
        r#"(async () => {
            const child = spawn('printf', ['inherited'], { stdio: 'inherit' });
            const chunks = [];
            child.stdout.on('data', (chunk) => chunks.push(chunk));
            await new Promise((done) => child.on('close', done));
            globalThis.result = chunks.length;
            globalThis.code = child.exitCode;
            globalThis.done = 'yes';
        })()"#,
    )
    .expect("eval");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(globalThis.result)"), "0");
    assert_eq!(h.expect_text("String(globalThis.code)"), "0");
}

#[test]
fn spawn_pipes_when_asked_for_pipes() {
    let mut h = harness();
    h.eval(
        r#"(async () => {
            const child = spawn('printf', ['piped'], { stdio: ['ignore', 'pipe', 'pipe'] });
            const chunks = [];
            child.stdout.on('data', (chunk) => chunks.push(Buffer.from(chunk)));
            await new Promise((done) => child.on('close', done));
            globalThis.result = chunks.map((chunk) => chunk.toString()).join('');
            globalThis.done = 'yes';
        })()"#,
    )
    .expect("eval");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(globalThis.result)"), "piped");
}

#[test]
fn spawn_hands_the_output_back_as_a_stream() {
    let mut h = harness();
    h.eval(
        r#"(async () => {
            const child = spawn('printf', ['hi there']);
            const chunks = [];
            child.stdout.on('data', (chunk) => chunks.push(Buffer.from(chunk)));
            await new Promise((done) => child.on('close', done));
            globalThis.result = chunks.map((chunk) => chunk.toString()).join('');
            globalThis.code = child.exitCode;
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(result)"), "hi there");
    assert_eq!(h.expect_number("code"), 0.0);
}

#[test]
fn exec_collects_the_output_and_calls_back() {
    let mut h = harness();
    h.eval(&format!(
        "globalThis.command = {:?};",
        shell_line("printf one", "printf two 1>&2")
    ))
    .expect("command");
    h.eval(
        r#"(async () => {
            await new Promise((done) => {
                exec(command, { encoding: 'utf8' }, (error, stdout, stderr) => {
                    globalThis.result = (error === null ? 'ok' : error.message) + '/' + stdout + '/' + stderr;
                    done();
                });
            });
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(result)"), "ok/one/two");
}

#[test]
fn exec_hands_back_the_error_of_a_failing_command() {
    let mut h = harness();
    h.eval(
        r#"(async () => {
            await new Promise((done) => {
                exec('exit 4', { encoding: 'utf8' }, (error, stdout, stderr) => {
                    globalThis.result = (error === null ? 'no error' : String(error.code)) + '/' + typeof stdout;
                    done();
                });
            });
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(result)"), "4/string");
}

#[test]
fn exec_file_does_not_go_through_a_shell() {
    let mut h = harness();
    h.eval(
        r#"(async () => {
            await new Promise((done) => {
                execFile('printf', ['%s', 'a b; rm -rf /'], { encoding: 'utf8' }, (error, stdout) => {
                    globalThis.result = error === null ? stdout : error.message;
                    done();
                });
            });
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(result)"), "a b; rm -rf /");
}

#[test]
fn exec_sync_returns_the_output() {
    let mut h = harness();
    h.eval(
        r#"globalThis.result = execSync('printf synced', { encoding: 'utf8' });
           globalThis.done = 'yes';"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(result)"), "synced");
}

#[test]
fn exec_sync_throws_with_the_status_and_the_output() {
    let mut h = harness();
    h.eval(&format!(
        "globalThis.command = {:?};",
        shell_line("printf left", "exit 5")
    ))
    .expect("command");
    h.eval(
        r#"try {
               execSync(command, { encoding: 'utf8' });
               globalThis.result = 'no throw';
           } catch (error) {
               globalThis.result = error.status + '/' + error.stdout;
           }
           globalThis.done = 'yes';"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(result)"), "5/left");
}

#[test]
fn spawn_sync_reports_the_status_and_the_output() {
    let mut h = harness();
    h.eval(
        r#"const spawned = spawnSync('printf', ['out'], { encoding: 'utf8' });
           globalThis.result = spawned.status + '/' + spawned.stdout;
           globalThis.done = 'yes';"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(result)"), "0/out");
}

#[test]
fn a_child_reads_what_is_written_to_it() {
    let mut h = harness();
    h.eval(
        r#"(async () => {
            const child = spawn('cat');
            const chunks = [];
            child.stdout.on('data', (chunk) => chunks.push(Buffer.from(chunk)));
            child.stdin.write('hello');
            child.stdin.end();
            await new Promise((done) => child.on('close', done));
            globalThis.result = chunks.map((chunk) => chunk.toString()).join('');
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(result)"), "hello");
}

#[test]
fn a_child_can_be_killed() {
    let mut h = harness();
    h.eval(
        r#"(async () => {
            const child = spawn('sleep', ['30']);
            const closed = new Promise((done) => child.on('close', (code, signal) => done({ code, signal })));
            child.kill('SIGKILL');
            const result = await closed;
            globalThis.result = String(result.code) + '/' + String(result.signal);
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(result)"), "null/SIGKILL");
}

#[test]
fn an_unknown_signal_is_refused_and_a_known_one_is_sent() {
    let mut h = harness();
    h.eval(
        r#"(async () => {
            const child = spawn('sleep', ['30']);
            try {
                child.kill('SIGTERM');
                try { child.kill('SIGNOPE'); globalThis.result = 'sent'; } catch (error) { globalThis.result = 'refused'; }
            } catch (error) {
                globalThis.result = error.message;
            }
            child.kill();
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(result)"), "refused");
}

#[test]
fn killing_an_exited_child_returns_false_without_throwing() {
    let mut h = harness();
    let line = if cfg!(windows) {
        "spawn('cmd', ['/c', 'exit 0'])"
    } else {
        "spawn('true', [])"
    };
    h.eval(&format!(
        r#"(async () => {{
            const child = {line};
            await new Promise((done) => child.on('close', done));
            globalThis.first = child.kill();
            globalThis.second = child.kill('SIGTERM');
            globalThis.killedFlag = child.killed;
            try {{
                child.kill('SIGNOPE');
                globalThis.bad = 'no throw';
            }} catch (error) {{
                globalThis.bad = 'threw';
            }}
            globalThis.done = 'yes';
        }})();"#
    ))
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(globalThis.first)"), "false");
    assert_eq!(h.expect_text("String(globalThis.second)"), "false");
    assert_eq!(h.expect_text("String(globalThis.killedFlag)"), "false");
    assert_eq!(h.expect_text("String(globalThis.bad)"), "threw");
}

#[test]
fn max_buffer_stops_a_command_that_says_too_much() {
    let mut h = harness();
    h.eval(
        r#"try {
               execSync('printf 0123456789', { maxBuffer: 4, encoding: 'utf8' });
               globalThis.result = 'no throw';
           } catch (error) {
               globalThis.result = error.code;
           }
           globalThis.done = 'yes';"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(
        h.expect_text("String(result)"),
        "ERR_CHILD_PROCESS_STDIO_MAXBUFFER"
    );
}

/// A variable this test process holds before any harness takes its snapshot of the environment:
/// it stands for a token the parent has and a child given its own `env` must not get.
#[cfg(unix)]
fn with_secret() -> Harness {
    static SET: std::sync::Once = std::sync::Once::new();
    SET.call_once(|| {
        // SAFETY: std's own environment lock covers every read std makes, and nothing in these
        // tests reads the environment outside std.
        unsafe { std::env::set_var("XMAS_SECRET_TEST", "hunter2") };
    });
    harness()
}

/// The names in `env`'s output, one per line, in order.
#[cfg(unix)]
const NAMES: &str =
    r#"(text) => String(text).split('\n').filter(Boolean).map((line) => line.split('=')[0])"#;

#[cfg(unix)]
#[test]
fn spawn_with_env_replaces_the_environment_instead_of_adding_to_it() {
    let mut h = with_secret();
    h.eval(&format!(
        r#"(async () => {{
            const names = {NAMES};
            const child = spawn('/usr/bin/env', [], {{ env: {{ A: '1' }} }});
            const chunks = [];
            child.stdout.on('data', (chunk) => chunks.push(Buffer.from(chunk)));
            await new Promise((done) => child.on('close', done));
            globalThis.result = names(chunks.map((chunk) => chunk.toString()).join('')).join(',');
            globalThis.done = 'yes';
        }})()"#
    ))
    .expect("eval");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(globalThis.result)"), "A");
}

#[cfg(unix)]
#[test]
fn exec_sync_with_env_does_not_see_the_parent_environment() {
    let mut h = with_secret();
    // Through /bin/sh, which may add its own (PWD, SHLVL): what matters is A in and the secret out.
    let out = h.expect_text(
        r#"(() => {
            const text = String(execSync('/usr/bin/env', { env: { A: '1' }, encoding: 'utf8' }));
            return [text.includes('A=1\n'), text.includes('XMAS_SECRET_TEST')].join('/');
        })()"#,
    );
    assert_eq!(out, "true/false");
}

#[cfg(unix)]
#[test]
fn without_env_a_child_inherits_process_env_as_js_left_it() {
    let mut h = with_secret();
    let out = h.expect_text(
        r#"(() => {
            const before = String(execFileSync('/usr/bin/env', [], { encoding: 'utf8' })).includes('XMAS_SECRET_TEST=hunter2\n');
            process.env.XMAS_CHANGED_TEST = 'changed';
            process.env.XMAS_SECRET_TEST = 'rotated';
            const after = String(execFileSync('/usr/bin/env', [], { encoding: 'utf8' }));
            delete process.env.XMAS_CHANGED_TEST;
            const removed = String(execSync('/usr/bin/env', { encoding: 'utf8' })).includes('XMAS_CHANGED_TEST');
            return [
                before,
                after.includes('XMAS_CHANGED_TEST=changed\n'),
                after.includes('XMAS_SECRET_TEST=rotated\n'),
                removed,
            ].join('/');
        })()"#,
    );
    assert_eq!(out, "true/true/true/false");
}

#[cfg(unix)]
#[test]
fn spawn_without_env_inherits() {
    let mut h = with_secret();
    h.eval(
        r#"(async () => {
            process.env.XMAS_SPAWNED_TEST = 'seen';
            const child = spawn('/usr/bin/env');
            const chunks = [];
            child.stdout.on('data', (chunk) => chunks.push(Buffer.from(chunk)));
            await new Promise((done) => child.on('close', done));
            const text = chunks.map((chunk) => chunk.toString()).join('');
            globalThis.result = [text.includes('XMAS_SECRET_TEST=hunter2\n'), text.includes('XMAS_SPAWNED_TEST=seen\n')].join('/');
            globalThis.done = 'yes';
        })()"#,
    )
    .expect("eval");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(globalThis.result)"), "true/true");
}

#[cfg(unix)]
#[test]
fn an_empty_env_is_an_empty_environment() {
    let mut h = with_secret();
    // No shell in between, so nothing is added: the child has no variables at all.
    assert_eq!(
        h.expect_text(r#"JSON.stringify(String(execFileSync('/usr/bin/env', [], { env: {}, encoding: 'utf8' })))"#),
        r#""""#
    );
    assert_eq!(
        h.expect_text(r#"spawnSync('/usr/bin/env', [], { env: {} }).stdout.toString()"#),
        ""
    );
}

#[cfg(unix)]
#[test]
fn env_values_become_strings_and_undefined_ones_are_left_out() {
    let mut h = with_secret();
    let out = h.expect_text(
        r#"String(execFileSync('/usr/bin/env', [], { env: { N: 1, B: true, U: undefined }, encoding: 'utf8' })).split('\n').filter(Boolean).sort().join(',')"#,
    );
    assert_eq!(out, "B=true,N=1");
}

/// Whether the operating system lists `pid` as a live process: `ps -p` on unix, `tasklist` on
/// windows. This is the cross-check that the number spawn hands back is the real one.
fn os_lists(pid: u32) -> bool {
    if cfg!(windows) {
        let out = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .output()
            .expect("tasklist");
        String::from_utf8_lossy(&out.stdout).contains(&pid.to_string())
    } else {
        std::process::Command::new("ps")
            .args(["-p", &pid.to_string()])
            .output()
            .expect("ps")
            .status
            .success()
    }
}

#[test]
fn spawn_sets_the_real_pid_of_a_child_that_is_still_running() {
    let mut h = harness();
    // Read on the line after spawn(), as a caller that hands it to a job object does.
    let (program, args) = if cfg!(windows) {
        ("ping", "['-n', '30', '127.0.0.1']")
    } else {
        ("sleep", "['30']")
    };
    h.eval(&format!(
        "globalThis.child = spawn('{program}', {args}); globalThis.pid = child.pid;"
    ))
    .expect("eval");
    assert_eq!(h.expect_text("typeof globalThis.pid"), "number");
    let pid: u32 = h
        .expect_text("String(globalThis.pid)")
        .parse()
        .expect("an integer pid");
    assert!(pid > 0);
    assert!(os_lists(pid), "the OS does not list pid {pid}");
    // Still the same number on the object, and it is the process kill() reaches.
    h.eval(
        r#"child.on('exit', () => { globalThis.done = 'yes'; });
           globalThis.same = child.pid === globalThis.pid;
           child.kill('SIGKILL');"#,
    )
    .expect("eval");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(globalThis.same)"), "true");
    assert!(!os_lists(pid), "pid {pid} outlived its kill");
}

#[test]
fn spawn_sets_the_real_pid_of_a_child_that_exits_at_once() {
    let mut h = harness();
    let line = if cfg!(windows) {
        "spawn('cmd', ['/c', 'exit 0'])"
    } else {
        "spawn('true', [])"
    };
    h.eval(&format!(
        r#"(async () => {{
            const child = {line};
            globalThis.pid = child.pid;
            await new Promise((done) => child.on('close', done));
            globalThis.after = child.pid;
            globalThis.done = 'yes';
        }})()"#
    ))
    .expect("eval");
    run(&mut h, "done");
    let pid: u32 = h
        .expect_text("String(globalThis.pid)")
        .parse()
        .expect("an integer pid");
    assert!(pid > 0);
    assert_ne!(pid, std::process::id());
    assert_eq!(h.expect_text("String(globalThis.after)"), pid.to_string());
}

#[test]
fn a_failed_spawn_has_no_pid() {
    let mut h = harness();
    h.eval(
        r#"const child = spawn('no-such-command-xmas-681', []);
           globalThis.pid = String(child.pid);
           child.on('error', () => { globalThis.done = 'yes'; });"#,
    )
    .expect("eval");
    run(&mut h, "done");
    assert_eq!(h.expect_text("globalThis.pid"), "undefined");
}

#[test]
fn spawn_sync_reports_the_pid_its_child_ran_as() {
    let mut h = harness();
    let line = if cfg!(windows) {
        "spawnSync('cmd', ['/c', 'exit 0'])"
    } else {
        "spawnSync('sh', ['-c', 'echo $$'], { encoding: 'utf8' })"
    };
    h.eval(&format!("globalThis.r = {line};")).expect("eval");
    let pid: u32 = h
        .expect_text("String(r.pid)")
        .parse()
        .expect("an integer pid");
    assert!(pid > 0);
    if !cfg!(windows) {
        // The shell prints its own pid: the same number spawnSync reports.
        assert_eq!(h.expect_text("String(r.stdout).trim()"), pid.to_string());
    }
}

#[test]
fn spawn_sync_stdout_is_a_buffer_when_encoding_is_omitted() {
    let mut h = harness();
    let line = if cfg!(windows) {
        "spawnSync('cmd', ['/c', 'echo runner'])"
    } else {
        "spawnSync('sh', ['-c', 'printf runner'])"
    };
    h.eval(&format!(
        "globalThis.r = {line};
         globalThis.ok = Buffer.isBuffer(r.stdout) && r.stdout.toString().trim() === 'runner';"
    ))
    .expect("eval");
    assert_eq!(h.expect_text("String(globalThis.ok)"), "true");
}

#[test]
fn spawn_with_unref_lets_the_event_loop_finish() {
    let mut h = harness();
    let (program, args) = if cfg!(windows) {
        ("ping", "['-n', '30', '127.0.0.1']")
    } else {
        ("sleep", "['30']")
    };
    let started = std::time::Instant::now();
    h.eval(&format!(
        "globalThis.child = spawn('{program}', {args}, {{ detached: true, stdio: 'ignore' }});
         globalThis.child.unref();"
    ))
    .expect("eval");
    h.driver().run_until_idle_blocking().expect("idle");
    let elapsed = started.elapsed();
    let _ = h.eval("globalThis.child.kill('SIGKILL');");
    assert!(
        elapsed < std::time::Duration::from_secs(5),
        "unref'd child blocked loop for {elapsed:?}"
    );
}

#[cfg(windows)]
#[test]
fn windows_spawn_respects_custom_path_and_verbatim_arguments() {
    let mut h = harness();
    let dir = std::env::temp_dir().join("xmas-empty-path-probe");
    let _ = std::fs::create_dir_all(&dir);
    h.eval(&format!(
        r#"(async () => {{
            const c = spawn('cmd.exe', ['/c', 'echo hi'], {{ env: {{ PATH: {dir:?} }} }});
            globalThis.errCode = await new Promise((resolve) => {{
                c.on('error', (e) => resolve(e.code));
            }});
            const verbatim = spawnSync('cmd.exe', ['/d', '/s', '/c', '"echo ok"'], {{
                windowsVerbatimArguments: true,
                encoding: 'utf8',
            }});
            globalThis.verbatimOut = String(verbatim.stdout).trim();
            const bare = spawnSync('cmd.exe', ['/c', 'echo', 'bare-ok'], {{
                env: {{}},
                encoding: 'utf8',
            }});
            globalThis.bareErr = bare.error ? bare.error.code : 'none';
            globalThis.bareOut = String(bare.stdout).trim();
            globalThis.done = 'yes';
        }})()"#,
        dir = dir.to_string_lossy().into_owned(),
    ))
    .expect("eval");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(globalThis.errCode)"), "ENOENT");
    assert_eq!(h.expect_text("String(globalThis.verbatimOut)"), "ok");
    assert_eq!(h.expect_text("String(globalThis.bareErr)"), "none");
    assert_eq!(h.expect_text("String(globalThis.bareOut)"), "bare-ok");
}
