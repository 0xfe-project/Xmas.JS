#![cfg(feature = "wasm")]

//! WebAssembly: the namespace, the three error classes, and compiling bytes.
//!
//! The engine is WNJR; what is under test is the seam. A compiled module has to
//! be a WebAssembly.Module, bad bytes have to throw a CompileError rather than a
//! TypeError, and validate has to answer instead of throwing.

use libxmasrt::testkit::{Harness, text_of};

fn eval(script: &str) -> String {
    let mut h = Harness::with_modules();
    match h.eval(script) {
        Ok(value) => text_of(&value).unwrap_or_default(),
        Err(error) => panic!("{script}\n{error}"),
    }
}

fn throws(script: &str) -> (String, String) {
    let mut h = Harness::with_modules();
    let error = h.eval_err(script);
    (error.name, error.message)
}

/// The eight bytes of an empty module: the magic, the version, no section.
const EMPTY: &str = "[0x00,0x61,0x73,0x6d,0x01,0x00,0x00,0x00]";

/// `(module (func (export "add") (param i32 i32) (result i32) local.get 0 local.get 1 i32.add))`,
/// which the tests need as a module that exports something callable.
/// One page of memory exported as \`mem\`, with \`store(addr, val)\` and \`load()\`.
const MEMORY: &str = "[0x00,0x61,0x73,0x6d,0x01,0x00,0x00,0x00,0x01,0x0a,0x02,0x60,0x02,0x7f,0x7f,0x00,0x60,0x00,0x01,0x7f,0x03,0x03,0x02,0x00,0x01,0x05,0x04,0x01,0x01,0x01,0x04,0x07,0x16,0x03,0x03,0x6d,0x65,0x6d,0x02,0x00,0x05,0x73,0x74,0x6f,0x72,0x65,0x00,0x00,0x04,0x6c,0x6f,0x61,0x64,0x00,0x01,0x0a,0x13,0x02,0x09,0x00,0x20,0x00,0x20,0x01,0x36,0x02,0x00,0x0b,0x07,0x00,0x41,0x00,0x28,0x02,0x00,0x0b]";

/// `(module (import "env" "f" (func (param i32) (result i32))) (func (export "call") ...))`;
const IMPORTED: &str = "[0x00,0x61,0x73,0x6d,0x01,0x00,0x00,0x00,0x01,0x06,0x01,0x60,0x01,0x7f,0x01,0x7f,0x02,0x09,0x01,0x03,0x65,0x6e,0x76,0x01,0x66,0x00,0x00,0x03,0x02,0x01,0x00,0x07,0x08,0x01,0x04,0x63,0x61,0x6c,0x6c,0x00,0x01,0x0a,0x08,0x01,0x06,0x00,0x20,0x00,0x10,0x00,0x0b]";

const ADD: &str = "[0x00,0x61,0x73,0x6d,0x01,0x00,0x00,0x00,0x01,0x07,0x01,0x60,0x02,0x7f,0x7f,0x01,0x7f,0x03,0x02,0x01,0x00,0x07,0x07,0x01,0x03,0x61,0x64,0x64,0x00,0x00,0x0a,0x09,0x01,0x07,0x00,0x20,0x00,0x20,0x01,0x6a,0x0b]";

// The v128 regression modules: V128_EDGE, V128_CYCLE, V128_STALE_SLOT.
include!("v128/modules.rs");

#[test]
fn webassembly_is_a_global_with_the_standard_shape() {
    let answer = eval(
        r#"JSON.stringify([
            typeof WebAssembly,
            typeof WebAssembly.validate,
            typeof WebAssembly.compile,
            typeof WebAssembly.compileStreaming,
            typeof WebAssembly.Module,
            Object.prototype.toString.call(WebAssembly),
            Object.prototype.toString.call(new WebAssembly.Module(new Uint8Array([0,97,115,109,1,0,0,0]))),
        ])"#,
    );
    assert_eq!(
        answer,
        r#"["object","function","function","function","function","[object WebAssembly]","[object WebAssembly.Module]"]"#
    );
}

