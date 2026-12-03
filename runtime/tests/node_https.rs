//! node:https: createServer({ key, cert }) answering over TLS, driven by a real realm and a real
//! socket, and asked by Xmas's own https.request (and, when it is installed, by curl).
//!
//! The certificates are fixtures in tests/tls (generate.sh says how they were made): a CA with a
//! P-256 server and client certificate it issued, and a self-signed RSA one. They are committed so
//! nothing here needs a certificate generator, which would bring C (ring or aws-lc) into the build.
//!
//! The script does its requests itself and puts what it saw on a plain node:http server; the test
//! reads that back. That keeps the realm on its own thread, sliced in a loop, the way a listening
//! server has to run (see node_http.rs).

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::Value;
use xmas_runtime::entry;
use xmas_runtime::host::Host;

const CA: &str = include_str!("tls/ca.pem");
const SERVER_CERT: &str = include_str!("tls/server.pem");
const SERVER_KEY: &str = include_str!("tls/server.key");
const CLIENT_CERT: &str = include_str!("tls/client.pem");
const CLIENT_KEY: &str = include_str!("tls/client.key");
const RSA_CERT: &str = include_str!("tls/rsa.pem");
const RSA_KEY: &str = include_str!("tls/rsa.key");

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

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind a free port");
    let port = listener.local_addr().expect("address").port();
    drop(listener);
    port
}

/// The fixtures, the report server and a request helper, ahead of every script.
fn prelude(report_port: u16) -> String {
    let fixtures = serde_json::json!({
        "ca": CA,
        "serverCert": SERVER_CERT,
        "serverKey": SERVER_KEY,
        "clientCert": CLIENT_CERT,
        "clientKey": CLIENT_KEY,
        "rsaCert": RSA_CERT,
        "rsaKey": RSA_KEY,
    });
    format!(
        r#"
import http from "node:http";
import https from "node:https";
import {{ Buffer }} from "node:buffer";

const TLS = {fixtures};

// What the script saw, served once it is all in, as JSON on a plain http server.
function report(value) {{
  http.createServer((request, response) => {{
    response.writeHead(200, {{ "content-type": "application/json" }}).end(JSON.stringify(value));
  }}).listen({report_port}, "127.0.0.1");
}}

// One https request, settled with what came back or the error message.
function ask(options, body) {{
  return new Promise((resolve) => {{
    const request = https.request(options, async (response) => {{
      let text = "";
      for await (const chunk of response) text += chunk;
      resolve({{ status: response.statusCode, body: text, headers: response.headers }});
    }});
    request.on("error", (error) => resolve({{ error: String((error && error.message) || error) }}));
    request.end(body);
  }});
}}

// Listen on port 0 and settle with the port the server got.
function listening(server) {{
  return new Promise((resolve) => server.listen(0, "127.0.0.1", () => resolve(server.address().port)));
}}
"#
    )
}

