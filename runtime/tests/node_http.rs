//! node:http: Node's server shape, on trillium, driven by a real realm and a real socket.
//!
//! The realm is booted on its own thread and sliced in a loop, because that is where a listening
//! server lives: the connections run on the realm's thread (host/bridge.rs), so nothing here can
//! answer while the loop is not turning. A failure in these tests points at the request path --
//! dispatch, IncomingMessage, ServerResponse -- and not at the realm being started wrongly.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use libxmasrt::entry;
use libxmasrt::host::Host;

/// A realm running the given script, sliced until this is dropped.
struct Running {
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn run(script: String) -> Running {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    let handle = std::thread::spawn(move || {
        let mut driver = match entry::realm(Host::capture(), "") {
            Ok(driver) => driver,
            Err(error) => panic!("realm: {error}"),
        };
        if let Err(error) = entry::evaluate_named(&mut driver, "app.ts", &script) {
            panic!("the script runs: {error}");
        }
        while !flag.load(Ordering::Relaxed) {
            if let Err(error) = driver.slice() {
                panic!("slice: {error}");
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    });
    Running {
        stop,
        handle: Some(handle),
    }
}

/// A port nothing is listening on, picked now and used a moment later by the script.
fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind a free port");
    let port = listener.local_addr().expect("address").port();
    drop(listener);
    port
}

/// Connect, retrying while the realm thread is still booting.
fn connect(port: u16) -> TcpStream {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match TcpStream::connect(("127.0.0.1", port)) {
            Ok(stream) => {
                stream.set_nodelay(true).ok();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .expect("a read timeout");
                return stream;
            }
            Err(error) => {
                if Instant::now() > deadline {
                    panic!("could not connect to 127.0.0.1:{port}: {error}");
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

/// Where a complete response ends, or None while the head or the body is still short.
fn complete_response(buffer: &[u8]) -> Option<(usize, usize)> {
    let end = buffer.windows(4).position(|window| window == b"\r\n\r\n")? + 4;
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
    (buffer.len() >= end + length).then_some((end, end + length))
}

/// Read one whole response: its head, then a body of the length the head states.
fn response(stream: &mut TcpStream) -> (String, String) {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if let Some((head_end, end)) = complete_response(&buffer) {
            let head = String::from_utf8_lossy(&buffer[..head_end]).to_string();
            let body = String::from_utf8_lossy(&buffer[head_end..end]).to_string();
            return (head, body);
        }
        let read = stream.read(&mut chunk).expect("read");
        if read == 0 {
            return (String::from_utf8_lossy(&buffer).to_string(), String::new());
        }
        buffer.extend_from_slice(&chunk[..read]);
    }
}

#[test]
fn a_request_arrives_with_its_method_target_headers_and_body() {
    let port = free_port();
    let script = r#"
import { createServer } from "node:http";

const server = createServer(async (request, response) => {
  let body = "";
  for await (const chunk of request) body += chunk.toString();
  response.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({
    method: request.method,
    url: request.url,
    body,
    agent: request.headers["user-agent"] ?? null,
  }));
});
server.once("error", (error) => { throw error; });
server.listen(%PORT%, "127.0.0.1", () => {
  if (server.address().port !== %PORT%) throw new Error("address() reported the wrong port");
});
"#
    .to_string()
    .replace("%PORT%", &port.to_string());
    let _running = run(script);
    let mut stream = connect(port);
    stream
        .write_all(
            b"POST /a/b?q=1 HTTP/1.1\r\nHost: t\r\nUser-Agent: probe\r\nContent-Length: 5\r\n\r\nhello",
        )
        .expect("write the request");
    let (head, body) = response(&mut stream);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(
        head.to_lowercase()
            .contains("content-type: application/json"),
        "{head}"
    );
    assert_eq!(
        body,
        r#"{"method":"POST","url":"/a/b?q=1","body":"hello","agent":"probe"}"#
    );
}

#[test]
fn flush_headers_sends_the_head_before_the_body_is_written() {
    // A server-sent event stream: the client must see the 200 and the content-type before any
    // event, which is what flushHeaders exists for.
    let port = free_port();
    let script = r#"
import { createServer } from "node:http";

createServer((request, response) => {
  response.writeHead(200, { "content-type": "text/event-stream" });
  response.flushHeaders();
  response.write("data: one\n\n");
  setTimeout(() => response.end("data: two\n\n"), 20);
}).listen(%PORT%, "127.0.0.1");
"#
    .to_string()
    .replace("%PORT%", &port.to_string());
    let _running = run(script);
    let mut stream = connect(port);
    stream
        .write_all(b"GET /events HTTP/1.1\r\nHost: t\r\nAccept: text/event-stream\r\n\r\n")
        .expect("write the request");

    // The head alone arrives first: read until the blank line and stop there.
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 1024];
    while !buffer.windows(4).any(|window| window == b"\r\n\r\n") {
        let read = stream.read(&mut chunk).expect("read the head");
        assert!(read > 0, "the connection closed before the head");
        buffer.extend_from_slice(&chunk[..read]);
    }
    let head_end = buffer
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("the head ended")
        + 4;
    let head = String::from_utf8_lossy(&buffer[..head_end]).to_string();
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(head.to_lowercase().contains("text/event-stream"), "{head}");
    assert!(
        head.to_lowercase().contains("transfer-encoding: chunked"),
        "{head}"
    );

    // Then the events, in the order they were written. Whatever followed the head in the same
    // read is the start of the body.
    let mut body = String::from_utf8_lossy(&buffer[head_end..]).to_string();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !body.contains("data: two") {
        assert!(
            Instant::now() < deadline,
            "the stream never finished: {body:?}"
        );
        let read = stream.read(&mut chunk).expect("read the body");
        assert!(read > 0, "the stream ended early: {body:?}");
        body.push_str(&String::from_utf8_lossy(&chunk[..read]));
    }
    assert!(body.contains("data: one"), "{body:?}");
    assert!(
        body.find("data: one") < body.find("data: two"),
        "the events came out of order: {body:?}"
    );
}

#[test]
fn a_handler_that_throws_answers_500() {
    let port = free_port();
    let script = r#"
import { createServer } from "node:http";

createServer(async () => {
  throw new Error("nope");
}).listen(%PORT%, "127.0.0.1");
"#
    .to_string()
    .replace("%PORT%", &port.to_string());
    let _running = run(script);
    let mut stream = connect(port);
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: t\r\n\r\n")
        .expect("write the request");
    let (head, body) = response(&mut stream);
    assert!(head.starts_with("HTTP/1.1 500"), "{head}");
    assert_eq!(body, "nope");
}

#[test]
fn two_requests_share_one_connection() {
    let port = free_port();
    let script = r#"
import { createServer } from "node:http";

createServer((request, response) => {
  response.writeHead(200, { "content-type": "text/plain" }).end(request.url);
}).listen(%PORT%, "127.0.0.1");
"#
    .to_string()
    .replace("%PORT%", &port.to_string());
    let _running = run(script);
    let mut stream = connect(port);
    stream
        .write_all(b"GET /one HTTP/1.1\r\nHost: t\r\n\r\n")
        .expect("write the first request");
    let (head, body) = response(&mut stream);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert_eq!(body, "/one");
    stream
        .write_all(b"GET /two HTTP/1.1\r\nHost: t\r\n\r\n")
        .expect("write the second request");
    let (head, body) = response(&mut stream);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert_eq!(body, "/two");
}

#[test]
fn https_requests_default_to_https_on_443() {
    // https.request and https.get with an options object that names no protocol go out as https on
    // 443, as in Node; a url string or a URL keeps its own scheme and port. fetch is replaced in
    // the realm so the URL each request resolves to is recorded instead of sent, and the record is
    // read back over a node:http server.
    let port = free_port();
    let script = r#"
import https from "node:https";
import { createServer } from "node:http";

const seen = [];
globalThis.fetch = async (url) => {
  seen.push(String(url));
  return new Response(null, { status: 204 });
};

https.request({ hostname: "example.com", path: "/a" }).end();
https.get({ hostname: "example.com", path: "/b" });
https.get({ host: "example.com", port: 8443, path: "/c" });
https.get("https://example.com/d");
https.get(new URL("https://example.com:9443/e"));
https.get("https://example.com/f", { headers: { x: "1" } });

createServer((request, response) => {
  response.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify(seen));
}).listen(%PORT%, "127.0.0.1");
"#
    .replace("%PORT%", &port.to_string());
    let _running = run(script);
    let mut stream = connect(port);
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: t\r\n\r\n")
        .expect("write the request");
    let (head, body) = response(&mut stream);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    let seen: Vec<String> = serde_json::from_str(&body).expect("a JSON list of URLs");
    let mut seen: Vec<url::Url> = seen
        .iter()
        .map(|text| url::Url::parse(text).unwrap_or_else(|error| panic!("{text}: {error}")))
        .collect();
    seen.sort_by(|a, b| a.path().cmp(b.path()));
    let resolved: Vec<(String, Option<u16>, String)> = seen
        .iter()
        .map(|url| {
            (
                url.scheme().to_string(),
                url.port_or_known_default(),
                url.path().to_string(),
            )
        })
        .collect();
    let expect =
        |scheme: &str, port: u16, path: &str| (scheme.to_string(), Some(port), path.to_string());
    assert_eq!(
        resolved,
        vec![
            expect("https", 443, "/a"),
            expect("https", 443, "/b"),
            expect("https", 8443, "/c"),
            expect("https", 443, "/d"),
            expect("https", 9443, "/e"),
            expect("https", 443, "/f"),
        ]
    );
}

/// Accept connections on `listener` until `count` requests have arrived, answering each with a
/// small 200 and closing it. Returns every request head as it arrived; panics, with what did
/// arrive, if the rest has not come within ten seconds.
fn serve_heads(listener: std::net::TcpListener, count: usize) -> Vec<String> {
    listener
        .set_nonblocking(true)
        .expect("a non-blocking listener");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut heads = Vec::new();
    while heads.len() < count {
        let mut stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(
                    Instant::now() < deadline,
                    "only {} of {count} requests arrived: {heads:?}",
                    heads.len()
                );
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
            Err(error) => panic!("accept: {error}"),
        };
        stream.set_nonblocking(false).expect("a blocking stream");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("a read timeout");
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 4096];
        let end = loop {
            if let Some(end) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&buffer[..end]).to_lowercase();
                let length = head
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length:"))
                    .and_then(|value| value.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                if buffer.len() >= end + 4 + length {
                    break end;
                }
            }
            let read = stream.read(&mut chunk).expect("read a request");
            assert!(read > 0, "the client closed before a whole request");
            buffer.extend_from_slice(&chunk[..read]);
        };
        heads.push(String::from_utf8_lossy(&buffer[..end]).to_string());
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
            .expect("answer");
    }
    heads
}

