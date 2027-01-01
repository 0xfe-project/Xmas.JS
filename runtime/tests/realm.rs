//! xmas:realm: a source string as a module, evaluated on demand.

use std::time::Duration;

use libxmasrt::testkit::{Harness, text_of};
use tachyon::engine::api::core::Value;

mod common;

/// Evaluate `body` with the realm prelude in scope, and read back what it answers.
///
/// The prelude installs `xmas:realm` on the global, so a test reaches it without importing a
/// module: `Harness::module` runs a module to completion but cannot wait for what the module
/// started, and `realm.evaluate` answers a promise.
fn run(h: &mut Harness, body: &str) -> String {
    let source =
        format!("(function(){{ const {{ createRealm }} = globalThis.__realm_module; {body} }})()");
    match h.eval(&source) {
        Ok(value) => text_of(&value).unwrap_or_else(|| format!("{value:?}")),
        Err(error) => panic!("{body} failed: {error}"),
    }
}

/// Run `h`'s jobs until `globalThis.__settled` is set, or until there is nothing left to run.
///
/// An evaluation is promise-driven: the import the realm starts settles over several turns of the
/// job queue, and how many depends on what the module itself awaited.
fn settle(h: &mut Harness) {
    for _ in 0..64 {
        let slice = h
            .driver()
            .slice()
            .unwrap_or_else(|error| panic!("slice: {error}"));
        if h.eval("globalThis.__settled !== undefined")
            .unwrap_or(Value::Undefined)
            == Value::Bool(true)
        {
            return;
        }
        if slice.jobs == 0 && slice.timers == 0 {
            return;
        }
    }
}

/// Evaluate `promise` in the realm, wait for it, and render what it answered.
///
/// A realm call answers a promise, so the answer is read back the way a caller reads one: through
/// `then`, once the jobs behind it have run.
fn settled(h: &mut Harness, promise: &str) -> String {
    h.eval("globalThis.__settled = undefined;").unwrap();
    h.eval(&format!(
        "{promise}.then(
           function (r) {{
             globalThis.__settled = r.value === undefined ? 'value:undefined' : 'value:' + JSON.stringify(r.value);
           }},
           function (e) {{ globalThis.__settled = 'error:' + e.name + ':' + e.message; }});
         undefined"
    ))
    .unwrap_or_else(|error| panic!("{promise}: {error}"));
    settle(h);
    run(h, "return String(globalThis.__settled);")
}

fn realm(h: &mut Harness) {
    run(
        h,
        "globalThis.__r = createRealm({ name: 'agent' }); return 'ok';",
    );
}

#[test]
fn a_source_string_runs_as_a_module() {
    let mut h = Harness::with_modules();
    realm(&mut h);
    assert_eq!(
        settled(&mut h, "globalThis.__r.evaluate('export default 1 + 1;')"),
        "value:2"
    );
}

#[test]
fn top_level_await_is_waited_for() {
    let mut h = Harness::with_modules();
    realm(&mut h);
    assert_eq!(
        settled(
            &mut h,
            "globalThis.__r.evaluate('const x = await Promise.resolve(5); export default x * 2;')"
        ),
        "value:10"
    );
}

#[test]
fn an_await_inside_the_module_does_not_change_the_answer() {
    let mut h = Harness::with_modules();
    realm(&mut h);
    // The await makes the module asynchronous, which is the path where the evaluation settles from
    // a job rather than from the call itself.
    assert_eq!(
        settled(
            &mut h,
            r#"globalThis.__r.evaluate('await null; await null; export default "deep";')"#
        ),
        "value:\"deep\""
    );
}

#[test]
fn a_module_without_a_default_export_answers_undefined() {
    let mut h = Harness::with_modules();
    realm(&mut h);
    assert_eq!(
        settled(&mut h, "globalThis.__r.evaluate('globalThis.__side = 1;')"),
        "value:undefined"
    );
    assert_eq!(h.expect_number("globalThis.__side"), 1.0);
}

#[test]
fn the_same_identifier_runs_again_as_a_new_module() {
    let mut h = Harness::with_modules();
    realm(&mut h);
    // A module record is handed back as it is, so a second evaluation under one name would answer
    // the first run's namespace and never run. The run number in the name is what stops that.
    let source = "globalThis.__n = (globalThis.__n || 0) + 1; export default globalThis.__n;";
    assert_eq!(
        settled(
            &mut h,
            &format!("globalThis.__r.evaluate({source:?}, {{ identifier: 'esm.js' }})")
        ),
        "value:1"
    );
    assert_eq!(
        settled(
            &mut h,
            &format!("globalThis.__r.evaluate({source:?}, {{ identifier: 'esm.js' }})")
        ),
        "value:2"
    );
}

#[test]
fn a_syntax_error_reaches_the_caller() {
    let mut h = Harness::with_modules();
    realm(&mut h);
    let out = settled(&mut h, "globalThis.__r.evaluate('export default ;')");
    assert!(out.starts_with("error:"), "{out}");
    assert!(out.contains("SyntaxError"), "{out}");
}

#[test]
fn a_throw_reaches_the_caller() {
    let mut h = Harness::with_modules();
    realm(&mut h);
    let out = settled(
        &mut h,
        "globalThis.__r.evaluate('throw new Error(\\'boom\\');')",
    );
    assert!(out.starts_with("error:"), "{out}");
    assert!(out.contains("boom"), "{out}");
}

