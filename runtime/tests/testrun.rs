//! `xmas test`: file discovery and the test interface, end to end.
mod common;

use common::tree;
use libxmasrt::host::Host;
use libxmasrt::testrun::{Options, find_tests, run_file};

fn result(body: &str) -> libxmasrt::testrun::FileResult {
    let dir = tree(&[("a.test.ts", body)]);
    run_file(&dir.join("a.test.ts"), &Options::default(), Host::capture())
}

#[test]
fn finds_test_files_by_name_and_skips_node_modules() {
    let dir = tree(&[
        ("a.test.ts", ""),
        ("sub/b_test.js", ""),
        ("c.spec.tsx", ""),
        ("plain.ts", ""),
        ("node_modules/x/d.test.js", ""),
    ]);
    let names: Vec<String> = find_tests(&dir, &[])
        .iter()
        .map(|p| {
            p.strip_prefix(&dir)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    assert_eq!(names, ["a.test.ts", "c.spec.tsx", "sub/b_test.js"]);
    assert_eq!(find_tests(&dir, &["sub".into()]).len(), 1);
}

#[test]
fn passing_failing_skipped_and_todo_are_counted() {
    let r = result(
        "import { test, expect } from 'xmas:test';
         test('ok', () => { expect(1).toBe(1); });
         test('bad', () => { expect(1).toBe(2); });
         test.skip('skipped', () => {});
         test.todo('later');",
    );
    assert_eq!((r.pass, r.fail, r.skip, r.todo, r.expects), (1, 1, 1, 1, 2));
    assert!(r.error.is_none());
}

#[test]
fn hooks_run_in_order_around_each_test() {
    let r = result(
        "import { describe, test, expect, beforeAll, beforeEach, afterEach, afterAll } from 'xmas:test';
         const log: string[] = [];
         describe('s', () => {
           beforeAll(() => { log.push('ba'); });
           beforeEach(() => { log.push('be'); });
           afterEach(() => { log.push('ae'); });
           afterAll(() => { log.push('aa'); });
           test('one', () => { log.push('1'); });
           test('two', () => { log.push('2'); });
         });
         test('after', () => { expect(log.join(',')).toBe('ba,be,1,ae,be,2,ae,aa'); });",
    );
    assert_eq!((r.pass, r.fail), (3, 0));
}

#[test]
fn matchers_and_negation() {
    let r = result(
        "import { test, expect } from 'xmas:test';
         test('m', () => {
           expect({ a: [1, { b: 2 }] }).toEqual({ a: [1, { b: 2 }] });
           expect({ a: 1, b: undefined }).toEqual({ a: 1 });
           expect({ a: 1, b: undefined }).not.toStrictEqual({ a: 1 });
           expect({ a: 1, b: 2 }).toMatchObject({ a: 1 });
           expect([1, 2, 3]).toContain(2);
           expect('abc').toMatch(/b/);
           expect(0.1 + 0.2).toBeCloseTo(0.3);
           expect(() => { throw new TypeError('boom'); }).toThrow('boom');
           expect(() => { throw new TypeError('boom'); }).toThrow(TypeError);
           expect({ a: { b: 1 } }).toHaveProperty('a.b', 1);
           expect(new Map([[1, 2]])).toEqual(new Map([[1, 2]]));
           expect(3).toBeGreaterThan(2);
           expect(1).not.toBe(2);
           expect({ n: 1, s: 'x' }).toEqual({ n: expect.any(Number), s: expect.stringContaining('x') });
         });
         test('a failing matcher throws', () => {
           expect(() => expect(1).toBe(2)).toThrow('Expected: 2');
           expect(() => expect(1).not.toBe(1)).toThrow('Expected: not 1');
         });",
    );
    assert_eq!((r.pass, r.fail), (2, 0));
}

#[test]
fn promises_resolves_rejects_and_done_callbacks() {
    let r = result(
        "import { test, expect } from 'xmas:test';
         test('resolves', async () => { await expect(Promise.resolve(5)).resolves.toBe(5); });
         test('rejects', async () => { await expect(Promise.reject(new Error('x'))).rejects.toThrow('x'); });
         test('done', (done) => { setTimeout(() => done(), 1); });
         test('each %s', () => {});
         test.each([[1, 2], [3, 4]])('sum %d %d', (a, b) => { expect(b - a).toBe(1); });",
    );
    assert_eq!((r.pass, r.fail), (6, 0));
}

#[test]
fn mocks_and_spies_record_and_restore() {
    let r = result(
        "import { test, expect, mock, spyOn } from 'xmas:test';
         test('mock', () => {
           const f = mock((x: number) => x * 2);
           f(2); f(3);
           expect(f).toHaveBeenCalledTimes(2);
           expect(f).toHaveBeenCalledWith(3);
           expect(f.mock.results[0].value).toBe(4);
           f.mockClear();
           expect(f).not.toHaveBeenCalled();
         });
         test('spy', () => {
           const o = { m() { return 1; } };
           const s = spyOn(o, 'm').mockReturnValue(9);
           expect(o.m()).toBe(9);
           s.mockRestore();
           expect(o.m()).toBe(1);
         });",
    );
    assert_eq!((r.pass, r.fail), (2, 0));
}

#[test]
fn a_test_that_never_settles_times_out() {
    let dir = tree(&[(
        "a.test.ts",
        "import { test } from 'xmas:test'; test('hang', async () => { await new Promise(() => {}); }, 30);",
    )]);
    let r = run_file(&dir.join("a.test.ts"), &Options::default(), Host::capture());
    assert_eq!((r.pass, r.fail), (0, 1));
}

#[test]
fn only_and_the_name_pattern_select_tests() {
    let r = result(
        "import { test } from 'xmas:test';
         test('a', () => {});
         test.only('b', () => {});",
    );
    assert_eq!((r.pass, r.fail), (1, 0));
    let dir = tree(&[(
        "a.test.ts",
        "import { test } from 'xmas:test'; test('keep me', () => {}); test('drop', () => { throw new Error('x'); });",
    )]);
    let options = Options {
        name_pattern: Some("keep".into()),
        ..Options::default()
    };
    let r = run_file(&dir.join("a.test.ts"), &options, Host::capture());
    assert_eq!((r.pass, r.fail), (1, 0));
}

#[test]
fn globals_work_without_an_import_and_a_broken_file_reports_an_error() {
    let r = result("test('g', () => { expect(1).toBe(1); });");
    assert_eq!((r.pass, r.fail), (1, 0));
    let r = result("this is a syntax error(");
    assert!(r.error.is_some());
}

/// Test cases in one file share a driver. Each creating a realm and providing the same host name
/// with its own callback must reach its own callback, once -- including when the realms'
/// evaluations are all in flight together.
#[test]
fn realms_of_concurrent_cases_keep_their_own_callbacks() {
    let r = result(
        "import { test, expect } from 'xmas:test';
         import { createRealm } from 'xmas:realm';
         const N = 24;
         const counts = new Array(N).fill(0);
         const realms = [];
         // Every case registers its callback before any realm evaluates: an import that resolved
         // through a table shared by the driver would find the last case's callback.
         for (let i = 0; i < N; i++) {
           test.concurrent('case ' + i, () => {
             const realm = createRealm({ name: 'case' + i });
             realm.provide('host:auth', { authorize: () => { counts[i]++; return i; } });
             realms.push([i, realm]);
           });
         }
         test('every case saw its own callback exactly once', async () => {
           const all = await Promise.all(realms.map(([i, realm]) => realm.evaluate(
             \"import { authorize } from 'host:auth'; await new Promise((r) => setTimeout(r, 2)); export default authorize();\",
           )));
           expect(all.map((out) => out.value)).toEqual(realms.map(([i]) => i));
           expect(counts).toEqual(new Array(N).fill(1));
         });
         for (let i = 0; i < 8; i++) {
           test('sequential ' + i, async () => {
             let calls = 0;
             const realm = createRealm();
             realm.provide('host:auth', { authorize: () => { calls++; } });
             await realm.evaluate(\"import { authorize } from 'host:auth'; authorize();\");
             expect(calls).toBe(1);
           });
         }",
    );
    assert!(r.error.is_none(), "{:?}", r.error);
    assert_eq!((r.pass, r.fail), (24 + 1 + 8, 0));
}

#[test]
fn serve_binds_its_own_port_outside_xmas_serve() {
    let r = result(
        "import { test, expect } from 'xmas:test';
         import { serve } from 'xmas:server';
         test('one server on a port the system picks', async () => {
           const server = serve({ hostname: '127.0.0.1', port: 0, fetch: (req) => new Response('hi ' + new URL(req.url).pathname) });
           expect(server.port > 0).toBe(true);
           expect(server.hostname).toBe('127.0.0.1');
           expect(String(server.url)).toBe('http://127.0.0.1:' + server.port + '/');
           const res = await fetch('http://127.0.0.1:' + server.port + '/x');
           expect(res.status).toBe(200);
           expect(await res.text()).toBe('hi /x');
           await server.stop();
         });
         test('two servers at once, each on its own port and handler', async () => {
           const a = serve({ hostname: '127.0.0.1', port: 0, fetch: () => new Response('a') });
           const b = serve({ hostname: '127.0.0.1', fetch: () => new Response('b') });
           expect(a.port > 0 && b.port > 0).toBe(true);
           expect(a.port === b.port).toBe(false);
           expect(await (await fetch('http://127.0.0.1:' + a.port + '/')).text()).toBe('a');
           expect(await (await fetch('http://127.0.0.1:' + b.port + '/')).text()).toBe('b');
           await a.stop();
           await b.stop();
         });
         test('stop frees the port', async () => {
           const first = serve({ hostname: '127.0.0.1', port: 0, fetch: () => new Response('first') });
           const port = first.port;
           await first.stop();
           let refused = false;
           try { await fetch('http://127.0.0.1:' + port + '/'); } catch (e) { refused = true; }
           expect(refused).toBe(true);
           const again = serve({ hostname: '127.0.0.1', port, fetch: () => new Response('again') });
           expect(again.port).toBe(port);
           expect(await (await fetch('http://127.0.0.1:' + port + '/')).text()).toBe('again');
           await again.stop();
         });
         test('a port that is taken is an error, not a silent second server', async () => {
           const taken = serve({ hostname: '127.0.0.1', port: 0, fetch: () => new Response('x') });
           expect(() => serve({ hostname: '127.0.0.1', port: taken.port, fetch: () => new Response('y') })).toThrow();
           await taken.stop();
         });",
    );
    assert!(r.error.is_none(), "{:?}", r.error);
    assert_eq!((r.pass, r.fail), (4, 0));
}

// ---- xmas:realm under the runner ----------------------------------------------------------------
//
// An evaluation is promise-driven over several turns, and an async linker or host binding adds
// timers and host work to those turns. Every one of these runs with a one-second test timeout, so a
// case that does not settle within it fails rather than passing late.

/// Run `body` as a test file with a one-second timeout, and say how long the whole file took.
fn within_a_second(body: &str) -> (libxmasrt::testrun::FileResult, std::time::Duration) {
    let dir = tree(&[("a.test.ts", body)]);
    let options = Options {
        timeout_ms: 1000,
        ..Options::default()
    };
    let started = std::time::Instant::now();
    let r = run_file(&dir.join("a.test.ts"), &options, Host::capture());
    (r, started.elapsed())
}

/// One test that evaluates a module with an import through an async linker, and awaits an async
/// host binding inside the realm. `{n}` keeps each copy's names its own.
fn realm_case(n: usize) -> String {
    format!(
        "test('realm {n}', async () => {{
           const r = createRealm();
           const get = async () => {{ await new Promise((ok) => setTimeout(ok, 1)); return {n}; }};
           const e = await r.evaluate(
             'import {{ x }} from \"dep\"; import {{ get }} from \"host\"; export default x + await get();',
             {{
               identifier: 'main.js',
               linker: async (specifier) => {{
                 await new Promise((ok) => setTimeout(ok, 1));
                 return specifier === 'dep'
                   ? r.source('export const x = 1;', 'dep.js')
                   : r.values({{ get }});
               }},
             }},
           );
           expect(e.value).toBe({n} + 1);
         }});\n"
    )
}