#[test]
fn the_three_error_classes_are_error_subclasses() {
    let answer = eval(
        r#"JSON.stringify([
            [WebAssembly.CompileError, WebAssembly.LinkError, WebAssembly.RuntimeError]
              .every((C) => C.prototype instanceof Error),
            [WebAssembly.CompileError, WebAssembly.LinkError, WebAssembly.RuntimeError]
              .map((C) => new C('x').name),
            new WebAssembly.LinkError('gone').message,
        ])"#,
    );
    assert_eq!(
        answer,
        r#"[true,["CompileError","LinkError","RuntimeError"],"gone"]"#
    );
}

#[test]
fn validate_says_yes_to_an_empty_module() {
    assert_eq!(
        eval(&format!(
            "String(WebAssembly.validate(new Uint8Array({EMPTY})))"
        )),
        "true"
    );
}

#[test]
fn validate_says_no_rather_than_throwing() {
    // The magic is wrong, which is a compile error, not a TypeError.
    assert_eq!(
        eval("String(WebAssembly.validate(new Uint8Array([1,2,3,4,5,6,7,8])))"),
        "false"
    );
    // A truncated header.
    assert_eq!(
        eval("String(WebAssembly.validate(new Uint8Array([0,97,115])))"),
        "false"
    );
}

#[test]
fn validate_rejects_what_is_not_bytes() {
    let (name, _) = throws("WebAssembly.validate('not bytes')");
    assert_eq!(name, "TypeError");
}

#[test]
fn a_module_compiles_and_reports_its_class() {
    let answer = eval(&format!(
        "(function () {{
            var m = new WebAssembly.Module(new Uint8Array({EMPTY}));
            return JSON.stringify([m instanceof WebAssembly.Module, m[Symbol.toStringTag]]);
        }})()"
    ));
    assert_eq!(answer, r#"[true,"WebAssembly.Module"]"#);
}

#[test]
fn bad_bytes_throw_a_compile_error() {
    let (name, message) = throws("new WebAssembly.Module(new Uint8Array([1,2,3,4,5,6,7,8]))");
    assert_eq!(name, "CompileError");
    assert!(
        !message.is_empty(),
        "CompileError carries the engine's reason"
    );
}

/// Settles `expression` (a promise) and returns what it resolved or rejected
/// with, as a string. The harness has no async loop, so the job is drained by
/// handing control back to the driver until the answer is there.
fn settled(expression: &str) -> String {
    let mut h = Harness::with_modules();
    h.eval(&format!(
        "globalThis.__settled = 'pending';
         {expression}.then(
            (value) => {{ globalThis.__settled = 'resolved:' + String(value); }},
            (error) => {{ globalThis.__settled = 'rejected:' + error.name; }}
         );"
    ))
    .unwrap_or_else(|error| panic!("{expression}\n{error}"));
    // The harness has no event loop: run the promise jobs by hand.
    for _ in 0..16 {
        let waiting = h.driver().runtime().is_job_pending().unwrap_or(false);
        if waiting {
            h.driver().runtime().run_pending_job().unwrap();
        }
        let seen = h.expect_text("__settled");
        if seen != "pending" {
            return seen;
        }
        if !waiting {
            break;
        }
    }
    panic!("{expression} never settled");
}

#[test]
fn compile_resolves_with_a_module_and_rejects_with_a_compile_error() {
    let resolved = settled(&format!(
        "WebAssembly.compile(new Uint8Array({EMPTY})).then((m) => m instanceof WebAssembly.Module)"
    ));
    assert_eq!(resolved, "resolved:true");

    let rejected = settled("WebAssembly.compile(new Uint8Array([1,2,3,4,5,6,7,8]))");
    assert_eq!(rejected, "rejected:CompileError");
}

#[test]
fn compile_streaming_checks_the_content_type() {
    let wrong = settled(
        r#"WebAssembly.compileStreaming(new Response('x', { headers: { 'content-type': 'text/plain' } }))"#,
    );
    assert_eq!(
        wrong, "rejected:TypeError",
        "a wrong MIME type is a TypeError, per spec"
    );
}

#[test]
fn an_instance_has_the_class_and_an_exports_object() {
    let answer = eval(&format!(
        "(function () {{
            var i = new WebAssembly.Instance(new WebAssembly.Module(new Uint8Array({ADD})));
            return JSON.stringify([
                i instanceof WebAssembly.Instance,
                i[Symbol.toStringTag],
                Object.keys(i.exports),
                typeof i.exports.add,
                i.exports.add.name,
            ]);
        }})()"
    ));
    assert_eq!(
        answer,
        r#"[true,"WebAssembly.Instance",["add"],"function","add"]"#
    );
}