#[test]
fn a_killed_realm_refuses_to_evaluate() {
    let mut h = Harness::with_modules();
    run(
        &mut h,
        "globalThis.__r = createRealm({ name: 'gone' }); globalThis.__r.kill(); return 'ok';",
    );
    assert_eq!(h.expect_number("globalThis.__r.killed ? 1 : 0"), 1.0);
    let out = run(
        &mut h,
        "try { globalThis.__r.evaluate('export default 1;'); return 'no throw'; } \
         catch (e) { return e.message; }",
    );
    assert!(out.contains("gone"), "{out}");
}

#[test]
fn evaluate_refuses_a_source_that_is_not_a_string() {
    let mut h = Harness::with_modules();
    realm(&mut h);
    let out = run(
        &mut h,
        "try { globalThis.__r.evaluate(42); return 'no throw'; } catch (e) { return e.name; }",
    );
    assert_eq!(out, "TypeError");
}

/// The promise `evaluate` answered with is rejected when the realm is killed under it, rather
/// than left waiting for a module the engine threw out of.
#[test]
fn kill_rejects_a_waiting_evaluation() {
    let mut h = Harness::with_modules();
    realm(&mut h);
    h.eval(
        "globalThis.__state = 'pending';
         globalThis.__r.evaluate('await new Promise(function () {})').then(
           function () { globalThis.__state = 'resolved'; },
           function (e) { globalThis.__state = 'rejected:' + e.message; });
         undefined",
    )
    .unwrap();
    for _ in 0..8 {
        let _ = h.driver().slice();
    }
    run(&mut h, "globalThis.__r.kill(); return 'killed';");
    for _ in 0..8 {
        h.driver().slice().unwrap();
    }
    let state = run(&mut h, "return String(globalThis.__state);");
    assert!(
        state.contains("rejected"),
        "the evaluation was not rejected: {state}"
    );
}

/// A loop the realm is running is interrupted by its kill switch, from another thread -- which is
/// the only way it can be, because JS gets no turn while the loop spins.
#[test]
fn kill_stops_a_running_loop() {
    let mut h = Harness::with_modules();
    realm(&mut h);
    h.eval(
        "globalThis.__state = 'pending';
         globalThis.__r.evaluate('globalThis.__ticks = 0; while (true) { globalThis.__ticks = globalThis.__ticks + 1; }').then(
           function () { globalThis.__state = 'resolved'; },
           function (e) { globalThis.__state = 'rejected:' + e.message; });
         undefined",
    )
    .unwrap();

    let switch = h.driver().host.realms.switch(0).expect("realm 0");
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(250));
        switch.kill();
    });

    let mut stopped = false;
    for _ in 0..50 {
        if h.driver()
            .timed(Duration::from_millis(400), |d| d.slice())
            .is_err()
        {
            stopped = true;
            break;
        }
    }
    for _ in 0..40 {
        let _ = h.driver().slice();
    }

    assert!(stopped, "the loop was never interrupted");
    let state = run(&mut h, "return String(globalThis.__state);");
    assert!(
        state.contains("rejected"),
        "the evaluation was not rejected: {state}"
    );
    assert_eq!(run(&mut h, "return String(globalThis.__r.killed);"), "true");
    // The driver is not left poisoned by the kill: a later loop still runs.
    assert_eq!(
        run(
            &mut h,
            "for (let i = 0; i < 1000; i++) {} return String(1 + 1);"
        ),
        "2"
    );
    let out = run(
        &mut h,
        "try { globalThis.__r.evaluate('1'); return 'no throw'; } catch (e) { return e.message; }",
    );
    assert!(out.contains("was killed"), "{out}");
}

#[test]
fn provide_makes_a_name_importable() {
    let mut h = Harness::with_modules();
    let out = run(
        &mut h,
        "const r = createRealm({ name: 'a' });
         r.provide('host:thing', { answer: 41, default: function () { return 'd'; } });
         r.evaluate(\"import thing, { answer } from 'host:thing'; globalThis.__got = [answer, thing()];\").then(
           () => { globalThis.__settled = true; },
           (e) => { globalThis.__error = String(e); globalThis.__settled = true; },
         );
         return 'started';",
    );
    assert_eq!(out, "started");
    settle(&mut h);
    assert_eq!(
        run(&mut h, "return String(globalThis.__error);"),
        "undefined",
        "the import failed"
    );
    assert_eq!(run(&mut h, "return String(globalThis.__got);"), "41,d");
}

#[test]
fn provide_replaces_a_name_it_was_given_before() {
    let mut h = Harness::with_modules();
    run(
        &mut h,
        "const r = createRealm({ name: 'a' });
         r.provide('host:n', { v: 1 });
         r.evaluate(\"import { v } from 'host:n'; globalThis.__first = v;\").then(
           () => { globalThis.__settled = true; }, () => { globalThis.__settled = true; });
         return 'started';",
    );
    settle(&mut h);
    assert_eq!(run(&mut h, "return String(globalThis.__first);"), "1");

    run(
        &mut h,
        "globalThis.__settled = undefined;
         globalThis.__r2 = createRealm({ name: 'b' });
         globalThis.__r2.provide('host:n', { v: 2 });
         globalThis.__r2.evaluate(\"import { v } from 'host:n'; globalThis.__second = v;\").then(
           () => { globalThis.__settled = true; }, () => { globalThis.__settled = true; });
         return 'started';",
    );
    settle(&mut h);
    assert_eq!(run(&mut h, "return String(globalThis.__second);"), "2");
}