const REALM_HEAD: &str =
    "import { test, expect } from 'xmas:test';\nimport { createRealm } from 'xmas:realm';\n";

#[test]
fn a_realm_with_an_async_linker_and_an_async_host_binding_finishes() {
    let (r, _) = within_a_second(&format!("{REALM_HEAD}{}", realm_case(0)));
    assert_eq!((r.pass, r.fail, r.error), (1, 0, None));
}

#[test]
fn fifty_realm_evaluations_in_a_row_finish() {
    let body: String = (0..50).map(realm_case).collect();
    let (r, took) = within_a_second(&format!("{REALM_HEAD}{body}"));
    assert_eq!((r.pass, r.fail, r.error), (50, 0, None));
    // Each case is held to a second by its timeout; this only catches a run that crawls between
    // them, which no single test's timer would see.
    assert!(took < std::time::Duration::from_secs(30), "took {took:?}");
}

/// A realm evaluated at the top of the file, with an async linker: the tests declared after the
/// await are only there once the file has finished loading, so the run has to wait for that.
#[test]
fn a_top_level_await_on_a_realm_is_waited_for_before_the_run() {
    let (r, _) = within_a_second(&format!(
        "{REALM_HEAD}
         const r = createRealm();
         const top = await r.evaluate('import {{ x }} from \"dep\"; export default x;', {{
           identifier: 'main.js',
           linker: async () => {{
             await new Promise((ok) => setTimeout(ok, 5));
             return r.values({{ x: 41 }});
           }},
         }});
         test('after the await', () => {{ expect(top.value + 1).toBe(42); }});
         {}",
        realm_case(1)
    ));
    assert_eq!((r.pass, r.fail, r.error), (2, 0, None));
}

