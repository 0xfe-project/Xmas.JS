//! Worker: a module in a realm of its own, on a thread of its own, talking through postMessage.

use libxmasrt::testkit::{Harness, text_of};

/// Runs `body` (which may `await`) in a module and returns what it returned, as text.
fn run(name: &str, body: &str) -> String {
    let mut h = Harness::with_modules();
    let source = format!("export const result = String(await (async () => {{ {body} }})());\n");
    let namespace = h
        .module(name, &source)
        .unwrap_or_else(|error| panic!("{name}: {error}"));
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
    std::fs::write(
        dir.join("helper.ts"),
        "export const twice = (n: number): number => n * 2;\n",
    )
    .unwrap();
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
    assert!(
        lines[0].contains("is not a blob URL this process made"),
        "{out}"
    );
    assert!(
        lines[1].contains("only blob: URLs, file: URLs and paths"),
        "{out}"
    );
    assert!(lines[2].contains("could not be cloned"), "{out}");
    assert_eq!(lines[3], "no error", "{out}");
}

/// node:worker_threads, in the shape eta's message search uses it (apps/eta/src/search): a worker
/// started from a file URL with workerData, that listens on parentPort, answers, and ends when it
/// closes the port; the parent sees 'online', the replies and 'exit' with code 0.
#[test]
fn worker_threads_runs_a_file_with_worker_data_and_parent_port() {
    let dir = std::env::temp_dir().join(format!("xmas-worker-threads-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("search.ts"),
        "import { isMainThread, parentPort, threadId, workerData } from 'node:worker_threads';\n\
         const data = workerData as { indexPath: string; stop: SharedArrayBuffer };\n\
         const stop = new Int32Array(data.stop);\n\
         parentPort!.on('message', (request: { type: string }) => {\n\
           if (request.type === 'stop') { parentPort!.close(); return; }\n\
           parentPort!.postMessage({ type: 'done', path: data.indexPath, isMainThread, threaded: threadId > 0, stop: Atomics.load(stop, 0) });\n\
         });\n",
    )
    .unwrap();
    let url = format!(
        "file://{}{}",
        if cfg!(windows) { "/" } else { "" },
        dir.join("search.ts").to_string_lossy().replace('\\', "/")
    );
    let out = run(
        "threads.mjs",
        &format!(
            "const {{ Worker, isMainThread, threadId }} = await import('node:worker_threads');
             const flag = new Int32Array(new SharedArrayBuffer(4));
             const worker = new Worker(new URL({url:?}), {{ workerData: {{ indexPath: '/tmp/index', stop: flag.buffer }} }});
             const events = [];
             worker.on('online', () => events.push('online'));
             const exited = new Promise((resolve) => worker.on('exit', (code) => {{ events.push('exit ' + code); resolve(); }}));
             const reply = await new Promise((resolve) => {{
               worker.on('message', resolve);
               worker.postMessage({{ type: 'sync' }});
             }});
             worker.postMessage({{ type: 'stop' }});
             await exited;
             return JSON.stringify([isMainThread, threadId, reply, worker.threadId > 0 || worker.threadId === -1, events]);"
        ),
    );
    assert_eq!(
        out,
        r#"[true,0,{"type":"done","path":"/tmp/index","isMainThread":false,"threaded":true,"stop":0},true,["online","exit 0"]]"#
    );
}

/// A worker_threads worker that does not listen on parentPort ends when its module is done; one
/// that throws gives the parent an 'error' and exits with 1; terminate() settles with 1.
#[test]
fn worker_threads_lifetimes_errors_and_terminate() {
    let out = run(
        "threads-life.mjs",
        r#"const { Worker } = await import('node:worker_threads');
           const exitOf = (worker) => new Promise((resolve) => worker.on('exit', resolve));
           const quiet = new Worker("import { parentPort } from 'node:worker_threads'; parentPort.postMessage('hi');", { eval: true });
           const quietExited = exitOf(quiet);
           const said = await new Promise((resolve) => quiet.on('message', resolve));
           const quietCode = await quietExited;
           const failing = new Worker("throw new Error('boom');", { eval: true });
           const error = new Promise((resolve) => failing.on('error', (e) => resolve(e.message)));
           const failingCode = await exitOf(failing);
           const busy = new Worker("import { parentPort } from 'node:worker_threads'; parentPort.on('message', () => {});", { eval: true });
           const terminated = await busy.terminate();
           return JSON.stringify([said, quietCode, (await error).includes('boom'), failingCode, terminated]);"#,
    );
    assert_eq!(out, r#"["hi",0,true,1,1]"#);
}