#[test]
fn provide_rejects_a_name_that_is_not_a_module() {
    let mut h = Harness::with_modules();
    let out = run(
        &mut h,
        "const r = createRealm({ name: 'a' });
         try { r.provide('', {}); } catch (e) { return e.message; }
         return 'no throw';",
    );
    assert!(out.contains("needs a name"), "{out}");
}

// ---- the linker -------------------------------------------------------------------------------
//
// Without one, an import is the loader's to resolve: a path on the disk, a builtin, a provided name.
// With one, the source's imports are read as text, the caller is asked what each specifier means,
// and the answer is recorded before the engine links anything -- the engine's own linker is
// synchronous, so it is the only order in which an async answer can exist.

#[test]
fn a_linker_decides_what_an_import_means() {
    let mut h = Harness::with_modules();
    realm(&mut h);
    let body = r#"globalThis.__r.evaluate(
        'import a from "./a.ts"; import { tag } from "host:x"; export default a + tag;',
        {
          identifier: "./main.ts",
          linker: function (specifier, from) {
            globalThis.__asked = (globalThis.__asked || []).concat([specifier + " from " + from]);
            if (specifier === "./a.ts")
              return globalThis.__r.source('import { one } from "host:y"; export default 40 + one;', "./a.ts");
            if (specifier === "host:x") return globalThis.__r.values({ tag: 2 });
            if (specifier === "host:y") return globalThis.__r.values({ one: 0 });
            return undefined;
          },
        },
      )"#;
    assert_eq!(settled(&mut h, body), "value:42");
    // Depth first, in the order the specifiers are written, and the second argument is the
    // identifier of the module that wrote it -- not the specifier.
    assert_eq!(
        run(&mut h, "return globalThis.__asked.join(', ');"),
        "./a.ts from ./main.ts, host:y from ./a.ts, host:x from ./main.ts"
    );
}

#[test]
fn a_linker_may_answer_with_a_module_that_imports_back() {
    let mut h = Harness::with_modules();
    realm(&mut h);
    // A cycle terminates because a module is its identifier: the walk comes back to a name it has
    // already started rather than compiling the same path a second time.
    let body = r#"globalThis.__r.evaluate(
        'import b from "./b.ts"; export default b;',
        {
          identifier: "./a.ts",
          linker: function (specifier) {
            if (specifier === "./b.ts")
              return globalThis.__r.source('import "./a.ts"; export default 7;', "./b.ts");
            if (specifier === "./a.ts")
              return globalThis.__r.source('export default 1;', "./a.ts");
            return undefined;
          },
        },
      )"#;
    assert_eq!(settled(&mut h, body), "value:7");
}

#[test]
fn a_linker_that_answers_nothing_leaves_the_name_to_the_loader() {
    let mut h = Harness::with_modules();
    run(
        &mut h,
        "globalThis.__r = createRealm({ name: 'agent' });
         globalThis.__r.provide('host:kept', { v: 5 });
         return 'ok';",
    );
    let body = r#"globalThis.__r.evaluate(
        'import { v } from "host:kept"; export default v + 1;',
        { identifier: "main.js", linker: function () { return undefined; } },
      )"#;
    assert_eq!(settled(&mut h, body), "value:6");
}

#[test]
fn a_specifier_inside_a_comment_or_a_string_is_not_an_import() {
    let mut h = Harness::with_modules();
    realm(&mut h);
    // The scan is a token stream, not a regular expression, so what is quoted or commented out is
    // not a specifier. A linker that is asked about one would be asked about text that never
    // reaches the loader.
    let source =
        "// import 'from:comment';\nconst s = \"import x from 'from:string'\";\nexport default 3;";
    let body = format!(
        r#"globalThis.__r.evaluate({source:?}, {{ identifier: "main.js", linker: function (specifier) {{ globalThis.__asked = (globalThis.__asked || []).concat([specifier]); return undefined; }} }})"#
    );
    assert_eq!(settled(&mut h, &body), "value:3");
    assert_eq!(
        run(&mut h, "return String(globalThis.__asked);"),
        "undefined"
    );
}

#[test]
fn parses_answers_whether_a_source_is_a_module() {
    let mut h = Harness::with_modules();
    realm(&mut h);
    // A question, not an evaluation: nothing runs, so an expression that would loop forever is
    // still parseable, and asking twice costs nothing.
    assert_eq!(
        run(
            &mut h,
            "return String(globalThis.__r.parses('export default 1;'));"
        ),
        "true"
    );
    assert_eq!(
        run(
            &mut h,
            "return String(globalThis.__r.parses('export default ;'));"
        ),
        "false"
    );
    assert_eq!(
        run(
            &mut h,
            "return String(globalThis.__r.parses('while (true) {}'));"
        ),
        "true"
    );
    // The identifier picks the language, as it does everywhere else: a type annotation is a
    // syntax error in JavaScript and not in TypeScript.
    assert_eq!(
        run(
            &mut h,
            r#"return String(globalThis.__r.parses('const n: number = 1; export default n;', { identifier: 'a.ts' }));"#
        ),
        "true"
    );
    assert_eq!(
        run(
            &mut h,
            r#"return String(globalThis.__r.parses('const n: number = 1; export default n;', { identifier: 'a.js' }));"#
        ),
        "false"
    );
}