#[test]
fn an_exported_function_takes_and_returns_numbers() {
    let answer = eval(&format!(
        "(function () {{
            var i = new WebAssembly.Instance(new WebAssembly.Module(new Uint8Array({ADD})));
            return String(i.exports.add(2, 40));
        }})()"
    ));
    assert_eq!(answer, "42");
}

#[test]
fn instantiate_resolves_with_an_instance() {
    let resolved = settled(&format!(
        "WebAssembly.instantiate(new Uint8Array({ADD})).then((r) => r.instance instanceof WebAssembly.Instance && r.module instanceof WebAssembly.Module)"
    ));
    assert_eq!(resolved, "resolved:true");
}

#[test]
fn instantiating_bad_bytes_rejects_with_a_compile_error() {
    assert_eq!(
        settled("WebAssembly.instantiate(new Uint8Array([1,2,3,4,5,6,7,8]))"),
        "rejected:CompileError"
    );
}

#[test]
fn new_instance_wants_a_module() {
    let (name, _) = throws("new WebAssembly.Instance({})");
    assert_eq!(name, "TypeError");
}

#[test]
fn an_imported_function_is_called_from_wasm() {
    let answer = eval(&format!(
        "(function () {{
            var i = new WebAssembly.Instance(
                new WebAssembly.Module(new Uint8Array({IMPORTED})),
                {{ env: {{ f: (x) => x + 1 }} }},
            );
            return String(i.exports.call(41));
        }})()"
    ));
    assert_eq!(answer, "42");
}

#[test]
fn a_missing_import_is_a_link_error() {
    let (name, message) = throws(&format!(
        "new WebAssembly.Instance(new WebAssembly.Module(new Uint8Array({IMPORTED})), {{}})"
    ));
    assert_eq!(name, "LinkError");
    assert!(
        message.contains("env"),
        "the message names what is missing: {message}"
    );
}

#[test]
fn an_import_that_is_not_a_function_is_a_link_error() {
    let (name, _) = throws(&format!(
        "new WebAssembly.Instance(
            new WebAssembly.Module(new Uint8Array({IMPORTED})),
            {{ env: {{ f: 7 }} }},
        )"
    ));
    assert_eq!(name, "LinkError");
}

#[test]
fn a_module_that_imports_nothing_ignores_the_object() {
    let answer = eval(&format!(
        "(function () {{
            var i = new WebAssembly.Instance(new WebAssembly.Module(new Uint8Array({ADD})), {{ nothing: true }});
            return String(i.exports.add(20, 22));
        }})()"
    ));
    assert_eq!(answer, "42");
}

#[test]
fn a_memory_export_is_one_page_of_bytes() {
    let answer = eval(&format!(
        "(function () {{
            var i = new WebAssembly.Instance(new WebAssembly.Module(new Uint8Array({MEMORY})));
            return JSON.stringify([
                i.exports.mem instanceof WebAssembly.Memory,
                i.exports.mem[Symbol.toStringTag],
                i.exports.mem.buffer.byteLength,
                i.exports.mem.length,
            ]);
        }})()"
    ));
    assert_eq!(answer, r#"[true,"WebAssembly.Memory",65536,1]"#);
}

#[test]
fn writing_through_the_buffer_is_visible_to_wasm_and_back() {
    let answer = eval(&format!(
        "(function () {{
            var i = new WebAssembly.Instance(new WebAssembly.Module(new Uint8Array({MEMORY})));
            var bytes = new Uint8Array(i.exports.mem.buffer);
            bytes[0] = 7;
            var fromWasm = i.exports.load();
            i.exports.store(0, 99);
            return String(fromWasm) + ',' + String(bytes[0]);
        }})()"
    ));
    assert_eq!(answer, "7,99");
}

#[test]
fn growing_detaches_the_old_buffer_and_makes_a_longer_one() {
    let answer = eval(&format!(
        "(function () {{
            var i = new WebAssembly.Instance(new WebAssembly.Module(new Uint8Array({MEMORY})));
            var before = i.exports.mem.buffer;
            var previous = i.exports.mem.grow(2);
            var detached;
            try {{ new Uint8Array(before); detached = false; }}
            catch (e) {{ detached = e instanceof TypeError; }}
            return JSON.stringify([previous, i.exports.mem.length, detached, i.exports.mem.buffer.byteLength]);
        }})()"
    ));
    assert_eq!(answer, r"[1,3,true,196608]");
}

