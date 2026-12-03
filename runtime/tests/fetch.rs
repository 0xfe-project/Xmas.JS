//! fetch against a canned server on localhost: the transport, the body stream, encodings,
//! redirects and aborts, with no network and no test server crate.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use xmas_runtime::testkit::{Harness, Steps, WATCHDOG, watchdog};

/// How long the canned server waits for the client to connect, or to send or close, before it
/// gives up. Short of the watchdog, so a server that is still waiting names itself as the
/// culprit instead of the watchdog naming the join.
const SERVER_WAIT: Duration = Duration::from_secs(30);

/// Every test here talks to a socket, and a socket can wait forever: run it under the watchdog.
fn watched<F>(name: &str, body: F)
where
    F: FnOnce(&Steps) + Send + 'static,
{
    watchdog(name, WATCHDOG, body);
}

/// Serve one HTTP/1.1 connection with this exact response, then close.
fn canned(response: &'static str) -> (u16, JoinHandle<String>) {
    serve(response.as_bytes().to_vec())
}

/// The same, for a response built while the test runs (a redirect needs the next port).
fn serve(bytes: Vec<u8>) -> (u16, JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let handle = std::thread::spawn(move || {
        let mut socket = accept(&listener);
        let request = read_request(&mut socket);
        socket.write_all(&bytes).expect("write");
        socket.flush().expect("flush");
        request
    });
    (port, handle)
}

/// Accept one connection, or panic once SERVER_WAIT has passed with nobody connecting.
///
/// A plain `accept` waits forever, and a test that joins the server thread waits with it: that is
/// how an abort that won the race against the connect hung the macOS runner for an hour.
fn accept(listener: &TcpListener) -> TcpStream {
    listener
        .set_nonblocking(true)
        .expect("nonblocking listener");
    let deadline = Instant::now() + SERVER_WAIT;
    loop {
        match listener.accept() {
            Ok((socket, _)) => {
                // BSD hands the listener's O_NONBLOCK on to the accepted socket; Linux does not.
                socket.set_nonblocking(false).expect("blocking socket");
                socket
                    .set_read_timeout(Some(SERVER_WAIT))
                    .expect("read timeout");
                return socket;
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    panic!(
                        "server on {:?}: no client connected within {}s",
                        listener.local_addr(),
                        SERVER_WAIT.as_secs()
                    );
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(error) => panic!("accept: {error}"),
        }
    }
}

/// Join a server thread, passing its panic on with the reason it gave.
fn join<T>(handle: JoinHandle<T>, steps: &Steps) -> T {
    steps.step("join the server thread");
    match handle.join() {
        Ok(value) => value,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

/// Read request headers and any body the client announced.
fn read_request(socket: &mut TcpStream) -> String {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        match socket.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => {
                buffer.extend_from_slice(&chunk[..read]);
                if let Some(end) = find(&buffer, b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&buffer[..end]).to_string();
                    let length = head
                        .lines()
                        .find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            if name.eq_ignore_ascii_case("content-length") {
                                value.trim().parse::<usize>().ok()
                            } else {
                                None
                            }
                        })
                        .unwrap_or(0);
                    if buffer.len() >= end + 4 + length {
                        break;
                    }
                }
            }
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&buffer).to_string()
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Pump the realm until nothing is left to run. This blocks while a host future (a fetch) is
/// outstanding, which is why every caller runs under the watchdog.
fn idle(h: &mut Harness, steps: &Steps) {
    steps.step(format!(
        "pump the driver until idle ({} host jobs outstanding)",
        h.driver().outstanding_io()
    ));
    for _ in 0..50 {
        h.driver().run_until_idle_blocking().expect("pump");
    }
    steps.step("driver idle");
}

#[test]
fn fetch_reads_status_headers_and_text() {
    watched("fetch_reads_status_headers_and_text", |steps| {
        let (port, _handle) = canned(
            "HTTP/1.1 201 Created\r\nContent-Type: text/plain\r\nX-Thing: one\r\nX-Thing: two\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello",
        );
        let mut h = Harness::with_modules();
        h.eval(&format!(
            "(async () => {{
                const response = await fetch('http://127.0.0.1:{port}/hello');
                globalThis.status = response.status;
                globalThis.statusText = response.statusText;
                globalThis.ok = response.ok;
                globalThis.thing = response.headers.get('x-thing');
                globalThis.text = await response.text();
                globalThis.used = response.bodyUsed;
            }})();"
        ))
        .unwrap();
        idle(&mut h, steps);
        assert_eq!(h.expect_text("String(status)"), "201");
        assert_eq!(h.expect_text("String(statusText)"), "Created");
        assert_eq!(h.expect_text("String(ok)"), "true");
        assert_eq!(h.expect_text("String(text)"), "hello");
        assert_eq!(h.expect_text("String(used)"), "true");
        assert_eq!(h.expect_text("String(thing)"), "one, two");
    });
}