#[test]
fn parses_registers_nothing() {
    let mut h = Harness::with_modules();
    realm(&mut h);
    // A probe that left a module in the table would be a module the next import of the same
    // identifier answers with; asking the same question twice must not be two modules.
    let before = h.driver().host.modules.len();
    run(
        &mut h,
        "globalThis.__r.parses('export default 1;'); return 'ok';",
    );
    run(
        &mut h,
        "globalThis.__r.parses('export default 1;'); return 'ok';",
    );
    assert_eq!(h.driver().host.modules.len(), before);
}

// ---- isolation --------------------------------------------------------------------------------
//
// Every realm of a driver shares the driver's module table, so what one realm provides or compiles
// has to be filed where no other realm can reach it.

#[test]
fn two_realms_providing_one_name_each_import_their_own() {
    let mut h = Harness::with_modules();
    run(
        &mut h,
        "globalThis.__a = createRealm({ name: 'a' });
         globalThis.__b = createRealm({ name: 'b' });
         globalThis.__a.provide('host:who', { default: 'A' });
         globalThis.__b.provide('host:who', { default: 'B' });
         return 'ok';",
    );
    // Both in flight at once, the first one awaiting so the second finishes inside it.
    let body = "Promise.all([
         globalThis.__a.evaluate(\"import who from 'host:who'; await null; export default who;\"),
         globalThis.__b.evaluate(\"import who from 'host:who'; export default who;\"),
       ]).then(function (both) { return { value: both.map(function (r) { return r.value; }) }; })";
    assert_eq!(settled(&mut h, body), r#"value:["A","B"]"#);
    // And one after the other, the first realm again after the second provided.
    assert_eq!(
        settled(
            &mut h,
            "globalThis.__a.evaluate(\"import who from 'host:who'; export default who;\")"
        ),
        r#"value:"A""#
    );
}

#[test]
fn a_linker_naming_a_provided_module_gets_its_own_realms() {
    let mut h = Harness::with_modules();
    run(
        &mut h,
        "globalThis.__a = createRealm({ name: 'a' });
         globalThis.__b = createRealm({ name: 'b' });
         globalThis.__a.provide('host:who', { default: 'A' });
         globalThis.__b.provide('host:who', { default: 'B' });
         return 'ok';",
    );
    let body = r#"globalThis.__a.evaluate(
        'import who from "x"; export default who;',
        { identifier: "main.js", linker: function () { return globalThis.__a.named("host:who"); } },
      )"#;
    assert_eq!(settled(&mut h, body), r#"value:"A""#);
}

#[test]
fn a_realm_does_not_see_a_name_only_another_realm_provided() {
    let mut h = Harness::with_modules();
    run(
        &mut h,
        "globalThis.__a = createRealm({ name: 'a' });
         globalThis.__b = createRealm({ name: 'b' });
         globalThis.__a.provide('host:only-a', { default: 1 });
         return 'ok';",
    );
    let out = settled(
        &mut h,
        "globalThis.__b.evaluate(\"import v from 'host:only-a'; export default v;\")",
    );
    assert!(out.starts_with("error:"), "{out}");
}

#[test]
fn one_identifier_in_two_realms_is_two_modules() {
    let mut h = Harness::with_modules();
    run(
        &mut h,
        "globalThis.__a = createRealm({ name: 'a' });
         globalThis.__b = createRealm({ name: 'b' });
         return 'ok';",
    );
    let body = "Promise.all([
         globalThis.__a.evaluate(\"await null; export default 'a';\", { identifier: 'same.js' }),
         globalThis.__b.evaluate(\"export default 'b';\", { identifier: 'same.js' }),
         globalThis.__a.evaluate(\"export default 'a2';\", { identifier: 'same.js' }),
       ]).then(function (all) { return { value: all.map(function (r) { return r.value; }) }; })";
    assert_eq!(settled(&mut h, body), r#"value:["a","b","a2"]"#);
}

#[test]
fn kill_releases_what_the_table_held_for_the_realm() {
    let mut h = Harness::with_modules();
    run(
        &mut h,
        "globalThis.__a = createRealm({ name: 'a' });
         globalThis.__b = createRealm({ name: 'b' });
         globalThis.__a.provide('host:x', { default: 1 });
         globalThis.__b.provide('host:x', { default: 2 });
         return 'ok';",
    );
    assert_eq!(
        settled(
            &mut h,
            "globalThis.__a.evaluate(\"import x from 'host:x'; export default x;\")"
        ),
        "value:1"
    );
    let modules = h.driver().host.modules.clone();
    assert!(modules.owned_by(0) > 0);
    run(&mut h, "globalThis.__a.kill(); return 'ok';");
    assert_eq!(
        modules.owned_by(0),
        0,
        "realm a's modules were kept after kill"
    );
    // The other realm keeps its own.
    assert_eq!(
        settled(
            &mut h,
            "globalThis.__b.evaluate(\"import x from 'host:x'; export default x;\")"
        ),
        "value:2"
    );
}

#[test]
fn one_evaluation_settling_leaves_the_other_realms_watched() {
    let mut h = Harness::with_modules();
    run(
        &mut h,
        "globalThis.__a = createRealm({ name: 'a' });
         globalThis.__b = createRealm({ name: 'b' });
         globalThis.__slow = globalThis.__b.evaluate('await new Promise(function () {});');
         return 'ok';",
    );
    assert_eq!(
        settled(&mut h, "globalThis.__a.evaluate('export default 1;')"),
        "value:1"
    );
    // b is still in flight: a's evaluation finishing must not have stopped watching it.
    assert_eq!(h.driver().host.realms.watching(), vec![1]);
}

// ---- async linkers and host bindings, through the loop ------------------------------------------
//
// `settle` above turns the queue a bounded number of times and does not wait for a timer. An async
// linker or host binding that sleeps needs the whole loop: timers, then the jobs they release.

/// Start `promise`, run the driver until nothing is left, and render what it answered -- with how
/// long that took, so a test can say it finished promptly rather than eventually.
fn settled_through_the_loop(h: &mut Harness, promise: &str) -> (String, Duration) {
    h.eval("globalThis.__settled = undefined;").unwrap();
    h.eval(&format!(
        "{promise}.then(
           function (r) {{ globalThis.__settled = 'value:' + JSON.stringify(r); }},
           function (e) {{ globalThis.__settled = 'error:' + e.message; }});
         undefined"
    ))
    .unwrap_or_else(|error| panic!("{promise}: {error}"));
    let started = std::time::Instant::now();
    h.driver()
        .run_until_idle_blocking()
        .unwrap_or_else(|error| panic!("loop: {error}"));
    (
        run(h, "return String(globalThis.__settled);"),
        started.elapsed(),
    )
}

const ASYNC_CASE: &str = r#"
  globalThis.__case = async function (n) {
    const r = globalThis.__r;
    const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));
    const get = async () => { await sleep(1); return n; };
    const e = await r.evaluate(
      'import { x } from "dep"; import { get } from "host"; export default x + await get();',
      {
        identifier: "main.js",
        linker: async (specifier) => {
          await sleep(1);
          return specifier === "dep" ? r.source("export const x = 1;", "dep.js") : r.values({ get });
        },
      },
    );
    return e.value;
  };
  return "ok";