#[test]
fn a_grow_keeps_the_bytes_that_were_written() {
    let answer = eval(&format!(
        "(function () {{
            var i = new WebAssembly.Instance(new WebAssembly.Module(new Uint8Array({MEMORY})));
            i.exports.store(0, 1234);
            i.exports.mem.grow(1);
            return String(i.exports.load());
        }})()"
    ));
    assert_eq!(answer, "1234");
}

/// A table with \`double\` and \`increment\` in it, a mutable i32 global, and a
/// funcref global that names \`double\`.
const REFS: &str = "[0x00,0x61,0x73,0x6d,0x01,0x00,0x00,0x00,0x01,0x06,0x01,0x60,0x01,0x7f,0x01,0x7f,0x03,0x03,0x02,0x00,0x00,0x04,0x04,0x01,0x70,0x00,0x04,0x06,0x0b,0x02,0x7f,0x01,0x41,0x07,0x0b,0x70,0x00,0xd2,0x00,0x0b,0x07,0x0e,0x03,0x01,0x74,0x01,0x00,0x01,0x67,0x03,0x00,0x02,0x67,0x66,0x03,0x01,0x09,0x08,0x01,0x00,0x41,0x00,0x0b,0x02,0x00,0x01,0x0a,0x11,0x02,0x07,0x00,0x20,0x00,0x41,0x02,0x6c,0x0b,0x07,0x00,0x20,0x00,0x41,0x01,0x6a,0x0b]";

#[test]
fn a_table_export_has_a_length_and_callable_elements() {
    let answer = eval(&format!(
        "(function () {{
            var i = new WebAssembly.Instance(new WebAssembly.Module(new Uint8Array({REFS})));
            var t = i.exports.t;
            return JSON.stringify([
                t instanceof WebAssembly.Table,
                t[Symbol.toStringTag],
                t.length,
                typeof t.get(0),
                t.get(0)(21),
                t.get(1)(41),
                t.get(3),
            ]);
        }})()"
    ));
    assert_eq!(
        answer,
        r#"[true,"WebAssembly.Table",4,"function",42,42,null]"#
    );
}

#[test]
fn a_mutable_global_reads_and_writes() {
    let answer = eval(&format!(
        "(function () {{
            var i = new WebAssembly.Instance(new WebAssembly.Module(new Uint8Array({REFS})));
            var g = i.exports.g;
            var before = g.value;
            g.value = 21;
            return JSON.stringify([g instanceof WebAssembly.Global, before, g.value, g.valueOf()]);
        }})()"
    ));
    assert_eq!(answer, r#"[true,7,21,21]"#);
}

#[test]
fn a_funcref_global_reads_back_as_a_function() {
    let answer = eval(&format!(
        "(function () {{
            var i = new WebAssembly.Instance(new WebAssembly.Module(new Uint8Array({REFS})));
            var f = i.exports.gf.value;
            return String(typeof f + ',' + f(4));
        }})()"
    ));
    assert_eq!(answer, "function,8");
}

#[test]
fn compile_streaming_wants_the_wasm_content_type() {
    let rejected = settled(
        "WebAssembly.compileStreaming(new Response(new Uint8Array(0), { headers: { 'content-type': 'text/plain' } }))",
    );
    assert!(rejected.starts_with("rejected:TypeError"), "{rejected}");
}

/// The sources below are written with BYTES standing in for the module, because
/// a format string and a JS body both count braces.
fn script(body: &str, bytes: &str) -> String {
    body.replace("BYTES", bytes)
}

#[test]
fn compile_streaming_reads_a_response() {
    let source = script(
        "(function () {
            var body = new Uint8Array(BYTES);
            return WebAssembly.compileStreaming(
                new Response(body, { headers: { 'content-type': 'application/wasm' } })
            ).then(function (m) { return m instanceof WebAssembly.Module; });
        })()",
        EMPTY,
    );
    assert_eq!(settled(&source), "resolved:true");
}