/// Run `body` after the prelude and return what it reported.
fn reported(body: &str) -> Value {
    let port = free_port();
    let script = format!("{}\n{body}", prelude(port));
    let _running = run(script);
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut stream = loop {
        match TcpStream::connect(("127.0.0.1", port)) {
            Ok(stream) => break stream,
            Err(error) => {
                if Instant::now() > deadline {
                    panic!("nothing was reported on {port}: {error}");
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    };
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("a read timeout");
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n")
        .expect("write the request");
    let mut buffer = Vec::new();
    stream.read_to_end(&mut buffer).expect("read the report");
    let text = String::from_utf8_lossy(&buffer).to_string();
    let (head, body) = text.split_once("\r\n\r\n").expect("a response head");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    serde_json::from_str(body).unwrap_or_else(|error| panic!("{body}: {error}"))
}

#[test]
fn an_https_server_answers_its_own_https_request_trusted_through_ca() {
    let seen = reported(
        r#"
const server = https.createServer({ key: TLS.serverKey, cert: TLS.serverCert }, async (request, response) => {
  let body = "";
  for await (const chunk of request) body += chunk;
  response.writeHead(200, { "content-type": "text/plain", "x-encrypted": String(request.socket.encrypted) });
  response.end(request.method + " " + request.url + " " + body);
});
(async () => {
  const port = await listening(server);
  const answer = await ask(
    { hostname: "127.0.0.1", port, path: "/echo?x=1", method: "POST", ca: TLS.ca },
    "hello",
  );
  // Buffers are PEM too, as in Node.
  const again = await ask({ hostname: "127.0.0.1", port, path: "/b", ca: Buffer.from(TLS.ca) });
  report({ port, answer, again, isServer: server instanceof https.Server });
})();
"#,
    );
    assert_ne!(seen["port"].as_u64(), Some(0), "{seen}");
    assert!(seen["port"].as_u64().is_some(), "{seen}");
    assert_eq!(seen["answer"]["status"], 200, "{seen}");
    assert_eq!(seen["answer"]["body"], "POST /echo?x=1 hello", "{seen}");
    assert_eq!(seen["answer"]["headers"]["x-encrypted"], "true", "{seen}");
    assert_eq!(seen["again"]["body"], "GET /b ", "{seen}");
    assert_eq!(seen["isServer"], true, "{seen}");
}

#[test]
fn reject_unauthorized_false_accepts_a_self_signed_rsa_certificate() {
    let seen = reported(
        r#"
const server = https.createServer({ key: TLS.rsaKey, cert: TLS.rsaCert }, (request, response) => {
  response.end("rsa ok");
});
(async () => {
  const port = await listening(server);
  const insecure = await ask({ hostname: "127.0.0.1", port, path: "/", rejectUnauthorized: false });
  // Verification is still on for a request that did not turn it off.
  const verified = await ask({ hostname: "127.0.0.1", port, path: "/" });
  // ...and for one whose ca did not issue this certificate.
  const wrongCa = await ask({ hostname: "127.0.0.1", port, path: "/", ca: TLS.ca });
  report({ insecure, verified, wrongCa });
})();
"#,
    );
    assert_eq!(seen["insecure"]["status"], 200, "{seen}");
    assert_eq!(seen["insecure"]["body"], "rsa ok", "{seen}");
    assert!(seen["verified"]["error"].is_string(), "{seen}");
    assert!(seen["wrongCa"]["error"].is_string(), "{seen}");
}

#[test]
fn request_cert_checks_the_client_certificate_against_ca() {
    let seen = reported(
        r#"
const server = https.createServer(
  { key: TLS.serverKey, cert: TLS.serverCert, ca: TLS.ca, requestCert: true },
  (request, response) => response.end("client ok"),
);
(async () => {
  const port = await listening(server);
  const withCert = await ask({
    hostname: "127.0.0.1", port, path: "/", ca: TLS.ca, cert: TLS.clientCert, key: TLS.clientKey,
  });
  const without = await ask({ hostname: "127.0.0.1", port, path: "/", ca: TLS.ca });
  report({ withCert, without });
})();
"#,
    );
    assert_eq!(seen["withCert"]["body"], "client ok", "{seen}");
    assert!(seen["without"]["error"].is_string(), "{seen}");
}

#[test]
fn create_server_refuses_what_it_cannot_serve() {
    let seen = reported(
        r#"
function attempt(options) {
  try {
    https.createServer(options, () => {});
    return "created";
  } catch (error) {
    return (error.code || "") + ": " + error.message;
  }
}
report({
  noKey: attempt({ cert: TLS.serverCert }),
  badKey: attempt({ key: "not a key", cert: TLS.serverCert }),
  pfx: attempt({ pfx: Buffer.from("x") }),
  mismatched: attempt({ key: TLS.rsaKey, cert: TLS.serverCert }),
});
"#,
    );
    assert!(
        seen["noKey"].as_str().unwrap().contains("key and cert"),
        "{seen}"
    );
    assert!(seen["badKey"].as_str().unwrap().contains("key"), "{seen}");
    assert!(
        seen["pfx"].as_str().unwrap().starts_with("ENOTSUP"),
        "{seen}"
    );
    assert!(
        seen["mismatched"].as_str().unwrap().contains("mismatch"),
        "{seen}"
    );
}

/// Optional end to end: a client that is not this runtime. Skipped where curl is not installed.
#[test]
fn curl_reaches_the_https_server() {
    if std::process::Command::new("curl")
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("curl is not installed; skipping");
        return;
    }
    let port = free_port();
    let script = format!(
        r#"{}
https.createServer({{ key: TLS.serverKey, cert: TLS.serverCert }}, (request, response) => {{
  response.writeHead(200, {{ "content-type": "text/plain" }}).end("curl ok " + request.url);
}}).listen({port}, "127.0.0.1");
"#,
        prelude(free_port())
    );
    let _running = run(script);
    let url = format!("https://127.0.0.1:{port}/hi");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let output = std::process::Command::new("curl")
            .args(["-sS", "-k", "--max-time", "10", &url])
            .output()
            .expect("run curl");
        if output.status.success() {
            assert_eq!(String::from_utf8_lossy(&output.stdout), "curl ok /hi");
            return;
        }
        if Instant::now() > deadline {
            panic!(
                "curl -k {url} failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