"#;

#[test]
fn an_async_linker_and_an_async_host_binding_settle_through_the_loop() {
    let mut h = Harness::with_modules();
    realm(&mut h);
    run(&mut h, ASYNC_CASE);
    let (answer, took) = settled_through_the_loop(&mut h, "globalThis.__case(41)");
    assert_eq!(answer, "value:42");
    assert!(took < Duration::from_secs(1), "took {took:?}");
}

#[test]
fn fifty_async_evaluations_in_a_row_settle() {
    let mut h = Harness::with_modules();
    realm(&mut h);
    run(&mut h, ASYNC_CASE);
    let (answer, took) = settled_through_the_loop(
        &mut h,
        "(async () => { let sum = 0; for (let n = 0; n < 50; n++) sum += await globalThis.__case(n); return sum; })()",
    );
    // 50 * 1 + (0 + 1 + ... + 49)
    assert_eq!(answer, "value:1275");
    assert!(took < Duration::from_secs(10), "took {took:?}");
}

/// The kill switch has to stop the loop by itself.
///
/// `kill_stops_a_running_loop` turns the driver under a 400ms deadline, which interrupts on its own
/// and so passes whether or not the switch works. Here the switch fires well before the deadline,
/// and the test fails if the switch is not the one the engine's interrupt reads.
#[test]
fn the_kill_switch_alone_stops_a_running_loop() {
    let mut h = Harness::with_modules();
    realm(&mut h);
    h.eval("globalThis.__r.evaluate('while (true) {}').catch(function () {}); undefined")
        .unwrap();
    let switch = h.driver().host.realms.switch(0).expect("realm 0");
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        switch.kill();
    });
    // A deadline only as a backstop, so a broken switch fails the test instead of hanging it: the
    // switch fires at 100ms, the deadline at 3s, and the time taken says which one stopped it.
    let started = std::time::Instant::now();
    let mut stopped = false;
    for _ in 0..50 {
        if h.driver()
            .timed(Duration::from_secs(3), |d| d.slice())
            .is_err()
        {
            stopped = true;
            break;
        }
    }
    assert!(stopped, "the loop was never interrupted");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the deadline stopped it, not the switch: took {:?}",
        started.elapsed()
    );
    assert_eq!(run(&mut h, "return String(globalThis.__r.killed);"), "true");
}

// The v128 regression modules: V128_EDGE, V128_CYCLE, V128_STALE_SLOT.
include!("v128/modules.rs");