#[test]
fn instantiate_streaming_gives_back_both_halves() {
    let source = script(
        "(function () {
            var body = new Uint8Array(BYTES);
            return WebAssembly.instantiateStreaming(
                new Response(body, { headers: { 'content-type': 'application/wasm' } })
            ).then(function (r) {
                return (r.module instanceof WebAssembly.Module) &&
                    (r.instance instanceof WebAssembly.Instance);
            });
        })()",
        EMPTY,
    );
    assert_eq!(settled(&source), "resolved:true");
}

#[test]
fn instantiate_of_a_module_alone_gives_the_instance() {
    let source = script(
        "(function () {
            var m = new WebAssembly.Module(new Uint8Array(BYTES));
            return WebAssembly.instantiate(m)
                .then(function (i) { return i instanceof WebAssembly.Instance; });
        })()",
        EMPTY,
    );
    assert_eq!(settled(&source), "resolved:true");
}

#[test]
fn instantiate_of_a_module_with_imports_gives_the_instance() {
    let source = script(
        "(function () {
            var m = new WebAssembly.Module(new Uint8Array(BYTES));
            return WebAssembly.instantiate(m, {})
                .then(function (i) { return i instanceof WebAssembly.Instance && i.exports.add(2, 3) === 5; });
        })()",
        ADD,
    );
    assert_eq!(settled(&source), "resolved:true");
}

/// A module with one immutable i32 global exported as `c`.
const CONST: &str = "[0x00,0x61,0x73,0x6d,0x01,0x00,0x00,0x00,0x06,0x06,0x01,0x7f,0x00,0x41,0x2a,0x0b,0x07,0x05,0x01,0x01,0x63,0x03,0x00]";

#[test]
fn an_immutable_global_refuses_a_write() {
    let source = script(
        "(function () {
            var i = new WebAssembly.Instance(new WebAssembly.Module(new Uint8Array(BYTES)));
            var g = i.exports.c;
            try { g.value = 1; return 'no throw'; } catch (e) { return String(e.name); }
        })()",
        CONST,
    );
    assert_eq!(eval(&source), "TypeError");
}

#[test]
fn a_table_index_out_of_range_is_a_type_error() {
    let source = script(
        "(function () {
            var i = new WebAssembly.Instance(new WebAssembly.Module(new Uint8Array(BYTES)));
            try { return String(i.exports.t.get(99) === undefined); }
            catch (e) { return String(e.name); }
        })()",
        REFS,
    );
    assert_eq!(eval(&source), "RangeError");
}

#[test]
fn memory_grow_takes_pages_and_answers_with_the_old_length() {
    let source = script(
        "(function () {
            var i = new WebAssembly.Instance(new WebAssembly.Module(new Uint8Array(BYTES)));
            var m = i.exports.mem;
            var before = m.grow(2);
            return [before, m.buffer.byteLength, m.grow(0)].join(',');
        })()",
        MEMORY,
    );
    assert_eq!(eval(&source), "1,196608,3");
}

#[test]
fn memory_grow_past_the_limit_answers_minus_one() {
    // Not an exception: the spec has grow answer -1, so a caller that wants the
    // old length and a caller that wants to know it failed read the same value.
    let source = script(
        "(function () {
            var i = new WebAssembly.Instance(new WebAssembly.Module(new Uint8Array(BYTES)));
            return String(i.exports.mem.grow(70000));
        })()",
        MEMORY,
    );
    assert_eq!(eval(&source), "-1");
}

#[test]
fn each_class_names_itself_and_only_itself() {
    let source = script(
        "(function () {
            var m = new WebAssembly.Module(new Uint8Array(BYTES));
            var i = new WebAssembly.Instance(m);
            var names = [
                m instanceof WebAssembly.Module,
                i instanceof WebAssembly.Instance,
                i.exports.mem instanceof WebAssembly.Memory,
                i.exports.mem instanceof WebAssembly.Table,
            ];
            return names.join(',');
        })()",
        MEMORY,
    );
    assert_eq!(eval(&source), "true,true,true,false");
}

#[test]
fn a_vector_local_riding_an_edge_beside_a_moved_scalar_compiles() {
    let answer = eval(&format!(
        "(function () {{
            var f = new WebAssembly.Instance(new WebAssembly.Module(new Uint8Array({V128_EDGE}))).exports.f;
            return [f(0), f(1)].join();
        }})()"
    ));
    assert_eq!(answer, "7,0");
}