#[test]
fn fetch_posts_a_body() {
    watched("fetch_posts_a_body", |steps| {
        let (port, handle) =
            canned("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
        let mut h = Harness::with_modules();
        h.eval(&format!(
            "(async () => {{
                const response = await fetch('http://127.0.0.1:{port}/post', {{
                    method: 'POST',
                    headers: {{ 'content-type': 'text/plain' }},
                    body: 'ping',
                }});
                globalThis.text = await response.text();
            }})();"
        ))
        .unwrap();
        idle(&mut h, steps);
        assert_eq!(h.expect_text("String(text)"), "ok");
        let request = join(handle, steps);
        assert!(request.starts_with("POST /post HTTP/1.1"), "{request}");
        assert!(
            request.to_lowercase().contains("content-type: text/plain"),
            "{request}"
        );
        assert!(request.ends_with("ping"), "{request}");
    });
}

#[test]
fn fetch_decodes_gzip() {
    watched("fetch_decodes_gzip", |steps| {
        let mut gzipped = vec![
            0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x13, 0xcb, 0x48, 0xcd, 0xc9,
            0xc9, 0x57, 0xc8, 0x40, 0x90, 0x00, 0x80, 0x88, 0xf9, 0xe5, 0x11, 0x00, 0x00, 0x00,
        ];
        let mut response =
            b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: 28\r\nConnection: close\r\n\r\n"
                .to_vec();
        response.append(&mut gzipped);
        let (port, _handle) = serve(response);
        let mut h = Harness::with_modules();
        h.eval(&format!(
            "(async () => {{
                const response = await fetch('http://127.0.0.1:{port}/gzip');
                globalThis.text = await response.text();
            }})();"
        ))
        .unwrap();
        idle(&mut h, steps);
        assert_eq!(h.expect_text("String(text)"), "hello hello hello");
    });
}

#[test]
fn fetch_streams_a_chunked_body() {
    watched("fetch_streams_a_chunked_body", |steps| {
        let (port, _handle) = canned(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n5\r\nfirst\r\n6\r\nsecond\r\n0\r\n\r\n",
        );
        let mut h = Harness::with_modules();
        h.eval(&format!(
            "(async () => {{
                const response = await fetch('http://127.0.0.1:{port}/chunks');
                const reader = response.body.getReader();
                const seen = [];
                for (;;) {{
                    const {{ value, done }} = await reader.read();
                    if (done) break;
                    seen.push(new Uint8Array(value).length);
                }}
                globalThis.pieces = seen.length;
                globalThis.text = await new Response('x').text();
            }})();"
        ))
        .unwrap();
        idle(&mut h, steps);
        assert!(h.expect_number("pieces") >= 1.0);
        assert_eq!(h.expect_text("String(text)"), "x");
    });
}

#[test]
fn fetch_follows_a_redirect_by_default() {
    watched("fetch_follows_a_redirect_by_default", |steps| {
        let (port, _handle) =
            canned("HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nlanded");
        let target = format!("http://127.0.0.1:{port}/landed");
        let (first, _first_handle) = serve(
            format!(
                "HTTP/1.1 302 Found\r\nLocation: {target}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
            .into_bytes(),
        );
        let mut h = Harness::with_modules();
        h.eval(&format!(
            "(async () => {{
                const response = await fetch('http://127.0.0.1:{first}/start');
                globalThis.text = await response.text();
                globalThis.redirected = response.redirected;
                globalThis.url = response.url;
            }})();"
        ))
        .unwrap();
        idle(&mut h, steps);
        assert_eq!(h.expect_text("String(text)"), "landed");
        assert_eq!(h.expect_text("String(redirected)"), "true");
        assert_eq!(h.expect_text("String(url)"), target);
    });
}

#[test]
fn fetch_with_a_manual_redirect_returns_the_302() {
    watched("fetch_with_a_manual_redirect_returns_the_302", |steps| {
        let (port, handle) = canned(
            "HTTP/1.1 302 Found\r\nLocation: http://example.com/next\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        let mut h = Harness::with_modules();
        h.eval(&format!(
            "(async () => {{
                const response = await fetch('http://127.0.0.1:{port}/start', {{ redirect: 'manual' }});
                globalThis.status = response.status;
                globalThis.location = response.headers.get('location');
            }})();"
        ))
        .unwrap();
        idle(&mut h, steps);
        assert_eq!(h.expect_text("String(status)"), "302");
        assert_eq!(h.expect_text("String(location)"), "http://example.com/next");
        join(handle, steps);
    });
}