#[test]
fn wasm_with_vector_locals_runs_inside_a_realm() {
    // ripgrep's wasm32-wasip1 +simd128 build failed in a realm with "missing float-width tracking
    // for machine reg"; these are the engine bugs behind it, reduced, run through the realm's own
    // WebAssembly.
    let mut h = Harness::with_modules();
    realm(&mut h);
    let source = format!(
        "function run(bytes, ...args) {{
           return new WebAssembly.Instance(new WebAssembly.Module(new Uint8Array(bytes))).exports.f(...args);
         }}
         export default [
           run({V128_EDGE}, 0), run({V128_EDGE}, 1),
           run({V128_CYCLE}, 0, 0),
           run({V128_STALE_SLOT}, 256, 4096, 20, 90),
         ];"
    )
    .replace('\n', " ");
    assert_eq!(
        settled(&mut h, &format!("globalThis.__r.evaluate('{source}')")),
        "value:[7,0,0,0]"
    );
}

#[test]
fn parses_accepts_top_level_await_in_js() {
    let mut h = Harness::with_modules();
    realm(&mut h);
    assert_eq!(
        run(
            &mut h,
            "return String(globalThis.__r.parses('export default (await Promise.resolve(1));', { identifier: 'eval.js' }));"
        ),
        "true"
    );
}

#[test]
fn dynamic_import_linker_error_is_caught_inside_try_catch() {
    let mut h = Harness::with_modules();
    realm(&mut h);
    assert_eq!(
        settled(
            &mut h,
            r#"globalThis.__r.evaluate(
                'let msg = ""; try { await import("mcp:needs-login"); } catch (e) { msg = e.message; } export default msg;',
                {
                    identifier: 'app.ts',
                    linker(spec) {
                        if (spec === 'mcp:needs-login') throw new Error('sign-in required');
                    },
                }
            )"#,
        ),
        r#"value:"sign-in required""#
    );
}

#[test]
fn timeout_ms_interrupts_synchronous_spin() {
    let dir = common::tree(&[(
        "timeout.test.ts",
        r#"
        import { expect, it } from 'xmas:test';
        import { createRealm } from 'xmas:realm';

        it('interrupts a synchronous spin and leaves the realm usable', async () => {
          const r = createRealm({ name: 'spin' });
          const err = await r.evaluate('while (true) {}', { timeoutMs: 100 }).catch((e: Error) => e);
          expect((err as Error).message).toMatch(/timed out/i);
          expect(r.killed).toBe(false);
          const ok = await r.evaluate('export default 1 + 2;');
          expect(ok.value).toBe(3);
        });
        "#,
    )]);
    let r = libxmasrt::testrun::run_file(
        &dir.join("timeout.test.ts"),
        &libxmasrt::testrun::Options::default(),
        libxmasrt::host::Host::capture(),
    );
    assert_eq!((r.pass, r.fail), (1, 0), "{:?}", r.error);
}

#[test]
fn turn_timeout_ms_interrupts_post_await_spin_and_keeps_realm_alive() {
    let dir = common::tree(&[(
        "turn_timeout_basic.test.ts",
        r#"
        import { expect, it } from 'xmas:test';
        import { createRealm } from 'xmas:realm';

        it('interrupts post-await spin and initial sync spin while keeping realm and loop healthy', async () => {
          const r = createRealm({ name: 'turn-spin' });

          const startPost = Date.now();
          const postErr = await r
            .evaluate('await Promise.resolve(); while (true) {}', { turnTimeoutMs: 100 })
            .catch((e: Error) => e);
          const postElapsed = Date.now() - startPost;
          expect(postErr).toBeInstanceOf(Error);
          expect((postErr as Error).message).toMatch(/timed out/i);
          expect((postErr as Error).message).toContain('100ms');
          expect(postElapsed).toBeLessThan(2000);
          expect(r.killed).toBe(false);

          const syncErr = await r
            .evaluate('while (true) {}', { turnTimeoutMs: 100 })
            .catch((e: Error) => e);
          expect(syncErr).toBeInstanceOf(Error);
          expect((syncErr as Error).message).toMatch(/timed out/i);
          expect(r.killed).toBe(false);

          const ok = await r.evaluate('export default 1 + 2;');
          expect(ok.value).toBe(3);

          const timerFired = await new Promise<boolean>((resolve) => {
            setTimeout(() => resolve(true), 20);
          });
          expect(timerFired).toBe(true);
        });
        "#,
    )]);
    let r = libxmasrt::testrun::run_file(
        &dir.join("turn_timeout_basic.test.ts"),
        &libxmasrt::testrun::Options::default(),
        libxmasrt::host::Host::capture(),
    );
    assert_eq!((r.pass, r.fail), (1, 0), "{:?}", r.error);
}

#[test]
fn turn_timeout_ms_does_not_count_await_wait_time() {
    let dir = common::tree(&[(
        "turn_timeout_await.test.ts",
        r#"
        import { expect, it } from 'xmas:test';
        import { createRealm } from 'xmas:realm';

        it('excludes await wait time from turnTimeoutMs', async () => {
          const r = createRealm({ name: 'await-ok' });
          r.provide('host:wait', {
            wait: (ms: number) => new Promise((resolve) => setTimeout(resolve, ms)),
          });
          const result = await r.evaluate(
            `import { wait } from 'host:wait';
             await wait(250);
             let sum = 0;
             for (let i = 0; i < 1000; i++) sum += i;
             export default sum;`,
            { turnTimeoutMs: 100 },
          );
          expect(result.value).toBe(499500);
          expect(r.killed).toBe(false);
        });
        "#,
    )]);
    let r = libxmasrt::testrun::run_file(
        &dir.join("turn_timeout_await.test.ts"),
        &libxmasrt::testrun::Options::default(),
        libxmasrt::host::Host::capture(),
    );
    assert_eq!((r.pass, r.fail), (1, 0), "{:?}", r.error);
}