#[test]
fn a_cycle_of_vector_params_on_an_edge_compiles() {
    let answer = eval(&format!(
        "(function () {{
            var f = new WebAssembly.Instance(new WebAssembly.Module(new Uint8Array({V128_CYCLE}))).exports.f;
            return String(f(0, 0));
        }})()"
    ));
    assert_eq!(answer, "0");
}

#[test]
fn a_vector_local_reads_as_zero_over_a_stale_frame_slot() {
    let answer = eval(&format!(
        "(function () {{
            var f = new WebAssembly.Instance(new WebAssembly.Module(new Uint8Array({V128_STALE_SLOT}))).exports.f;
            return [f(256, 4096, 20, 90), f(256, 0, 5, 0)].join();
        }})()"
    ));
    assert_eq!(answer, "0,0");
}

fn push_uleb(out: &mut Vec<u8>, mut value: u32) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
}

fn section(id: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 6);
    out.push(id);
    push_uleb(&mut out, payload.len() as u32);
    out.extend_from_slice(payload);
    out
}

fn wasm_module(sections: &[Vec<u8>]) -> Vec<u8> {
    let mut bytes = vec![0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
    for s in sections {
        bytes.extend_from_slice(s);
    }
    bytes
}

fn format_bytes(bytes: &[u8]) -> String {
    format!("{bytes:?}")
}

#[test]
fn i64_bigint_roundtrip_wrapping_and_type_errors() {
    // Type 0: (i64, i64) -> i64; Func 0: add64; Export "add64" -> func 0
    let types = section(1, &[1, 0x60, 2, 0x7e, 0x7e, 1, 0x7e]);
    let funcs = section(3, &[1, 0]);
    let mut export_payload = vec![1];
    export_payload.push(5);
    export_payload.extend_from_slice(b"add64");
    export_payload.extend_from_slice(&[0x00, 0]);
    let exports = section(7, &export_payload);
    // Body: local.get 0, local.get 1, i64.add, end
    let code = section(10, &[1, 7, 0, 0x20, 0, 0x20, 1, 0x7c, 0x0b]);
    let bytes = format_bytes(&wasm_module(&[types, funcs, exports, code]));
    let source = format!(
        "(function () {{
            var m = new WebAssembly.Module(new Uint8Array({bytes}));
            var add64 = new WebAssembly.Instance(m).exports.add64;
            var sum = add64(9007199254740993n, 5n);
            var minWrap = add64((1n << 63n) - 1n, 1n);
            var negOne = add64((1n << 64n) - 1n, 0n);
            var numErr = '';
            try {{ add64(1, 2n); }} catch (e) {{ numErr = e.name; }}
            var undefErr = '';
            try {{ add64(1n); }} catch (e) {{ undefErr = e.name; }}
            return [sum, minWrap, negOne, typeof sum, numErr, undefErr].join(',');
        }})()"
    );
    assert_eq!(
        eval(&source),
        "9007199254740998,-9223372036854775808,-1,bigint,TypeError,TypeError"
    );
}

