//! Worker: a module in a realm of its own, on a thread of its own, talking through postMessage.

use xmas_runtime::testkit::{Harness, text_of};

/// Runs `body` (which may `await`) in a module and returns what it returned, as text.
fn run(name: &str, body: &str) -> String {
    let mut h = Harness::with_modules();
    let source = format!("export const result = String(await (async () => {{ {body} }})());\n");
    let namespace = h.module(name, &source).unwrap_or_else(|error| panic!("{name}: {error}"));
    text_of(&h.property(&namespace, "result").unwrap()).unwrap_or_default()
}

#[test]
fn a_blob_worker_answers_and_messages_keep_their_types() {
    let out = run(
        "echo.mjs",
        r#"const source = `
             self.onmessage = ({ data }) => {
               postMessage({ echo: data, name: self.name, thread: typeof self.postMessage });
             };`;
           const url = URL.createObjectURL(new Blob([source], { type: 'text/javascript' }));
           const worker = new Worker(url, { name: 'echo' });
           const shared = { n: 1 };
           const sent = {
             big: 2n ** 70n, nan: NaN, negativeZero: -0, undef: undefined,
             date: new Date(5), regexp: /a+/gi, map: new Map([[1, 'one']]), set: new Set(['s']),
             bytes: new Uint8Array([1, 2, 3]), error: new TypeError('bad'), a: shared, b: shared,
           };
           const reply = await new Promise((resolve) => {
             worker.onmessage = ({ data }) => resolve(data);
             worker.postMessage(sent);
           });
           worker.terminate();
           URL.revokeObjectURL(url);
           const e = reply.echo;
           return JSON.stringify([
             reply.name, reply.thread, e.big === 2n ** 70n, Number.isNaN(e.nan), Object.is(e.negativeZero, -0),
             'undef' in e && e.undef === undefined, e.date.getTime(), String(e.regexp), e.map.get(1),
             e.set.has('s'), Array.from(e.bytes), e.error instanceof TypeError, e.error.message, e.a === e.b,
           ]);"#,
    );
    assert_eq!(
        out,
        r#"["echo","function",true,true,true,true,5,"/a+/gi","one",true,[1,2,3],true,"bad",true]"#
    );
}

#[test]
fn a_worker_runs_on_another_thread() {
    // A busy loop in the worker does not stop the parent's timers.
    let out = run(
        "thread.mjs",
        r#"const source = `
             self.onmessage = () => {
               const end = Date.now() + 300;
               while (Date.now() < end) {}
               postMessage('done');
             };`;
           const worker = new Worker(URL.createObjectURL(new Blob([source])));
           let ticks = 0;
           const timer = setInterval(() => { ticks += 1; }, 10);
           await new Promise((resolve) => { worker.onmessage = resolve; worker.postMessage(0); });
           clearInterval(timer);
           worker.terminate();
           return ticks > 5;"#,
    );
    assert_eq!(out, "true");
}

#[test]
fn a_worker_that_throws_reports_an_error_event() {
    let out = run(
        "throws.mjs",
        r#"const worker = new Worker(URL.createObjectURL(new Blob(['throw new Error("from the worker");'])));
           const message = await new Promise((resolve) => {
             worker.onerror = (event) => resolve(event.message);
           });
           return message;"#,
    );
    assert!(out.contains("from the worker"), "{out}");
}

#[test]
fn close_in_the_worker_ends_it_and_the_parent_sees_close() {
    let out = run(
        "close.mjs",
        r#"const worker = new Worker(URL.createObjectURL(new Blob(['postMessage(1); close();'])));
           const events = [];
           await new Promise((resolve) => {
             worker.onmessage = ({ data }) => events.push(data);
             worker.addEventListener('close', () => { events.push('close'); resolve(); });
           });
           return events.join(',');"#,
    );
    assert_eq!(out, "1,close");
}

#[test]
fn a_worker_from_a_file_with_imports() {
    let dir = std::env::temp_dir().join(format!("xmas-worker-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("helper.ts"), "export const twice = (n: number): number => n * 2;\n").unwrap();
    std::fs::write(
        dir.join("worker.ts"),
        "import { twice } from './helper.ts';\nself.onmessage = ({ data }) => postMessage(twice(data as number));\n",
    )
    .unwrap();
    let path = dir.join("worker.ts").to_string_lossy().replace('\\', "/");
    let out = run(
        "file.mjs",
        &format!(
            "const worker = new Worker({path:?});
             const answer = await new Promise((resolve) => {{ worker.onmessage = ({{ data }}) => resolve(data); worker.postMessage(21); }});
             worker.terminate();
             return answer;"
        ),
    );
    assert_eq!(out, "42");
}

#[test]
fn what_cannot_be_started_or_sent_throws() {
    let out = run(
        "errors.mjs",
        r#"const caught = [];
           const attempt = (f) => { try { f(); caught.push('no error'); } catch (e) { caught.push(e.message); } };
           attempt(() => new Worker('blob:xmas/0'));
           attempt(() => new Worker('https://example.com/w.js'));
           const worker = new Worker(URL.createObjectURL(new Blob([''])));
           attempt(() => worker.postMessage(() => 1));
           worker.terminate();
           attempt(() => worker.postMessage('after terminate'));
           return caught.join('\n');"#,
    );
    let lines: Vec<&str> = out.lines().collect();
    assert!(lines[0].contains("is not a blob URL this process made"), "{out}");
    assert!(lines[1].contains("only blob: URLs, file: URLs and paths"), "{out}");
    assert!(lines[2].contains("could not be cloned"), "{out}");
    assert_eq!(lines[3], "no error", "{out}");
}