#[test]
fn a_top_level_await_that_throws_or_never_settles_is_the_files_error() {
    let (r, _) = within_a_second(
        "import { test } from 'xmas:test';
         await new Promise((ok) => setTimeout(ok, 5));
         throw new Error('late boom');
         test('never declared', () => {});",
    );
    let error = r.error.expect("a file that threw is an error");
    assert!(error.contains("late boom"), "{error}");

    let (r, _) = within_a_second("await new Promise(() => {});");
    let error = r.error.expect("a file that never loads is an error");
    assert!(error.contains("never finished loading"), "{error}");

    // Something keeps the loop busy, so only the deadline can say the load is stuck.
    let (r, took) = within_a_second("setInterval(() => {}, 10); await new Promise(() => {});");
    let error = r.error.expect("a file that never loads is an error");
    assert!(error.contains("did not finish loading"), "{error}");
    assert!(took < std::time::Duration::from_secs(10), "took {took:?}");
}

/// A host binding that is a request to a server in the same file: the server's side runs on the
/// realm's own sockets, which the runner has to count as work in flight.
#[test]
fn a_realm_awaiting_a_request_to_an_in_process_server_finishes() {
    let (r, _) = within_a_second(&format!(
        "{REALM_HEAD}
         import http from 'node:http';
         test('fetch', async () => {{
           const server = http.createServer((q, s) => s.end('hi'));
           await new Promise((ok) => server.listen(0, ok));
           const url = 'http://127.0.0.1:' + server.address().port;
           const r = createRealm();
           r.provide('host', {{ get: async () => (await fetch(url)).text() }});
           const e = await r.evaluate('import {{ get }} from \"host\"; export default await get();', {{ identifier: 'm.js' }});
           server.close();
           expect(e.value).toBe('hi');
         }});"
    ));
    assert_eq!((r.pass, r.fail, r.error), (1, 0, None));
}