#[test]
fn excess_args_are_ignored_and_coercions_and_table_and_globals_work() {
    // Module with:
    // Type 0: () -> ()
    // Type 1: (i32, f32, f64) -> f64
    // Type 2: (i64) -> i64
    // Import env.cb: Type 2 ((i64) -> i64) [func 0]
    // Defined funcs:
    //   func 1 (Type 0): () -> () { nop }
    //   func 2 (Type 1): (i32, f32, f64) -> f64 { local.get 0 (f64.convert_i32_s), local.get 1 (f64.promote_f32), f64.add, local.get 2, f64.add }
    //   func 3 (Type 2): (i64) -> i64 { local.get 0, call 0 }
    // Table 0: funcref min 1, elem[0] = func 3
    // Global 0: mut i64 = 10n
    // Exports: "zero": func 1, "mix": func 2, "via_import": func 3, "tbl": table 0, "g64": global 0
    let types = section(
        1,
        &[
            3, // 3 types
            0x60, 0, 0, // type 0: () -> ()
            0x60, 3, 0x7f, 0x7d, 0x7c, 1, 0x7c, // type 1: (i32, f32, f64) -> f64
            0x60, 1, 0x7e, 1, 0x7e, // type 2: (i64) -> i64
        ],
    );
    let mut import_p = vec![1];
    import_p.push(3);
    import_p.extend_from_slice(b"env");
    import_p.push(2);
    import_p.extend_from_slice(b"cb");
    import_p.extend_from_slice(&[0x00, 2]); // func type 2
    let imports = section(2, &import_p);
    let funcs = section(3, &[3, 0, 1, 2]);
    let tables = section(4, &[1, 0x70, 0x00, 1]); // 1 funcref table min 1
    let globals = section(6, &[1, 0x7e, 0x01, 0x42, 10, 0x0b]); // 1 mut i64 = 10

    let mut export_p = vec![5];
    for (name, kind, idx) in [
        ("zero", 0x00u8, 1u8),
        ("mix", 0x00, 2),
        ("via_import", 0x00, 3),
        ("tbl", 0x01, 0),
        ("g64", 0x03, 0),
    ] {
        export_p.push(name.len() as u8);
        export_p.extend_from_slice(name.as_bytes());
        export_p.push(kind);
        export_p.push(idx);
    }
    let exports = section(7, &export_p);
    let elems = section(9, &[1, 0, 0x41, 0, 0x0b, 1, 3]); // table 0 offset 0 -> [func 3]
    // code bodies:
    // body 0 (zero): [end]
    // body 1 (mix): local.get 0, f64.convert_i32_s (0xb7), local.get 1, f64.promote_f32 (0xbb), f64.add (0xa0), local.get 2, f64.add (0xa0), end
    // body 2 (via_import): local.get 0, call 0, end
    let code = section(
        10,
        &[
            3, 2, 0, 0x0b, 12, 0, 0x20, 0, 0xb7, 0x20, 1, 0xbb, 0xa0, 0x20, 2, 0xa0, 0x0b, 6, 0,
            0x20, 0, 0x10, 0, 0x0b,
        ],
    );
    let bytes = format_bytes(&wasm_module(&[
        types, imports, funcs, tables, globals, exports, elems, code,
    ]));
    let source = format!(
        "(function () {{
            var m = new WebAssembly.Module(new Uint8Array({bytes}));
            var seenImportArgs = [];
            var i = new WebAssembly.Instance(m, {{
                env: {{
                    cb: function (x) {{
                        seenImportArgs.push(x);
                        return x + 1n;
                    }}
                }}
            }});
            // Excess non-numeric object arg on 0-arg export (yoga init pattern) must succeed
            var z = i.exports.zero({{ asm: {{}} }});
            var m1 = i.exports.mix(4294967297, 1.5, 2.25, {{ ignored: true }});
            var mNan = i.exports.mix();
            var imp = i.exports.via_import(100n);
            var indirect = i.exports.tbl.get(0)(200n, {{ ignored: true }});
            var biErr = '';
            try {{ i.exports.mix(1n, 0, 0); }} catch (e) {{ biErr = e.name; }}
            var gBefore = i.exports.g64.value;
            i.exports.g64.value = -7n;
            var gAfter = i.exports.g64.value;
            return [z === undefined, m1, Number.isNaN(mNan), seenImportArgs.join('|'), imp, indirect, biErr, gBefore, gAfter].join(',');
        }})()"
    );
    assert_eq!(
        eval(&source),
        "true,4.75,true,100|200,101,201,TypeError,10,-7"
    );
}