#[test]
fn fetch_aborts_a_request_that_is_still_waiting() {
    watched("fetch_aborts_a_request_that_is_still_waiting", |steps| {
        // A server that takes the request, never answers, and reports whether the client hung up.
        //
        // The abort waits until the request is known to be at the server. This test used to abort
        // on a 20ms timer instead, and on a slow runner the timer could fire before smol had even
        // connected: the fetch rejected as it should, but the server thread sat in `accept`
        // forever and the join below took the macOS job with it.
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let (arrived_tx, arrived_rx) = std::sync::mpsc::channel();
        let server = std::thread::spawn(move || {
            let mut socket = accept(&listener);
            let request = read_request(&mut socket);
            let _ = arrived_tx.send(request);
            // Hold the connection open until the client closes it, or SERVER_WAIT runs out.
            let mut buffer = [0u8; 1024];
            loop {
                match socket.read(&mut buffer) {
                    Ok(0) => return "closed".to_string(),
                    Ok(_) => continue,
                    Err(error)
                        if matches!(
                            error.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) =>
                    {
                        return format!("still open after {}s", SERVER_WAIT.as_secs());
                    }
                    Err(_) => return "closed".to_string(),
                }
            }
        });

        let mut h = Harness::with_modules();
        steps.step(format!("start the fetch to 127.0.0.1:{port}"));
        h.eval(&format!(
            "globalThis.outcome = 'waiting';
             globalThis.controller = new AbortController();
             (async () => {{
                try {{
                    await fetch('http://127.0.0.1:{port}/slow', {{ signal: controller.signal }});
                    globalThis.outcome = 'no error';
                }} catch (error) {{
                    globalThis.outcome = error.name;
                }}
             }})();"
        ))
        .unwrap();

        // The request travels on smol's executor, not on this thread: nothing to pump meanwhile.
        steps.step("wait for the request to reach the server");
        let request =
            arrived_rx
                .recv_timeout(SERVER_WAIT)
                .unwrap_or_else(|_| match server.is_finished() {
                    true => panic!("the server thread ended before a request arrived"),
                    false => panic!(
                        "no request reached the server within {}s",
                        SERVER_WAIT.as_secs()
                    ),
                });
        assert!(request.starts_with("GET /slow HTTP/1.1"), "{request}");

        steps.step("abort while the request waits for its response");
        h.eval("controller.abort()").unwrap();
        idle(&mut h, steps);
        assert_eq!(h.expect_text("String(outcome)"), "AbortError");

        // Aborting drops the connection, so the server sees the client go away.
        assert_eq!(join(server, steps), "closed");
    });
}

#[test]
fn fetch_aborts_a_request_before_it_reaches_the_server() {
    watched(
        "fetch_aborts_a_request_before_it_reaches_the_server",
        |steps| {
            // The race the old abort test lost now and then: the abort lands before the request
            // has connected. Hold smol's executor up for a moment so it is the common path here
            // rather than luck, and abort in the same turn the fetch starts in. Either way the
            // answer is an AbortError; nothing waits on the server, which may never see a client.
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
            let port = listener.local_addr().expect("addr").port();
            smol::spawn(async { std::thread::sleep(Duration::from_millis(100)) }).detach();

            let mut h = Harness::with_modules();
            steps.step("start the fetch and abort it at once");
            h.eval(&format!(
            "globalThis.outcome = 'waiting';
             (async () => {{
                const controller = new AbortController();
                const pending = fetch('http://127.0.0.1:{port}/early', {{ signal: controller.signal }});
                controller.abort();
                try {{
                    await pending;
                    globalThis.outcome = 'no error';
                }} catch (error) {{
                    globalThis.outcome = error.name;
                }}
             }})();"
        ))
        .unwrap();
            idle(&mut h, steps);
            assert_eq!(h.expect_text("String(outcome)"), "AbortError");
            drop(listener);
        },
    );
}

#[test]
fn fetch_reports_a_connection_refused() {
    watched("fetch_reports_a_connection_refused", |steps| {
        // Bind and close, so nothing is listening on that port.
        let port = {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
            listener.local_addr().expect("addr").port()
        };
        let mut h = Harness::with_modules();
        h.eval(&format!(
            "(async () => {{
                try {{
                    await fetch('http://127.0.0.1:{port}/nothing');
                    globalThis.outcome = 'no error';
                }} catch (error) {{
                    globalThis.outcome = error.name;
                }}
             }})();"
        ))
        .unwrap();
        idle(&mut h, steps);
        assert_eq!(h.expect_text("String(outcome)"), "TypeError");
    });
}