/// `Array.prototype.slice` past the engine's 65,536-slot `ArrayCreate` reserve used to panic
/// (`index out of bounds` in quickjs-oxide's `array.rs`) and take the whole test run down. Every
/// element is checked, not just the length. 19,670,425 elements, which needs more than the default
/// heap, is in tests/array_slice_large.rs.
#[test]
fn slicing_arrays_past_65536_elements_keeps_every_element() {
    // A debug build fills a million elements in more than the default 5 s per test on a slow runner.
    let options = Options {
        timeout_ms: 120_000,
        ..Options::default()
    };
    let dir = tree(&[(
        "a.test.ts",
        "import { test, expect } from 'xmas:test';
         function same(b: number[], from: number, count: number): string {
           if (b.length !== count) return 'length ' + b.length;
           for (let i = 0; i < count; i++) {
             if (!(i in b) || b[i] !== from + i) return 'at ' + i + ': ' + b[i];
           }
           return 'ok';
         }
         for (const n of [65535, 65536, 65537, 70000, 100000, 1000000]) {
           test('slice of ' + n, () => {
             const a: number[] = new Array(n);
             for (let i = 0; i < n; i++) a[i] = i;
             expect(same(a.slice(0), 0, n)).toBe('ok');
             expect(same(a.slice(1), 1, n - 1)).toBe('ok');
             expect(same(a.slice(0, 10), 0, 10)).toBe('ok');
             const f = new Array(n).fill(1).slice(1);
             expect([f.length, f[f.length - 1], f.includes(undefined)]).toEqual([n - 1, 1, false]);
           });
         }",
    )]);
    let r = run_file(&dir.join("a.test.ts"), &options, Host::capture());
    assert!(r.error.is_none(), "{:?}", r.error);
    assert_eq!((r.pass, r.fail), (6, 0));
}