#[test]
fn reentrant_call_from_import_to_export_and_table_ref() {
    // Type 0: (i32) -> i32
    // Import: func 0 = env.measure : type 0
    // Funcs: func 1 (compute: x * 2 + 1), func 2 (run: env.measure(x) + 10)
    // Table 0: [func 1]
    let types = section(1, &[1, 0x60, 1, 0x7f, 1, 0x7f]);
    let mut import_p = vec![1, 3];
    import_p.extend_from_slice(b"env");
    import_p.push(7);
    import_p.extend_from_slice(b"measure");
    import_p.extend_from_slice(&[0x00, 0]);
    let imports = section(2, &import_p);
    let funcs = section(3, &[2, 0, 0]);
    let tables = section(4, &[1, 0x70, 0x00, 1]);
    let mut export_p = vec![3];
    for (name, kind, idx) in [("compute", 0x00u8, 1u8), ("run", 0x00, 2), ("tbl", 0x01, 0)] {
        export_p.push(name.len() as u8);
        export_p.extend_from_slice(name.as_bytes());
        export_p.push(kind);
        export_p.push(idx);
    }
    let exports = section(7, &export_p);
    let elems = section(9, &[1, 0, 0x41, 0, 0x0b, 1, 1]);
    let code = section(
        10,
        &[
            2, 10, 0, 0x20, 0, 0x41, 2, 0x6c, 0x41, 1, 0x6a, 0x0b, 9, 0, 0x20, 0, 0x10, 0, 0x41,
            10, 0x6a, 0x0b,
        ],
    );
    let bytes = format_bytes(&wasm_module(&[
        types, imports, funcs, tables, exports, elems, code,
    ]));
    let source = format!(
        "(function () {{
            var m = new WebAssembly.Module(new Uint8Array({bytes}));
            var instance;
            var viaExport = 0;
            var viaTable = 0;
            var depth = 0;
            instance = new WebAssembly.Instance(m, {{
                env: {{
                    measure: function (x) {{
                        depth += 1;
                        viaExport = instance.exports.compute(x);
                        viaTable = instance.exports.tbl.get(0)(viaExport);
                        if (depth === 1) {{
                            viaTable = instance.exports.run(x);
                        }}
                        depth -= 1;
                        return viaTable;
                    }}
                }}
            }});
            // x=5 -> compute(5)=11, tbl.get(0)(11)=23, nested run(5) triggers measure(5) again
            // at depth=2 where tbl.get(0)(11)=23 so inner run(5)=33, outer run(5)=33+10=43.
            var outer = instance.exports.run(5);
            return [outer, viaExport, viaTable].join(',');
        }})()"
    );
    assert_eq!(eval(&source), "43,11,33");
}

#[test]
fn reentrant_import_throw_and_catch_preserves_js_errors() {
    // Type 0: (i32) -> i32
    // Imports: func 0 = env.outer, func 1 = env.inner
    // Funcs: func 2 = call_inner(x), func 3 = call_outer(x)
    // Table 0: [func 2]
    let types = section(1, &[1, 0x60, 1, 0x7f, 1, 0x7f]);
    let mut import_p = vec![2];
    for field in ["outer", "inner"] {
        import_p.push(3);
        import_p.extend_from_slice(b"env");
        import_p.push(field.len() as u8);
        import_p.extend_from_slice(field.as_bytes());
        import_p.extend_from_slice(&[0x00, 0]);
    }
    let imports = section(2, &import_p);
    let funcs = section(3, &[2, 0, 0]);
    let tables = section(4, &[1, 0x70, 0x00, 1]);
    let mut export_p = vec![3];
    for (name, kind, idx) in [
        ("call_inner", 0x00u8, 2u8),
        ("call_outer", 0x00, 3),
        ("tbl", 0x01, 0),
    ] {
        export_p.push(name.len() as u8);
        export_p.extend_from_slice(name.as_bytes());
        export_p.push(kind);
        export_p.push(idx);
    }
    let exports = section(7, &export_p);
    let elems = section(9, &[1, 0, 0x41, 0, 0x0b, 1, 2]);
    let code = section(
        10,
        &[
            2, 6, 0, 0x20, 0, 0x10, 1, 0x0b, 6, 0, 0x20, 0, 0x10, 0, 0x0b,
        ],
    );
    let bytes = format_bytes(&wasm_module(&[
        types, imports, funcs, tables, exports, elems, code,
    ]));
    let source = format!(
        "(function () {{
            var m = new WebAssembly.Module(new Uint8Array({bytes}));
            var mode = 'catch';
            var caught = '';
            var instance;
            instance = new WebAssembly.Instance(m, {{
                env: {{
                    outer: function (x) {{
                        if (mode === 'catch') {{
                            try {{
                                return instance.exports.tbl.get(0)(x);
                            }} catch (e) {{
                                caught = e.name + ':' + e.message;
                                return 77;
                            }}
                        }}
                        return instance.exports.call_inner(x);
                    }},
                    inner: function () {{
                        throw new RangeError('inner boom');
                    }}
                }}
            }});
            var recovered = instance.exports.call_outer(1);
            mode = 'rethrow';
            var uncaught = '';
            try {{
                instance.exports.call_outer(1);
            }} catch (e) {{
                uncaught = e.name + ':' + e.message;
            }}
            return [recovered, caught, uncaught].join('|');
        }})()"
    );
    assert_eq!(
        eval(&source),
        "77|RangeError:inner boom|RangeError:inner boom"
    );
}
