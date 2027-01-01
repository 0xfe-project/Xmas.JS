//! `$` against real commands: output, exit codes, quoting, stderr, a timeout, and a command
//! whose output is bigger than the pipe backlog.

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

/// The command that prints where it runs: `pwd` in sh, a bare `cd` in cmd.exe.
const PWD: &str = if cfg!(windows) { "cd" } else { "pwd" };

/// Two commands as one line of the platform's shell: `;` separates them in sh, `&` in cmd.exe.
fn then(first: &str, second: &str) -> String {
    if cfg!(windows) {
        format!("{first}& {second}")
    } else {
        format!("{first}; {second}")
    }
}

/// `text` as a JS string literal.
fn js(text: &str) -> String {
    format!("{text:?}")
}

fn harness() -> Harness {
    let mut h = Harness::with_modules();
    // Quiet, so the captured console holds only what a test prints itself.
    h.eval("$.quiet = true;").expect("quiet");
    h
}

#[test]
fn a_command_answers_with_its_output() {
    let mut h = harness();
    h.eval(&format!(
        "globalThis.line = {};",
        js(&then("echo hi", "echo there"))
    ))
    .expect("line");
    h.eval(
        r#"(async () => {
            const out = await $`${$.raw(line)}`;
            // cmd.exe's echo ends each line with \r\n.
            globalThis.text = out.stdout.replace(/\r\n/g, '\n').replace(/\n$/, '');
            globalThis.code = out.exitCode;
            globalThis.ok = String(out.ok);
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(text)"), "hi\nthere");
    assert_eq!(h.expect_number("code"), 0.0);
    assert_eq!(h.expect_text("String(ok)"), "true");
}

#[test]
fn a_failing_command_throws_with_its_code() {
    let mut h = harness();
    h.eval(
        r#"(async () => {
            try {
                await $`exit 3`;
                globalThis.result = 'no throw';
            } catch (error) {
                globalThis.result = error.name + ':' + error.exitCode;
            }
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(result)"), "ProcessError:3");
}

#[test]
fn nothrow_hands_back_the_output_of_a_failing_command() {
    let mut h = harness();
    h.eval(&format!(
        "globalThis.line = {};",
        js(&then("printf gone", "exit 2"))
    ))
    .expect("line");
    h.eval(
        r#"(async () => {
            const out = await $`${$.raw(line)}`.nothrow();
            globalThis.result = out.stdout + '/' + out.exitCode;
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(result)"), "gone/2");
}

#[test]
fn a_value_is_quoted_for_the_shell() {
    let mut h = harness();
    h.eval(
        r#"(async () => {
            const dangerous = String.fromCharCode(39) + "a b; rm -rf /" + String.fromCharCode(39);
            const out = await $`printf %s ${dangerous}`;
            globalThis.result = out.stdout;
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(result)"), "'a b; rm -rf /'");
}

#[test]
fn stderr_is_kept_apart() {
    let mut h = harness();
    h.eval(
        r#"(async () => {
            const out = await $`printf oops 1>&2`;
            globalThis.result = out.stdout + '/' + out.stderr;
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(result)"), "/oops");
}

#[test]
fn a_timeout_kills_the_command() {
    let mut h = harness();
    h.eval(
        r#"(async () => {
            const started = Date.now();
            try {
                await $`sleep 30`.timeout(150);
                globalThis.result = 'no throw';
            } catch (error) {
                globalThis.result = error.message.indexOf('timed out') >= 0 ? 'timed out' : error.message;
            }
            globalThis.elapsed = Date.now() - started;
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(result)"), "timed out");
    assert!(
        h.expect_number("elapsed") < 3_000.0,
        "the timeout did not stop the command"
    );
}

#[test]
fn a_preset_timeout_given_as_a_string_kills_the_command() {
    let mut h = harness();
    h.eval(
        r#"(async () => {
            const started = Date.now();
            try {
                await $({ timeout: '200ms' })`sleep 30`;
                globalThis.result = 'no throw';
            } catch (error) {
                globalThis.result = error.name + ':' + (error.message.indexOf('timed out after 200ms') >= 0);
            }
            globalThis.elapsed = Date.now() - started;
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(result)"), "ProcessError:true");
    assert!(
        h.expect_number("elapsed") < 3_000.0,
        "the string timeout did not stop the command"
    );
}

#[test]
fn a_timeout_that_is_not_a_duration_is_an_error() {
    let mut h = harness();
    h.eval(
        r#"(() => {
            const tries = [
                () => $({ timeout: 'soon' }),
                () => $({ timeout: '5 parsecs' }),
                () => { $.timeout = '1.2.3s'; },
                () => $`true`.timeout('later'),
            ];
            globalThis.result = tries.map((attempt) => {
                try {
                    attempt();
                    return 'accepted';
                } catch (error) {
                    return error.name;
                }
            }).join(',');
            globalThis.left = String($.timeout);
        })();"#,
    )
    .expect("run");
    assert_eq!(
        h.expect_text("String(result)"),
        "TypeError,TypeError,TypeError,TypeError"
    );
    assert_eq!(h.expect_text("String(left)"), "undefined");
}

#[test]
fn a_command_runs_where_it_was_told_to() {
    let directory = std::env::temp_dir();
    let quoted = js(&directory.to_string_lossy());
    let mut h = harness();
    h.eval(&format!(
        r#"(async () => {{
            const out = await $`{PWD}`.cwd({quoted});
            globalThis.result = out.stdout.trim();
            globalThis.done = 'yes';
        }})();"#
    ))
    .expect("start");
    run(&mut h, "done");
    let seen = std::fs::canonicalize(h.expect_text("String(result)")).expect("canonical");
    let expected = std::fs::canonicalize(&directory).expect("canonical");
    assert_eq!(seen, expected);
}

#[test]
fn output_larger_than_the_pipe_backlog_arrives_whole() {
    let mut h = harness();
    h.eval(
        r#"(async () => {
            const out = await $`seq 1 50000`;
            globalThis.lines = out.stdout.split('\n').filter((line) => line !== '').length;
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_number("lines"), 50_000.0);
}

#[test]
fn an_interpolated_number_goes_in_as_a_number() {
    let mut h = harness();
    h.eval(
        r#"(async () => {
            const out = await $`printf %s ${7}`;
            globalThis.result = out.stdout;
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(result)"), "7");
}

// ---------- the zx surface around it ----------

#[test]
fn a_preset_carries_its_defaults_and_chains() {
    let mut h = harness();
    h.eval(
        r#"(async () => {
            const relaxed = $({ nothrow: true });
            const first = await relaxed`exit 1`;
            const both = relaxed({ quiet: true });
            const second = await both`exit 2`;
            globalThis.first = String(first.exitCode);
            globalThis.second = String(second.exitCode);
            globalThis.global_nothrow = String($.nothrow);
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(first)"), "1");
    assert_eq!(h.expect_text("String(second)"), "2");
    // A preset is a new $, not a change to the global one.
    assert_eq!(h.expect_text("String(global_nothrow)"), "false");
}

#[test]
fn sync_runs_the_line_before_it_returns() {
    let mut h = harness();
    h.eval(
        r#"const out = $.sync`printf synced`;
           globalThis.text = out.stdout;
           globalThis.code = out.exitCode;
           globalThis.done = 'yes';"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(text)"), "synced");
    assert_eq!(h.expect_number("code"), 0.0);
}

#[test]
fn sync_throws_unless_nothrow() {
    let mut h = harness();
    h.eval(
        r#"(async () => {
            let thrown = 'no throw';
            try { $.sync`exit 7`; } catch (error) { thrown = String(error.exitCode); }
            const relaxed = $({ nothrow: true });
            const kept = relaxed.sync`exit 7`;
            globalThis.thrown = thrown;
            globalThis.kept = String(kept.exitCode);
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(thrown)"), "7");
    assert_eq!(h.expect_text("String(kept)"), "7");
}

#[test]
fn a_command_gets_the_input_it_was_given() {
    let mut h = harness();
    h.eval(
        r#"(async () => {
            const out = await $({ input: 'from the caller\n' })`cat`;
            globalThis.text = out.stdout;
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(text)"), "from the caller\n");
}

#[test]
fn pipe_feeds_one_command_into_the_next() {
    let mut h = harness();
    h.eval(
        r#"(async () => {
            const counted = await $`printf 'one two three'`.pipe`wc -w`;
            const shouted = await $`printf 'hello'`.pipe($`tr a-z A-Z`);
            globalThis.counted = counted.stdout.trim();
            globalThis.shouted = shouted.stdout;
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(counted)"), "3");
    assert_eq!(h.expect_text("String(shouted)"), "HELLO");
}

#[test]
fn cd_changes_where_the_next_command_runs_and_within_puts_it_back() {
    let inner = std::env::temp_dir();
    let root = inner.ancestors().last().expect("a root").to_path_buf();
    let mut h = harness();
    h.eval(&format!(
        "globalThis.inner = {}; globalThis.root = {}; globalThis.pwd = {};",
        js(&inner.to_string_lossy()),
        js(&root.to_string_lossy()),
        js(PWD)
    ))
    .expect("places");
    h.eval(
        r#"(async () => {
            cd(inner);
            const inside = (await $`${$.raw(pwd)}`).stdout.trim();
            const nested = await within(async () => {
                cd(root);
                return (await $`${$.raw(pwd)}`).stdout.trim();
            });
            const after = (await $`${$.raw(pwd)}`).stdout.trim();
            globalThis.seen = [inside, nested, after].join('|');
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    let seen = h.expect_text("String(seen)");
    let seen: Vec<&str> = seen.split('|').collect();
    // /tmp is /private/tmp on macOS, and the windows temp directory may be a short 8.3 name, so
    // the places are compared once canonical.
    let canonical = |path: &str| std::fs::canonicalize(path).expect("canonical");
    assert_eq!(canonical(seen[0]), canonical(&inner.to_string_lossy()));
    assert_eq!(canonical(seen[1]), canonical(&root.to_string_lossy()));
    assert_eq!(seen[2], seen[0]);
}

#[test]
fn glob_finds_files_by_pattern() {
    let mut h = harness();
    // A tree of our own, so the test does not depend on what is in the repository.
    let root = std::env::temp_dir().join(format!("xmas-glob-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src/deep")).expect("directory");
    std::fs::write(root.join("src/a.ts"), "").expect("file");
    std::fs::write(root.join("src/deep/b.ts"), "").expect("file");
    std::fs::write(root.join("readme.md"), "").expect("file");
    h.eval(&format!(
        "$.cwd = '{}';",
        root.display().to_string().replace('\\', "/")
    ))
    .expect("cwd");
    h.eval(
        r#"(async () => {
            globalThis.top = glob.sync('*.md').join(',');
            globalThis.nested = glob.sync('src/**/*.ts').join(',');
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(top)"), "readme.md");
    assert_eq!(h.expect_text("String(nested)"), "src/a.ts,src/deep/b.ts");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn which_finds_a_program_on_the_path() {
    let mut h = harness();
    h.eval(
        r#"(async () => {
            const shell = await which('sh');
            const missing = await which('definitely-not-a-program-here', { nothrow: true });
            globalThis.found = /[\\/]sh(\.exe)?$/i.test(String(shell));
            globalThis.missing = String(missing);
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(found)"), "true");
    assert_eq!(h.expect_text("String(missing)"), "null");
}

#[test]
fn tmpdir_and_tmpfile_make_something_to_write_to() {
    let mut h = harness();
    h.eval(
        r#"const directory = tmpdir('inner');
           const file = tmpfile('note.txt', 'contents');
           globalThis.both = [directory.endsWith('/inner/'), fs.existsSync(directory), fs.readFileSync(file)].join('/');
           globalThis.done = 'yes';"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(both)"), "true/true/contents");
}

#[test]
fn minimist_parses_the_arguments_the_way_zx_does() {
    let mut h = harness();
    h.eval(
        r#"const parsed = minimist(['--name', 'x', '--flag', '-abc', '-n', '5', '--no-color', 'rest'], { boolean: ['flag'] });
           globalThis.seen = [parsed.name, String(parsed.flag), String(parsed.a && parsed.b && parsed.c), String(parsed.n), String(parsed.color), parsed._.join(',')].join('/');
           globalThis.done = 'yes';"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(seen)"), "x/true/true/5/false/rest");
}

#[test]
fn dotenv_parses_what_a_dotenv_file_says() {
    let mut h = harness();
    h.eval(
        r#"const values = dotenv.parse('# comment\nFOO=bar\nexport BAZ="quoted value"\n');
           globalThis.seen = values.FOO + '/' + values.BAZ;
           globalThis.done = 'yes';"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(seen)"), "bar/quoted value");
}

#[test]
fn chalk_writes_ansi_only_when_something_is_a_terminal() {
    let mut h = harness();
    h.eval(
        r#"globalThis.plain = chalk.red('x');
           globalThis.chained = chalk.red.bold('x');
           globalThis.done = 'yes';"#,
    )
    .expect("start");
    run(&mut h, "done");
    // Captured output is not a terminal, so nothing is coloured and the text is the text.
    assert_eq!(h.expect_text("String(plain)"), "x");
    assert_eq!(h.expect_text("String(chained)"), "x");
}

#[test]
fn echo_sleep_and_retry_do_what_they_say() {
    let mut h = harness();
    h.eval(
        r#"(async () => {
            echo('hello', 'world');
            echo`a ${1 + 1} b`;
            const started = Date.now();
            await sleep(20);
            const waited = Date.now() - started >= 15;
            let attempts = 0;
            const value = await retry(3, 1, () => {
                attempts += 1;
                if (attempts < 3) throw new Error('not yet');
                return 'third';
            });
            globalThis.seen = [waited, value, attempts].join('/');
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(seen)"), "true/third/3");
}

#[test]
fn retry_runs_the_callback_when_a_backoff_comes_second() {
    let mut h = harness();
    h.eval(
        r#"(async () => {
            const results = [];
            // expBackoff() as the delay: one failure, so one pause of a second.
            let calls = 0;
            const started = Date.now();
            const value = await retry(3, expBackoff(), () => {
                calls += 1;
                if (calls < 2) throw new Error('not yet ' + calls);
                return 'second';
            });
            results.push([value, calls, Date.now() - started >= 900].join(':'));
            // A function of our own, asked once per pause.
            calls = 0;
            const asked = [];
            const own = await retry(4, (attempt) => { asked.push(attempt); return 1; }, async () => {
                calls += 1;
                if (calls < 3) throw new Error('not yet ' + calls);
                return 'third';
            });
            results.push([own, calls, asked.join(',')].join(':'));
            // A duration string and a plain number.
            calls = 0;
            const text = await retry(3, '1ms', () => {
                calls += 1;
                if (calls < 3) throw new Error('not yet');
                return 'string';
            });
            results.push([text, calls].join(':'));
            calls = 0;
            const number = await retry(2, 0, () => {
                calls += 1;
                if (calls < 2) throw new Error('not yet');
                return 'number';
            });
            results.push([number, calls].join(':'));
            // Out of attempts: the last error is the one thrown.
            calls = 0;
            try {
                await retry(3, () => 1, () => {
                    calls += 1;
                    throw new Error('failure ' + calls);
                });
                results.push('no throw');
            } catch (error) {
                results.push([error.message, calls].join(':'));
            }
            globalThis.seen = results.join('/');
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(
        h.expect_text("String(seen)"),
        "second:2:true/third:3:0,1/string:3/number:2/failure 3:3"
    );
}

#[test]
fn every_entry_point_is_a_module_and_there_is_no_shared_object() {
    let mut h = harness();
    // No shared runtime object: every entry point is a module now, and this one is gone for good.
    h.eval("globalThis.seen = [typeof globalThis.Xmas, typeof globalThis.zx].join('/');")
        .expect("eval");
    assert_eq!(h.expect_text("String(seen)"), "undefined/undefined");

    // The helpers as a module of this runtime's own.
    let shell = h
        .module(
            "uses-shell",
            "import { $, glob, chalk } from 'xmas:shell';
             export const kinds = [typeof $, typeof glob, typeof chalk].join('/');",
        )
        .expect("import xmas:shell");
    let kinds = h.property(&shell, "kinds").expect("kinds");
    assert_eq!(
        libxmasrt::testkit::text_of(&kinds).as_deref(),
        Some("function/function/function")
    );

    // The server and the websocket handshake are modules too, named the same way.
    let named = h
        .module(
            "uses-server",
            "import { serve } from 'xmas:server';
             import { upgradeWebSocket } from 'xmas:websocket';
             export const kinds = [typeof serve, typeof upgradeWebSocket].join('/');",
        )
        .expect("import xmas:server and xmas:websocket");
    let kinds = h.property(&named, "kinds").expect("kinds");
    assert_eq!(
        libxmasrt::testkit::text_of(&kinds).as_deref(),
        Some("function/function")
    );

    // Another project's name stays unresolvable.
    let refused = h.module("zx-user", "import { $ } from 'zx'; export const value = 1;");
    assert!(refused.is_err(), "zx resolved as a module: {refused:?}");
}

#[test]
fn spinner_is_silent_when_stderr_is_not_a_terminal() {
    let mut h = harness();
    // The check the spinner reads is the host's own: __process_isatty exists and gave a boolean.
    h.eval(
        "globalThis.probe = [typeof __process_isatty, typeof process.stderr.isTTY, \
         String(process.stderr.isTTY === __process_isatty(2))].join('/');",
    )
    .expect("probe");
    assert_eq!(h.expect_text("String(probe)"), "function/boolean/true");

    h.eval(
        r#"(async () => {
            const written = [];
            const write = process.stderr.write;
            const was = process.stderr.isTTY;
            process.stderr.isTTY = false;
            process.stderr.write = (chunk) => { written.push(String(chunk)); return true; };
            try {
                const value = await spinner('working', async () => { await sleep(250); return 'v'; });
                const bare = await spinner(() => 'w');
                globalThis.seen = [value, bare, written.length].join('/');
            } catch (error) {
                globalThis.seen = 'threw: ' + error;
            } finally {
                process.stderr.write = write;
                process.stderr.isTTY = was;
            }
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(seen)"), "v/w/0");
}

#[test]
fn spinner_draws_when_stderr_is_a_terminal() {
    let mut h = harness();
    // A stand-in process whose stderr says it is a terminal: the spinner must ask it, draw frames,
    // and clear its line when the callback settles.
    h.eval(
        r#"(async () => {
            const real = globalThis.process;
            const written = [];
            let asked = 0;
            globalThis.process = {
                env: {},
                platform: real.platform,
                stderr: {
                    get isTTY() { asked += 1; return true; },
                    write(chunk) { written.push(String(chunk)); return true; },
                },
            };
            try {
                const value = await spinner('busy', async () => { await sleep(250); return 'v'; });
                const all = written.join('');
                globalThis.seen = [
                    value,
                    asked > 0,
                    written.length >= 2,
                    all.startsWith('\r- busy'),
                    all.includes('\r\\ busy'),
                    all.endsWith('\r      \r'),
                ].join('/');
            } catch (error) {
                globalThis.seen = 'threw: ' + error;
            } finally {
                globalThis.process = real;
            }
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(seen)"), "v/true/true/true/true/true");
}

/// A variable this test process holds before any harness takes its snapshot of the environment:
/// it stands for a token the parent has and a command given its own `env` must not get.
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

#[cfg(unix)]
#[test]
fn an_env_preset_replaces_the_environment() {
    let mut h = with_secret();
    // /bin/sh may add its own (PWD, SHLVL); what matters is A in and the secret out.
    h.eval(
        r#"(async () => {
            const scoped = $({ env: { A: '1' } });
            const out = String(await scoped`/usr/bin/env`);
            const chained = String(await $`/usr/bin/env`.env({ B: '2' }));
            const synced = String(scoped.sync`/usr/bin/env`);
            globalThis.result = [
                out.includes('A=1\n'), out.includes('XMAS_SECRET_TEST'),
                chained.includes('B=2\n'), chained.includes('XMAS_SECRET_TEST'),
                synced.includes('A=1\n'), synced.includes('XMAS_SECRET_TEST'),
            ].join('/');
            globalThis.done = 'yes';
        })()"#,
    )
    .expect("eval");
    run(&mut h, "done");
    assert_eq!(
        h.expect_text("String(globalThis.result)"),
        "true/false/true/false/true/false"
    );
}

#[cfg(unix)]
#[test]
fn chained_env_replaces_the_preset_env_too() {
    let mut h = with_secret();
    h.eval(
        r#"(async () => {
            const out = String(await $({ env: { A: '1' } })`/usr/bin/env`.env({ B: '2' }));
            globalThis.result = [out.includes('A=1'), out.includes('B=2\n')].join('/');
            globalThis.done = 'yes';
        })()"#,
    )
    .expect("eval");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(globalThis.result)"), "false/true");
}

#[cfg(unix)]
#[test]
fn the_default_env_is_process_env_as_js_left_it() {
    let mut h = with_secret();
    h.eval(
        r#"(async () => {
            const live = $.env === process.env;
            const before = String(await $`/usr/bin/env`);
            process.env.XMAS_CHANGED_TEST = 'changed';
            const after = String(await $`/usr/bin/env`);
            const synced = $.sync`/usr/bin/env`.stdout;
            globalThis.result = [
                live,
                before.includes('XMAS_SECRET_TEST=hunter2\n'),
                after.includes('XMAS_CHANGED_TEST=changed\n'),
                synced.includes('XMAS_CHANGED_TEST=changed\n'),
            ].join('/');
            globalThis.done = 'yes';
        })()"#,
    )
    .expect("eval");
    run(&mut h, "done");
    assert_eq!(
        h.expect_text("String(globalThis.result)"),
        "true/true/true/true"
    );
}

#[cfg(unix)]
#[test]
fn prefer_local_puts_node_modules_bin_on_the_inherited_path() {
    let mut h = with_secret();
    h.eval(
        r#"(async () => {
            const path = process.env.PATH;
            const out = String(await $({ cwd: '/tmp' })`printf %s "$PATH"`);
            globalThis.result = out === '/tmp/node_modules/.bin:' + path ? 'ok' : out;
            globalThis.done = 'yes';
        })()"#,
    )
    .expect("eval");
    run(&mut h, "done");
    assert_eq!(h.expect_text("String(globalThis.result)"), "ok");
}

#[test]
fn process_output_helpers_and_array_interpolation() {
    let mut h = harness();
    h.eval(
        r#"(async () => {
            const args = ['a', 'b c'];
            const echoed = await $`printf '%s\\n' ${args}`;
            const jsoned = await $`printf '{"k":1}'`;
            globalThis.result = JSON.stringify({
                lines: echoed.lines(),
                json: jsoned.json(),
                text: jsoned.text('utf8'),
            });
            globalThis.done = 'yes';
        })()"#,
    )
    .expect("eval");
    run(&mut h, "done");
    assert_eq!(
        h.expect_text("String(globalThis.result)"),
        r#"{"lines":["a","b c"],"json":{"k":1},"text":"{\"k\":1}"}"#
    );
}

#[cfg(unix)]
#[test]
fn abort_signal_and_timeout_with_background_descendant() {
    let mut h = harness();
    let dir = std::env::temp_dir().join(format!("xmas-exec-bg-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let bg_pid_file = dir.join("bg.pid");
    let pid_path = bg_pid_file.to_string_lossy().into_owned();
    h.eval(&format!(
        r#"(async () => {{
            const ac = new AbortController();
            setTimeout(() => ac.abort(new Error('stopped')), 30);
            let abortMsg = '';
            try {{
                await $({{ signal: ac.signal }})`sleep 10`;
            }} catch (e) {{
                abortMsg = e.message;
            }}
            const out = await $`sh -c 'sleep 30 & echo $! > "{pid_path}"; echo ok'`.timeout('150ms');
            globalThis.result = JSON.stringify({{ abortMsg, out: out.stdout.trim() }});
            globalThis.done = 'yes';
        }})()"#
    ))
    .expect("eval");
    run(&mut h, "done");
    assert_eq!(
        h.expect_text("String(globalThis.result)"),
        r#"{"abortMsg":"stopped","out":"ok"}"#
    );
    std::thread::sleep(std::time::Duration::from_millis(50));
    let bg_pid: i32 = std::fs::read_to_string(&bg_pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let alive = unsafe { libc::kill(bg_pid, 0) } == 0;
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        !alive,
        "background descendant {bg_pid} should have been killed"
    );
}