#[test]
fn request_with_a_url_and_options_merges_them() {
    // http.request(url, options, cb): the options override the url's fields, and cb is the
    // response listener. The callback reports back with a second request, so the test sees that
    // it ran; it also carries what https.request made of the same arguments, which shares the
    // folding but cannot be sent here without a TLS server.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("address").port();
    let script = r#"
import http from "node:http";
import https from "node:https";

const base = "http://127.0.0.1:%PORT%";
const secure = https.request("https://example.invalid:1/from-url?a=1", {
  method: "put",
  path: "/from-options",
  port: 8443,
  headers: { y: "2" },
});
const folded = [secure.method, secure.protocol, secure.host, secure.path, secure.getHeader("y")].join(",");
const plain = https.request({ hostname: "example.invalid", path: "/p" });
const defaulted = plain.protocol;

const req = http.request(base + "/from-url?q=1", { method: "POST", headers: { x: 1 } }, (response) => {
  http.get(base + "/called?status=" + response.statusCode
    + "&https=" + encodeURIComponent(folded)
    + "&default=" + encodeURIComponent(defaulted)).on("error", (error) => { throw error; });
});
req.on("error", (error) => { throw error; });
req.end("body");

// The path in options wins over the url's, and so does the port: a request whose url names a
// closed port reaches this listener through options alone.
http.get("http://127.0.0.1:1/wrong", { port: %PORT%, path: "/by-options" });
"#.to_string()
    .replace("%PORT%", &port.to_string());
    let _running = run(script);
    let mut heads = serve_heads(listener, 3);
    heads.sort_by_key(|head| head.contains("/called"));

    let post = heads
        .iter()
        .find(|head| head.contains("/from-url"))
        .unwrap_or_else(|| panic!("no request to /from-url: {heads:?}"));
    assert!(post.starts_with("POST /from-url?q=1 HTTP/1.1"), "{post}");
    assert!(
        post.to_lowercase().lines().any(|line| line == "x: 1"),
        "the header from options did not arrive: {post}"
    );

    assert!(
        heads
            .iter()
            .any(|head| head.starts_with("GET /by-options HTTP/1.1")),
        "port and path from options were not used: {heads:?}"
    );

    let called = heads.last().expect("three requests");
    assert!(
        called.starts_with("GET /called?status=200&"),
        "the callback did not run: {heads:?}"
    );
    assert!(
        called.contains("https=PUT%2Chttps%3A%2Cexample.invalid%2C%2Ffrom-options%2C2&"),
        "https.request did not fold its options the same way: {called}"
    );
    assert!(called.contains("default=https%3A "), "{called}");
}