#[test]
fn turn_timeout_ms_covers_ast_blind_spots() {
    let dir = common::tree(&[(
        "turn_timeout_blind_spots.test.ts",
        r#"
        import { expect, it } from 'xmas:test';
        import { createRealm } from 'xmas:realm';

        it('interrupts try/catch/finally spin after await', async () => {
          const r = createRealm({ name: 'try-catch' });
          (globalThis as any).__finallyRan = false;
          const err = await r
            .evaluate(
              'await Promise.resolve(); try { while (true) {} } catch {} finally { globalThis.__finallyRan = true; }',
              { turnTimeoutMs: 100 },
            )
            .catch((e: Error) => e);
          expect((err as Error).message).toMatch(/timed out/i);
          expect((globalThis as any).__finallyRan).toBe(false);
          expect(r.killed).toBe(false);
        });

        it('interrupts for-await loop body spin', async () => {
          const r = createRealm({ name: 'for-await' });
          const err = await r
            .evaluate(
              'async function* g() { yield 1; yield 2; } for await (const _ of g()) { while (true) {} }',
              { turnTimeoutMs: 100 },
            )
            .catch((e: Error) => e);
          expect((err as Error).message).toMatch(/timed out/i);
          expect(r.killed).toBe(false);
        });

        it('interrupts imported module functions spinning after await', async () => {
          const r = createRealm({ name: 'imported' });
          const linker = (spec: string) => {
            if (spec === './helper.js') {
              return r.source(
                'export function spin() { while (true) {} } export async function spinAsync() { await Promise.resolve(); while (true) {} }',
                './helper.js',
              );
            }
            return undefined;
          };

          const syncErr = await r
            .evaluate(
              'import { spin } from "./helper.js"; await Promise.resolve(); spin();',
              { identifier: './entry.js', linker, turnTimeoutMs: 100 },
            )
            .catch((e: Error) => e);
          expect((syncErr as Error).message).toMatch(/timed out/i);
          expect(r.killed).toBe(false);

          const asyncErr = await r
            .evaluate(
              'import { spinAsync } from "./helper.js"; await spinAsync();',
              { identifier: './entry2.js', linker, turnTimeoutMs: 100 },
            )
            .catch((e: Error) => e);
          expect((asyncErr as Error).message).toMatch(/timed out/i);
          expect(r.killed).toBe(false);
        });

        it('interrupts catastrophic regexp backtracking after await (Latin-1 and UTF-16)', async () => {
          const r = createRealm({ name: 'redos' });

          const latin1Err = await r
            .evaluate(
              'await Promise.resolve(); /^(a+)+$/.test("a".repeat(30) + "!");',
              { turnTimeoutMs: 100 },
            )
            .catch((e: Error) => e);
          expect((latin1Err as Error).message).toMatch(/timed out/i);
          expect(r.killed).toBe(false);

          const utf16Err = await r
            .evaluate(
              'await Promise.resolve(); /^(\\u3042+)+$/.test("\\u3042".repeat(30) + "!");',
              { turnTimeoutMs: 100 },
            )
            .catch((e: Error) => e);
          expect((utf16Err as Error).message).toMatch(/timed out/i);
          expect(r.killed).toBe(false);
        });
        "#,
    )]);
    let r = libxmasrt::testrun::run_file(
        &dir.join("turn_timeout_blind_spots.test.ts"),
        &libxmasrt::testrun::Options::default(),
        libxmasrt::host::Host::capture(),
    );
    assert_eq!((r.pass, r.fail), (4, 0), "{:?}", r.error);
}