#[test]
fn process_promise_pid_starts_and_abort_kills() {
    let mut h = harness();
    h.eval(
        r#"(async () => {
            const ac = new AbortController();
            const p = $({ signal: ac.signal })`sleep 30`;
            const pid = p.pid;
            let settled = false;
            const waiter = p.catch(() => { settled = true; });
            ac.abort(new Error('stop'));
            await waiter;
            globalThis.result = JSON.stringify({
                validPid: Number.isInteger(pid) && pid > 0,
                started: p._started === true,
                settled,
                killAfterExit: p.kill(),
            });
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(
        h.expect_text("String(globalThis.result)"),
        r#"{"validPid":true,"started":true,"settled":true,"killAfterExit":false}"#
    );
}

#[test]
fn timeout_uses_host_timers_when_global_set_timeout_is_overridden() {
    let mut h = harness();
    h.eval(
        r#"(async () => {
            const origSetTimeout = globalThis.setTimeout;
            const origClearTimeout = globalThis.clearTimeout;
            let setCalls = 0;
            let clearCalls = 0;
            globalThis.setTimeout = (...args) => {
                setCalls += 1;
                return origSetTimeout(...args);
            };
            globalThis.clearTimeout = (id) => {
                clearCalls += 1;
                return origClearTimeout(id);
            };
            let timedOut = false;
            const started = Date.now();
            try {
                await $`sleep 30`.timeout(120);
            } catch (error) {
                timedOut = error.name === 'ProcessError' && error.message.indexOf('timed out') >= 0;
            } finally {
                globalThis.setTimeout = origSetTimeout;
                globalThis.clearTimeout = origClearTimeout;
            }
            globalThis.result = JSON.stringify({
                timedOut,
                fast: Date.now() - started < 3000,
                setCalls,
                clearCalls,
            });
            globalThis.done = 'yes';
        })();"#,
    )
    .expect("start");
    run(&mut h, "done");
    assert_eq!(
        h.expect_text("String(globalThis.result)"),
        r#"{"timedOut":true,"fast":true,"setCalls":0,"clearCalls":0}"#
    );
}

#[test]
fn custom_shell_option_is_used_for_template_execution() {
    let mut h = harness();
    if cfg!(windows) {
        let bash = std::path::Path::new(r"C:\Program Files\Git\usr\bin\bash.exe");
        if !bash.is_file() {
            return;
        }
        h.eval(&format!(
            r#"(async () => {{
                $.shell = {:?};
                $.prefix = 'set -euo pipefail;';
                const out = await $`echo hi`;
                globalThis.result = out.stdout.trim();
                globalThis.done = 'yes';
            }})()"#,
            bash.to_string_lossy().into_owned(),
        ))
        .expect("start");
    } else {
        h.eval(
            r#"(async () => {
                $.shell = '/bin/sh';
                const out = await $`printf '%s' 'ok'`;
                globalThis.result = out.stdout;
                globalThis.done = 'yes';
            })()"#,
        )
        .expect("start");
    }
    run(&mut h, "done");
    assert_eq!(
        h.expect_text("String(globalThis.result)"),
        if cfg!(windows) { "hi" } else { "ok" }
    );
}