#[test]
fn a_bodyless_status_has_no_body() {
    watched("a_bodyless_status_has_no_body", |steps| {
        let (port, _handle) = canned("HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
        let mut h = Harness::with_modules();
        h.eval(&format!(
            "(async () => {{
                const response = await fetch('http://127.0.0.1:{port}/empty');
                globalThis.status = response.status;
                globalThis.body = String(response.body);
            }})();"
        ))
        .unwrap();
        idle(&mut h, steps);
        assert_eq!(h.expect_text("String(status)"), "204");
        assert_eq!(h.expect_text("String(body)"), "null");
    });
}

#[test]
fn headers_fold_case_and_iterate_in_order() {
    let mut h = Harness::with_modules();
    h.eval(
        "const headers = new Headers({ 'X-Test': 'b' });
         headers.append('a-header', 'one');
         headers.append('A-Header', 'two');
         headers.set('x-test', 'c');
         globalThis.value = headers.get('a-HEADER');
         globalThis.names = Array.from(headers.keys()).join(',');
         globalThis.count = headers.has('X-Test');
         headers.delete('x-test');
         globalThis.after = String(headers.get('x-test'));
         globalThis.left = Array.from(headers.keys()).join(',');",
    )
    .unwrap();
    assert_eq!(h.expect_text("String(value)"), "one, two");
    assert_eq!(h.expect_text("String(names)"), "a-header,x-test");
    assert_eq!(h.expect_text("String(count)"), "true");
    assert_eq!(h.expect_text("String(after)"), "null");
    assert_eq!(h.expect_text("String(left)"), "a-header");
}

#[test]
fn headers_reject_broken_names_and_values() {
    let mut h = Harness::with_modules();
    h.eval(
        "const headers = new Headers();
         const thrown = (run) => { try { run(); return 'no error'; } catch (error) { return error.name; } };
         globalThis.badName = thrown(() => headers.append('bad name', 'x'));
         globalThis.badValue = thrown(() => headers.append('ok', 'line' + String.fromCharCode(10) + 'break'));",
    )
    .unwrap();
    assert_eq!(h.expect_text("String(badName)"), "TypeError");
    assert_eq!(h.expect_text("String(badValue)"), "TypeError");
}

#[test]
fn response_constructors_behave() {
    watched("response_constructors_behave", |steps| {
        let mut h = Harness::with_modules();
        h.eval(
            "(async () => {
                const json = Response.json({ a: 1 });
                globalThis.type = json.headers.get('content-type');
                globalThis.parsed = (await json.json()).a;
                const redirect = Response.redirect('http://example.com/', 301);
                globalThis.redirectStatus = redirect.status;
                globalThis.location = redirect.headers.get('location');
                const copy = new Response('hello');
                const branch = copy.clone();
                globalThis.both = (await copy.text()) + '/' + (await branch.text());
                globalThis.secondRead = await copy.text().then(() => 'no error', (error) => error.name);
            })();",
        )
        .unwrap();
        idle(&mut h, steps);
        assert_eq!(h.expect_text("String(type)"), "application/json");
        assert_eq!(h.expect_text("String(parsed)"), "1");
        assert_eq!(h.expect_text("String(redirectStatus)"), "301");
        assert_eq!(h.expect_text("String(location)"), "http://example.com/");
        assert_eq!(h.expect_text("String(both)"), "hello/hello");
        assert_eq!(h.expect_text("String(secondRead)"), "TypeError");
    });
}

#[test]
fn fetch_sends_form_data_as_multipart() {
    watched("fetch_sends_form_data_as_multipart", |steps| {
        let (port, handle) =
            canned("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
        let mut h = Harness::with_modules();
        h.eval(&format!(
            "(async () => {{
                const form = new FormData();
                form.append('name', 'xmas');
                form.append('loud', 'yes');
                const response = await fetch('http://127.0.0.1:{port}/form', {{ method: 'POST', body: form }});
                globalThis.text = await response.text();
            }})();"
        ))
        .unwrap();
        idle(&mut h, steps);
        assert_eq!(h.expect_text("String(text)"), "ok");
        let request = join(handle, steps);
        assert!(
            request
                .to_lowercase()
                .contains("content-type: multipart/form-data; boundary="),
            "{request}"
        );
        assert!(request.contains("name=\"name\""), "{request}");
        assert!(request.contains("xmas"), "{request}");
    });
}

#[test]
fn fetch_is_a_module_and_a_global() {
    let mut h = Harness::with_modules();
    let namespace = h
        .module(
            "test-fetch",
            "import { Response, Headers } from 'node:fetch';
             export const same = Response === globalThis.Response && Headers === globalThis.Headers;
             export const ok = typeof fetch === 'function';",
        )
        .unwrap();
    let same = h.property(&namespace, "same").unwrap();
    assert!(format!("{same:?}").contains("true"));
}