#[test]
fn concurrent_realms_and_host_callbacks_survive_realm_timeouts() {
    let dir = common::tree(&[(
        "turn_timeout_concurrent.test.ts",
        r#"
        import { expect, it } from 'xmas:test';
        import { createRealm } from 'xmas:realm';
        import * as fs from 'node:fs/promises';
        import * as os from 'node:os';
        import * as path from 'node:path';

        const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

        it('attributes turnTimeoutMs only to the spinning realm', async () => {
          const a = createRealm({ name: 'a' });
          const b = createRealm({ name: 'b' });
          a.provide('host:wait', { wait });

          const [resA, resB] = await Promise.allSettled([
            a.evaluate(
              'import { wait } from "host:wait"; await wait(300); export default "A-ok";',
              { identifier: 'a.js', turnTimeoutMs: 100 },
            ),
            b.evaluate(
              'await Promise.resolve(); while (true) {}',
              { identifier: 'b.js', turnTimeoutMs: 100 },
            ),
          ]);

          expect(resA.status).toBe('fulfilled');
          if (resA.status === 'fulfilled') {
            expect(resA.value.value).toBe('A-ok');
          }
          expect(resB.status).toBe('rejected');
          if (resB.status === 'rejected') {
            expect((resB.reason as Error).message).toMatch(/timed out/i);
          }
          expect(a.killed).toBe(false);
          expect(b.killed).toBe(false);
        });

        it('attributes turnTimeoutMs only to the spinning evaluation within the same realm', async () => {
          const r = createRealm({ name: 'same' });
          r.provide('host:wait', { wait });

          const [resOk, resSpin] = await Promise.allSettled([
            r.evaluate(
              'import { wait } from "host:wait"; await wait(300); export default "ok";',
              { identifier: 'ok.js', turnTimeoutMs: 100 },
            ),
            r.evaluate(
              'await Promise.resolve(); while (true) {}',
              { identifier: 'spin.js', turnTimeoutMs: 100 },
            ),
          ]);

          expect(resOk.status).toBe('fulfilled');
          if (resOk.status === 'fulfilled') {
            expect(resOk.value.value).toBe('ok');
          }
          expect(resSpin.status).toBe('rejected');
          if (resSpin.status === 'rejected') {
            expect((resSpin.reason as Error).message).toMatch(/timed out/i);
          }
          expect(r.killed).toBe(false);
        });

        it('does not interrupt host timers or IO callbacks when realms expire', async () => {
          const rWallAwait = createRealm({ name: 'wall-await' });
          const rWallSpin = createRealm({ name: 'wall-spin' });
          const rTurnSpin = createRealm({ name: 'turn-spin' });
          rWallAwait.provide('host:wait', { wait });

          let intervalTicks = 0;
          const interval = setInterval(() => {
            intervalTicks += 1;
          }, 25);
          let timeoutFired = false;
          const timerPromise = new Promise<void>((resolve) => {
            setTimeout(() => {
              timeoutFired = true;
              resolve();
            }, 220);
          });

          const tmpPath = path.join(os.tmpdir(), 'xmas-realm-concurrent-' + Date.now() + '.txt');
          const ioPromise = (async () => {
            await wait(120);
            await fs.writeFile(tmpPath, 'io-ok');
            const content = await fs.readFile(tmpPath, 'utf8');
            await fs.unlink(tmpPath);
            return content;
          })();

          const [wallAwaitRes, wallSpinRes, turnSpinRes, ioResult] = await Promise.allSettled([
            rWallAwait.evaluate('import { wait } from "host:wait"; await wait(500);', { timeoutMs: 80 }),
            rWallSpin.evaluate('await Promise.resolve(); while (true) {}', { timeoutMs: 80 }),
            rTurnSpin.evaluate('await Promise.resolve(); while (true) {}', { turnTimeoutMs: 80 }),
            ioPromise,
            timerPromise,
          ]);

          clearInterval(interval);

          expect(wallAwaitRes.status).toBe('rejected');
          expect(wallSpinRes.status).toBe('rejected');
          expect(turnSpinRes.status).toBe('rejected');
          expect(ioResult.status).toBe('fulfilled');
          if (ioResult.status === 'fulfilled') {
            expect(ioResult.value).toBe('io-ok');
          }
          expect(timeoutFired).toBe(true);
          expect(intervalTicks).toBeGreaterThanOrEqual(2);
          expect(rWallAwait.killed).toBe(false);
          expect(rWallSpin.killed).toBe(false);
          expect(rTurnSpin.killed).toBe(false);
        });
        "#,
    )]);
    let r = libxmasrt::testrun::run_file(
        &dir.join("turn_timeout_concurrent.test.ts"),
        &libxmasrt::testrun::Options::default(),
        libxmasrt::host::Host::capture(),
    );
    assert_eq!((r.pass, r.fail), (3, 0), "{:?}", r.error);
}

#[test]
fn combined_timeout_ms_and_turn_timeout_ms_and_backcompat() {
    let dir = common::tree(&[(
        "turn_timeout_combined.test.ts",
        r#"
        import { expect, it } from 'xmas:test';
        import { createRealm } from 'xmas:realm';

        const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

        it('enforces turnTimeoutMs and timeoutMs independently', async () => {
          const r = createRealm({ name: 'combined' });
          r.provide('host:wait', { wait });

          const turnErr = await r
            .evaluate(
              'import { wait } from "host:wait"; await wait(150); while (true) {}',
              { timeoutMs: 500, turnTimeoutMs: 100 },
            )
            .catch((e: Error) => e);
          expect((turnErr as Error).message).toContain('100ms');

          const wallErr = await r
            .evaluate(
              'import { wait } from "host:wait"; await wait(80); await wait(80); await wait(80); await wait(80); export default "nope";',
              { timeoutMs: 200, turnTimeoutMs: 100 },
            )
            .catch((e: Error) => e);
          expect((wallErr as Error).message).toContain('200ms');

          const ok = await r.evaluate(
            'import { wait } from "host:wait"; await wait(150); export default 42;',
            { timeoutMs: 500, turnTimeoutMs: 100 },
          );
          expect(ok.value).toBe(42);
        });

        it('ignores non-positive and non-finite turnTimeoutMs values', async () => {
          const r = createRealm({ name: 'disabled' });
          for (const turnTimeoutMs of [0, -5, Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY]) {
            const res = await r.evaluate('export default 7;', { turnTimeoutMs });
            expect(res.value).toBe(7);
          }
        });
        "#,
    )]);
    let r = libxmasrt::testrun::run_file(
        &dir.join("turn_timeout_combined.test.ts"),
        &libxmasrt::testrun::Options::default(),
        libxmasrt::host::Host::capture(),
    );
    assert_eq!((r.pass, r.fail), (2, 0), "{:?}", r.error);
}