#[test]
fn http_request_does_not_auto_follow_redirects() {
    let port = free_port();
    let script = r#"
import http from "node:http";

const server = http.createServer((request, response) => {
  if (request.url === "/start") {
    response.writeHead(308, { location: "/target" }).end();
  } else if (request.url === "/target") {
    response.writeHead(200).end("followed");
  } else {
    http.get("http://127.0.0.1:%PORT%/start", (res) => {
      response.writeHead(200, { "content-type": "application/json" }).end(
        JSON.stringify({ status: res.statusCode, location: res.headers.location }),
      );
    });
  }
});
server.listen(%PORT%, "127.0.0.1");
"#
    .replace("%PORT%", &port.to_string());
    let _running = run(script);
    let mut stream = connect(port);
    stream
        .write_all(b"GET /probe HTTP/1.1\r\nHost: t\r\n\r\n")
        .expect("write");
    let (head, body) = response(&mut stream);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert_eq!(body, r#"{"status":308,"location":"/target"}"#);
}

#[test]
fn http_request_keeps_compressed_bytes_while_fetch_decompresses() {
    let port = free_port();
    let script = r#"
import http from "node:http";
import { gzipSync, gunzipSync } from "node:zlib";

const server = http.createServer((request, response) => {
  if (request.url === "/gz") {
    response.writeHead(200, { "content-encoding": "gzip" }).end(gzipSync(Buffer.from("hello-gzip")));
  } else {
    http.get("http://127.0.0.1:%PORT%/gz", async (res) => {
      const chunks = [];
      for await (const c of res) chunks.push(c);
      const rawBody = gunzipSync(Buffer.concat(chunks)).toString("utf8");
      const fetched = await (await fetch("http://127.0.0.1:%PORT%/gz")).text();
      response.writeHead(200, { "content-type": "application/json" }).end(
        JSON.stringify({ encoding: res.headers["content-encoding"], rawBody, fetched }),
      );
    });
  }
});
server.listen(%PORT%, "127.0.0.1");
"#
    .replace("%PORT%", &port.to_string());
    let _running = run(script);
    let mut stream = connect(port);
    stream
        .write_all(b"GET /probe HTTP/1.1\r\nHost: t\r\n\r\n")
        .expect("write");
    let (head, body) = response(&mut stream);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert_eq!(
        body,
        r#"{"encoding":"gzip","rawBody":"hello-gzip","fetched":"hello-gzip"}"#
    );
}

#[test]
fn http_server_close_unbinds_before_callback() {
    let script = r#"
import http from "node:http";

const probe = http.createServer(async (_req, response) => {
  const iters = process.platform === "win32" ? 3 : 10;
  for (let i = 0; i < iters; i += 1) {
    const target = http.createServer((_r, res) => res.writeHead(200).end("ok"));
    await new Promise((resolve) => target.listen(0, "127.0.0.1", resolve));
    const { port } = target.address();
    target.closeAllConnections();
    await new Promise((resolve) => target.close(() => resolve()));
    let rejected = false;
    try {
      const res = await fetch(`http://127.0.0.1:${port}/probe`);
      throw new Error(`unexpected HTTP ${res.status} on iter ${i}`);
    } catch (error) {
      if (error instanceof Error && error.message.startsWith("unexpected HTTP ")) {
        throw error;
      }
      rejected = true;
    }
    if (!rejected) throw new Error(`fetch did not reject on iter ${i}`);
  }
  response.writeHead(200).end("ok");
});
probe.listen(%PORT%, "127.0.0.1");
"#
    .replace("%PORT%", &free_port().to_string());
    let port: u16 = script
        .lines()
        .find_map(|line| {
            line.strip_prefix("probe.listen(")?
                .split(',')
                .next()?
                .parse()
                .ok()
        })
        .expect("probe port");
    let _running = run(script);
    let mut stream = connect(port);
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .expect("a read timeout");
    stream
        .write_all(b"GET /probe HTTP/1.1\r\nHost: t\r\n\r\n")
        .expect("write");
    let (head, body) = response(&mut stream);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}\n{body}");
    assert_eq!(body, "ok");
}