#[test]
fn preload_modules_run_first_in_the_same_realm_and_in_order() {
    let dir = tree(&[
        (
            "setup/one.ts",
            "globalThis.order = ['one']; await Promise.resolve(); globalThis.fixture = { ready: true };",
        ),
        ("setup/two.js", "globalThis.order.push('two');"),
        (
            "a.test.ts",
            "
            test('the preloads ran before this file', () => {
              expect((globalThis as any).order).toEqual(['one', 'two']);
              expect((globalThis as any).fixture).toEqual({ ready: true });
            });
        ",
        ),
    ]);
    let options = Options {
        preload: vec![dir.join("setup/one.ts"), dir.join("setup/two.js")],
        ..Options::default()
    };
    let r = run_file(&dir.join("a.test.ts"), &options, Host::capture());
    assert_eq!((r.pass, r.fail), (1, 0), "{:?}", r.error);
}

#[test]
fn a_missing_preload_is_the_files_error() {
    let dir = tree(&[("a.test.ts", "test('x', () => {});")]);
    let options = Options {
        preload: vec![dir.join("nope.ts")],
        ..Options::default()
    };
    let r = run_file(&dir.join("a.test.ts"), &options, Host::capture());
    assert!(
        r.error.as_deref().unwrap_or("").contains("--preload"),
        "{:?}",
        r.error
    );
}

#[test]
fn after_each_and_after_all_run_in_lifo_order_within_a_suite() {
    let r = result(
        "import { describe, test, expect, beforeEach, afterEach, beforeAll, afterAll } from 'xmas:test';
         const events: string[] = [];
         describe('stack', () => {
           beforeAll(() => events.push('ba1'));
           beforeAll(() => events.push('ba2'));
           beforeEach(() => events.push('be1'));
           beforeEach(() => events.push('be2'));
           afterEach(() => events.push('ae1'));
           afterEach(() => events.push('ae2'));
           afterAll(() => events.push('aa1'));
           afterAll(() => events.push('aa2'));
           test('one', () => { events.push('t1'); });
         });
         test('check', () => {
           expect(events).toEqual(['ba1', 'ba2', 'be1', 'be2', 't1', 'ae2', 'ae1', 'aa2', 'aa1']);
         });",
    );
    assert_eq!((r.pass, r.fail), (2, 0), "{:?}", r.error);
}
