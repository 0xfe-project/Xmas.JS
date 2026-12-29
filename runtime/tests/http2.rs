//! node:http2 client integration tests against real local `h2::server` fixtures
//! (both plaintext prior-knowledge h2c and TLS ALPN `h2`).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use h2::Reason;
use h2::server;
use http::{HeaderMap, HeaderValue, Response, StatusCode};
use serde_json::Value;
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use xmas_runtime::entry;
use xmas_runtime::host::{Host, tls};

const CA: &str = include_str!("tls/ca.pem");
const SERVER_CERT: &str = include_str!("tls/server.pem");
const SERVER_KEY: &str = include_str!("tls/server.key");
const CLIENT_CERT: &str = include_str!("tls/client.pem");
const CLIENT_KEY: &str = include_str!("tls/client.key");
const RSA_CERT: &str = include_str!("tls/rsa.pem");
const RSA_KEY: &str = include_str!("tls/rsa.key");

fn test_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("build test tokio runtime")
}

fn tls_acceptor(options: &tls::ServerOptions, alpn: Vec<Vec<u8>>) -> TlsAcceptor {
    let base = tls::server_config(options).expect("build server tls config");
    let mut cfg = (*base).clone();
    cfg.alpn_protocols = alpn;
    TlsAcceptor::from(Arc::new(cfg))
}

struct RunningRealm {
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Drop for RunningRealm {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn run_realm(script: String) -> (RunningRealm, mpsc::Receiver<String>) {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    let (lines, received) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        let mut driver = entry::realm(Host::capture(), "").expect("realm");
        entry::evaluate_named(&mut driver, "app.mjs", &script).expect("evaluate script");
        while !flag.load(Ordering::Relaxed) {
            if let Err(error) = driver.slice() {
                panic!("slice: {error}");
            }
            for line in driver.host.console.take().lines() {
                let _ = lines.send(line.to_string());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    });
    (
        RunningRealm {
            stop,
            handle: Some(handle),
        },
        received,
    )
}

fn wait_report(received: &mpsc::Receiver<String>) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut seen = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match received.recv_timeout(left) {
            Ok(line) => match line.trim_start_matches("[log] ").strip_prefix("REPORT ") {
                Some(rest) => {
                    return serde_json::from_str(rest)
                        .unwrap_or_else(|e| panic!("bad JSON {rest}: {e}"));
                }
                None => seen.push(line),
            },
            Err(_) => panic!("timed out waiting for REPORT; logs: {seen:#?}"),
        }
    }
}

fn run_report(script: &str) -> Value {
    let (_realm, rx) = run_realm(script.to_string());
    wait_report(&rx)
}

fn tls_fixtures_js() -> String {
    serde_json::json!({
        "ca": CA,
        "serverCert": SERVER_CERT,
        "serverKey": SERVER_KEY,
        "clientCert": CLIENT_CERT,
        "clientKey": CLIENT_KEY,
        "rsaCert": RSA_CERT,
        "rsaKey": RSA_KEY,
    })
    .to_string()
}

struct TestServer {
    port: u16,
    shutdown: Option<tokio::sync::oneshot::Sender<()>>,
    _runtime: tokio::runtime::Runtime,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
    }
}

#[derive(Clone, Default)]
struct ServerCounters {
    large_bytes_sent: Arc<AtomicUsize>,
    saw_client_cancel: Arc<AtomicBool>,
    bidi_seen_before_eos: Arc<AtomicBool>,
}

async fn handle_request(
    mut req: http::Request<h2::RecvStream>,
    mut respond: h2::server::SendResponse<Bytes>,
    counters: ServerCounters,
) {
    let path = req.uri().path().to_string();
    let method = req.method().as_str().to_string();
    match path.as_str() {
        "/echo" => {
            let mut body = Vec::new();
            let recv = req.body_mut();
            let mut fc = recv.flow_control().clone();
            while let Some(Ok(chunk)) = recv.data().await {
                let _ = fc.release_capacity(chunk.len());
                body.extend_from_slice(&chunk);
            }
            let x_req = req
                .headers()
                .get("x-req")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();
            let payload = serde_json::json!({
                "method": method,
                "path": req.uri().path_and_query().map(|p| p.as_str()).unwrap_or("/"),
                "authority": req.uri().authority().map(|a| a.as_str()).unwrap_or(""),
                "xReq": x_req,
                "body": String::from_utf8_lossy(&body),
            })
            .to_string();
            let mut resp = Response::builder()
                .status(StatusCode::OK)
                .header("content-type", "application/json")
                .header("x-reply", "yes")
                .body(())
                .unwrap();
            resp.headers_mut()
                .append("set-cookie", HeaderValue::from_static("a=1"));
            resp.headers_mut()
                .append("set-cookie", HeaderValue::from_static("b=2"));
            let mut send = respond.send_response(resp, false).expect("send echo head");
            send.send_data(Bytes::from(payload), true)
                .expect("send echo body");
        }
        "/head" => {
            let resp = Response::builder()
                .status(StatusCode::NO_CONTENT)
                .body(())
                .unwrap();
            let _ = respond.send_response(resp, true);
        }
        "/bidi" => {
            let resp = Response::builder()
                .status(StatusCode::OK)
                .header("content-type", "text/plain")
                .body(())
                .unwrap();
            let Ok(mut send) = respond.send_response(resp, false) else {
                return;
            };
            let recv = req.body_mut();
            let mut fc = recv.flow_control().clone();
            let mut count = 0usize;
            while let Some(Ok(chunk)) = recv.data().await {
                if !chunk.is_empty() {
                    let _ = fc.release_capacity(chunk.len());
                    count += 1;
                    if count == 1 {
                        counters
                            .bidi_seen_before_eos
                            .store(!recv.is_end_stream(), Ordering::SeqCst);
                    }
                    let mut out = b"echo:".to_vec();
                    out.extend_from_slice(&chunk);
                    if send.send_data(Bytes::from(out), false).is_err() {
                        return;
                    }
                }
            }
            let _ = send.send_data(Bytes::new(), true);
        }
        "/trailers" => {
            let resp = Response::builder()
                .status(StatusCode::OK)
                .header("content-type", "application/grpc")
                .body(())
                .unwrap();
            let mut send = respond.send_response(resp, false).expect("trailers head");
            send.send_data(Bytes::from_static(b"grpc-body"), false)
                .expect("trailers body");
            let mut trailers = HeaderMap::new();
            trailers.insert("grpc-status", HeaderValue::from_static("0"));
            trailers.insert("grpc-message", HeaderValue::from_static("ok"));
            send.send_trailers(trailers).expect("send trailers");
        }
        "/trailers-only" => {
            let resp = Response::builder()
                .status(StatusCode::OK)
                .header("content-type", "application/grpc")
                .body(())
                .unwrap();
            let mut send = respond
                .send_response(resp, false)
                .expect("trailers-only head");
            let mut trailers = HeaderMap::new();
            trailers.insert("grpc-status", HeaderValue::from_static("0"));
            trailers.insert("grpc-message", HeaderValue::from_static("empty"));
            send.send_trailers(trailers).expect("send trailers-only");
        }
        "/large" => {
            let resp = Response::builder()
                .status(StatusCode::OK)
                .body(())
                .unwrap();
            let Ok(mut send) = respond.send_response(resp, false) else {
                return;
            };
            let total = 512 * 1024usize;
            let chunk_size = 16 * 1024usize;
            let mut sent = 0usize;
            while sent < total {
                let want = chunk_size.min(total - sent);
                send.reserve_capacity(want);
                let cap = std::future::poll_fn(|cx| send.poll_capacity(cx)).await;
                let Some(Ok(avail)) = cap else {
                    break;
                };
                let n = avail.min(want);
                let byte = b'A' + ((sent / chunk_size) % 26) as u8;
                let buf = Bytes::from(vec![byte; n]);
                sent += n;
                let eos = sent == total;
                if send.send_data(buf, eos).is_err() {
                    break;
                }
                counters.large_bytes_sent.fetch_add(n, Ordering::SeqCst);
            }
        }
        "/cancel-me" => {
            let resp = Response::builder()
                .status(StatusCode::OK)
                .body(())
                .unwrap();
            let Ok(mut send) = respond.send_response(resp, false) else {
                return;
            };
            let _ = send.send_data(Bytes::from_static(b"first"), false);
            if let Ok(reason) = std::future::poll_fn(|cx| send.poll_reset(cx)).await
                && reason == Reason::CANCEL
            {
                counters.saw_client_cancel.store(true, Ordering::SeqCst);
            }
        }
        "/rst-mid" => {
            let resp = Response::builder()
                .status(StatusCode::OK)
                .body(())
                .unwrap();
            let Ok(mut send) = respond.send_response(resp, false) else {
                return;
            };
            let _ = send.send_data(Bytes::from_static(b"part1"), false);
            tokio::time::sleep(Duration::from_millis(30)).await;
            send.send_reset(Reason::INTERNAL_ERROR);
        }
        "/rst-refused" => {
            respond.send_reset(Reason::REFUSED_STREAM);
        }
        "/goaway" => {
            let resp = Response::builder()
                .status(StatusCode::OK)
                .body(())
                .unwrap();
            let _ = respond.send_response(resp, true);
        }
        _ => {
            let resp = Response::builder()
                .status(StatusCode::NOT_FOUND)
                .body(())
                .unwrap();
            let _ = respond.send_response(resp, true);
        }
    }
}

async fn serve_h2_conn<T>(mut conn: server::Connection<T, Bytes>, counters: ServerCounters)
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let mut goaway_at: Option<std::pin::Pin<Box<tokio::time::Sleep>>> = None;
    loop {
        tokio::select! {
            _ = async {
                if let Some(sleep) = goaway_at.as_mut() {
                    sleep.await;
                }
            }, if goaway_at.is_some() => {
                goaway_at = None;
                conn.abrupt_shutdown(Reason::ENHANCE_YOUR_CALM);
            }
            next = conn.accept() => {
                let Some(Ok((req, respond))) = next else {
                    break;
                };
                let is_goaway = req.uri().path() == "/goaway";
                tokio::spawn(handle_request(req, respond, counters.clone()));
                if is_goaway && goaway_at.is_none() {
                    goaway_at = Some(Box::pin(tokio::time::sleep(Duration::from_millis(50))));
                }
            }
        }
    }
}

fn spawn_h2_server(acceptor: Option<TlsAcceptor>, counters: ServerCounters) -> TestServer {
    let rt = test_runtime();
    let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let (port_tx, port_rx) = mpsc::channel();
    rt.spawn(async move {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let port = listener.local_addr().expect("local_addr").port();
        let _ = port_tx.send(port);
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => break,
                accepted = listener.accept() => {
                    let Ok((tcp, _)) = accepted else { break };
                    let _ = tcp.set_nodelay(true);
                    let acceptor = acceptor.clone();
                    let counters = counters.clone();
                    tokio::spawn(async move {
                        if let Some(acceptor) = acceptor {
                            let Ok(tls) = acceptor.accept(tcp).await else { return };
                            let Ok(conn) = server::handshake(tls).await else { return };
                            serve_h2_conn(conn, counters).await;
                        } else {
                            let Ok(conn) = server::handshake(tcp).await else { return };
                            serve_h2_conn(conn, counters).await;
                        }
                    });
                }
            }
        }
    });
    let port = port_rx.recv_timeout(Duration::from_secs(5)).expect("port");
    TestServer {
        port,
        shutdown: Some(shutdown_tx),
        _runtime: rt,
    }
}

#[test]
fn module_surface_and_05_http2_probe() {
    let seen = run_report(
        r#"
import http2, { connect, constants, ClientHttp2Session, ClientHttp2Stream, sensitiveHeaders, getDefaultSettings } from "node:http2";
import bare from "http2";
import { createRequire, builtinModules, isBuiltin } from "node:module";

const req = createRequire(import.meta.url);
const cjsNode = req("node:http2");
const cjsBare = req("http2");

console.log("REPORT " + JSON.stringify({
  hasConnect: typeof http2.connect === "function",
  sameBare: bare.connect === connect,
  sameCjs: cjsNode.connect === connect && cjsBare.connect === connect,
  inBuiltins: builtinModules.includes("http2"),
  isBuiltinNode: isBuiltin("node:http2"),
  isBuiltinBare: isBuiltin("http2"),
  pseudo: [
    constants.HTTP2_HEADER_METHOD,
    constants.HTTP2_HEADER_PATH,
    constants.HTTP2_HEADER_SCHEME,
    constants.HTTP2_HEADER_AUTHORITY,
    constants.HTTP2_HEADER_STATUS,
  ],
  codes: [
    constants.NGHTTP2_NO_ERROR,
    constants.NGHTTP2_CANCEL,
    constants.NGHTTP2_REFUSED_STREAM,
    constants.NGHTTP2_INTERNAL_ERROR,
  ],
  hasClasses: typeof ClientHttp2Session === "function" && typeof ClientHttp2Stream === "function",
  hasSym: typeof sensitiveHeaders === "symbol",
  defaultWindow: getDefaultSettings().initialWindowSize,
}));
"#,
    );
    assert_eq!(seen["hasConnect"], true, "{seen}");
    assert_eq!(seen["sameBare"], true, "{seen}");
    assert_eq!(seen["sameCjs"], true, "{seen}");
    assert_eq!(seen["inBuiltins"], true, "{seen}");
    assert_eq!(seen["isBuiltinNode"], true, "{seen}");
    assert_eq!(seen["isBuiltinBare"], true, "{seen}");
    assert_eq!(
        seen["pseudo"],
        serde_json::json!([":method", ":path", ":scheme", ":authority", ":status"]),
        "{seen}"
    );
    assert_eq!(seen["codes"], serde_json::json!([0, 8, 7, 2]), "{seen}");
    assert_eq!(seen["hasClasses"], true, "{seen}");
    assert_eq!(seen["hasSym"], true, "{seen}");
    assert_eq!(seen["defaultWindow"], 65535, "{seen}");
}

#[test]
fn basic_get_post_headers_h2c_and_tls_alpn() {
    let h2c = spawn_h2_server(None, ServerCounters::default());
    let tls_srv = spawn_h2_server(
        Some(tls_acceptor(
            &tls::ServerOptions {
                cert: SERVER_CERT.into(),
                key: SERVER_KEY.into(),
                ca: Some(CA.into()),
                request_cert: false,
                reject_unauthorized: false,
            },
            vec![b"h2".to_vec()],
        )),
        ServerCounters::default(),
    );
    let rsa_srv = spawn_h2_server(
        Some(tls_acceptor(
            &tls::ServerOptions {
                cert: RSA_CERT.into(),
                key: RSA_KEY.into(),
                ..Default::default()
            },
            vec![b"h2".to_vec()],
        )),
        ServerCounters::default(),
    );
    let mtls_srv = spawn_h2_server(
        Some(tls_acceptor(
            &tls::ServerOptions {
                cert: SERVER_CERT.into(),
                key: SERVER_KEY.into(),
                ca: Some(CA.into()),
                request_cert: true,
                reject_unauthorized: true,
            },
            vec![b"h2".to_vec()],
        )),
        ServerCounters::default(),
    );

    let script = format!(
        r#"
import http2 from "node:http2";
import {{ Buffer }} from "node:buffer";

const TLS = {tls};
const {{ constants }} = http2;

function doReq(session, headers, options, body) {{
  return new Promise((resolve, reject) => {{
    const s = session.request(headers, options);
    const meta = {{
      writableEndedInitial: s.writableEnded,
      sentHeaders: s.sentHeaders,
      status: null,
      statusType: null,
      flags: null,
      cookies: null,
      reply: null,
      body: "",
    }};
    s.on("response", (h, flags) => {{
      meta.status = h[":status"];
      meta.statusType = typeof h[":status"];
      meta.flags = flags;
      meta.cookies = h["set-cookie"];
      meta.reply = h["x-reply"];
    }});
    s.on("data", (d) => {{ meta.body += d.toString("utf8"); }});
    s.on("error", reject);
    s.on("close", () => resolve(meta));
    if (body !== undefined) s.end(body);
  }});
}}

function tryConnect(url, opts) {{
  return new Promise((resolve) => {{
    let settled = false;
    let reqOk = false;
    const done = (res) => {{
      if (settled) return;
      settled = true;
      resolve(res);
    }};
    const sess = http2.connect(url, opts);
    sess.once("connect", async (s) => {{
      const alpn = s.alpnProtocol;
      try {{
        const res = await doReq(s, {{ ":method": "HEAD", ":path": "/head" }});
        if (res.status !== 204) throw new Error("unexpected status " + res.status);
        reqOk = true;
        s.close(() => done({{ ok: true, alpn }}));
      }} catch (err) {{
        s.destroy();
        done({{ ok: false, error: String(err.message || err) }});
      }}
    }});
    sess.on("error", (err) => {{
      done({{ ok: false, error: String(err.message || err) }});
    }});
    sess.once("close", () => {{
      if (!reqOk) done({{ ok: false, error: "closed before response" }});
    }});
  }});
}}

(async () => {{
  const c1 = http2.connect("http://127.0.0.1:{h2c_port}");
  const c1Alpn = await new Promise((r) => c1.once("connect", () => r(c1.alpnProtocol)));
  const getRes = await doReq(c1, {{ ":path": "/echo?a=1", "X-Req": "one" }});
  const postRes = await doReq(c1, {{ ":method": "POST", ":path": "/echo", "x-req": "two" }}, undefined, "hello-h2c");
  const headRes = await doReq(c1, {{ ":method": "HEAD", ":path": "/head" }});
  const delRes = await doReq(c1, {{ ":method": "DELETE", ":path": "/head" }});
  const optRes = await doReq(c1, {{ ":method": "OPTIONS", ":path": "/head" }});
  const putStream = c1.request({{ ":method": "PUT", ":path": "/head" }});
  const putEnded = putStream.writableEnded;
  putStream.end();
  await new Promise((r) => putStream.once("close", r));
  const patchStream = c1.request({{ ":method": "PATCH", ":path": "/head" }});
  const patchEnded = patchStream.writableEnded;
  patchStream.end();
  await new Promise((r) => patchStream.once("close", r));
  const explicitFalse = c1.request({{ ":method": "GET", ":path": "/echo" }}, {{ endStream: false }});
  const explicitFalseEnded = explicitFalse.writableEnded;
  explicitFalse.resume();
  explicitFalse.end("from-get");
  await new Promise((r) => explicitFalse.once("close", r));
  await new Promise((r) => c1.close(r));

  const c2 = http2.connect("https://127.0.0.1:{tls_port}", {{ ca: TLS.ca, servername: "localhost" }});
  const c2Alpn = await new Promise((r) => c2.once("connect", () => r(c2.alpnProtocol)));
  const tlsPost = await doReq(c2, {{ ":method": "POST", ":path": "/echo", "x-req": "tls" }}, undefined, Buffer.from("hello-tls"));
  await new Promise((r) => c2.close(r));

  const rsaInsecure = await tryConnect("https://127.0.0.1:{rsa_port}", {{ rejectUnauthorized: false }});
  const rsaVerified = await tryConnect("https://127.0.0.1:{rsa_port}", {{}});
  const mtlsOk = await tryConnect("https://127.0.0.1:{mtls_port}", {{ ca: TLS.ca, servername: "localhost", cert: TLS.clientCert, key: TLS.clientKey }});
  const mtlsFail = await tryConnect("https://127.0.0.1:{mtls_port}", {{ ca: TLS.ca, servername: "localhost" }});
  const wrongSni = await tryConnect("https://127.0.0.1:{tls_port}", {{ ca: TLS.ca, servername: "wrong.example" }});

  console.log("REPORT " + JSON.stringify({{
    c1Alpn,
    getRes,
    postRes,
    endDefaults: {{
      get: getRes.writableEndedInitial,
      post: postRes.writableEndedInitial,
      head: headRes.writableEndedInitial,
      del: delRes.writableEndedInitial,
      opt: optRes.writableEndedInitial,
      put: putEnded,
      patch: patchEnded,
      explicitFalse: explicitFalseEnded,
    }},
    c2Alpn,
    tlsPost,
    rsaInsecure,
    rsaVerified,
    mtlsOk,
    mtlsFail,
    wrongSni,
    flagHeaders: constants.NGHTTP2_FLAG_END_HEADERS,
  }}));
}})();
"#,
        tls = tls_fixtures_js(),
        h2c_port = h2c.port,
        tls_port = tls_srv.port,
        rsa_port = rsa_srv.port,
        mtls_port = mtls_srv.port,
    );
    let seen = run_report(&script);
    assert_eq!(seen["c1Alpn"], "h2c", "{seen}");
    assert_eq!(seen["getRes"]["status"], 200, "{seen}");
    assert_eq!(seen["getRes"]["statusType"], "number", "{seen}");
    assert_eq!(seen["getRes"]["cookies"], serde_json::json!(["a=1", "b=2"]), "{seen}");
    assert_eq!(seen["getRes"]["reply"], "yes", "{seen}");
    let get_body: Value = serde_json::from_str(seen["getRes"]["body"].as_str().unwrap()).unwrap();
    assert_eq!(get_body["method"], "GET");
    assert_eq!(get_body["path"], "/echo?a=1");
    assert_eq!(get_body["xReq"], "one");

    let post_body: Value = serde_json::from_str(seen["postRes"]["body"].as_str().unwrap()).unwrap();
    assert_eq!(post_body["method"], "POST");
    assert_eq!(post_body["body"], "hello-h2c");
    assert_eq!(post_body["xReq"], "two");

    assert_eq!(
        seen["endDefaults"],
        serde_json::json!({
            "get": true,
            "post": false,
            "head": true,
            "del": true,
            "opt": true,
            "put": false,
            "patch": false,
            "explicitFalse": false,
        }),
        "{seen}"
    );
    assert_eq!(seen["c2Alpn"], "h2", "{seen}");
    let tls_body: Value = serde_json::from_str(seen["tlsPost"]["body"].as_str().unwrap()).unwrap();
    assert_eq!(tls_body["body"], "hello-tls");
    assert_eq!(seen["rsaInsecure"]["ok"], true, "{seen}");
    assert_eq!(seen["rsaInsecure"]["alpn"], "h2", "{seen}");
    assert_eq!(seen["rsaVerified"]["ok"], false, "{seen}");
    assert_eq!(seen["mtlsOk"]["ok"], true, "{seen}");
    assert_eq!(seen["mtlsFail"]["ok"], false, "{seen}");
    assert_eq!(seen["wrongSni"]["ok"], false, "{seen}");
}

#[test]
fn true_bidirectional_streaming_before_end() {
    let h2c_counters = ServerCounters::default();
    let tls_counters = ServerCounters::default();
    let h2c = spawn_h2_server(None, h2c_counters.clone());
    let tls_srv = spawn_h2_server(
        Some(tls_acceptor(
            &tls::ServerOptions {
                cert: SERVER_CERT.into(),
                key: SERVER_KEY.into(),
                ..Default::default()
            },
            vec![b"h2".to_vec()],
        )),
        tls_counters.clone(),
    );

    let script = format!(
        r#"
import http2 from "node:http2";
const TLS = {tls};

async function runBidi(url, opts) {{
  const session = http2.connect(url, opts);
  const stream = session.request({{ ":method": "POST", ":path": "/bidi" }}, {{ endStream: false }});
  let received = "";
  let gotChunk1BeforeEnd = false;
  let wroteChunk2 = false;
  let ended = false;
  let resolveDone;
  const done = new Promise((r) => {{ resolveDone = r; }});
  stream.on("data", (d) => {{
    received += d.toString("utf8");
    if (!wroteChunk2 && received.includes("echo:chunk-1")) {{
      gotChunk1BeforeEnd = !stream.writableEnded;
      wroteChunk2 = true;
      stream.write("chunk-2");
      stream.end();
    }}
  }});
  stream.on("end", () => {{ ended = true; }});
  stream.on("close", () => resolveDone());
  stream.write("chunk-1");
  await done;
  await new Promise((r) => session.close(r));
  return {{ received, gotChunk1BeforeEnd, wroteChunk2, ended }};
}}

(async () => {{
  const h2cRes = await runBidi("http://127.0.0.1:{h2c_port}", {{}});
  const tlsRes = await runBidi("https://127.0.0.1:{tls_port}", {{ ca: TLS.ca, servername: "localhost" }});
  console.log("REPORT " + JSON.stringify({{ h2cRes, tlsRes }}));
}})();
"#,
        tls = tls_fixtures_js(),
        h2c_port = h2c.port,
        tls_port = tls_srv.port,
    );
    let seen = run_report(&script);
    for key in ["h2cRes", "tlsRes"] {
        assert_eq!(seen[key]["gotChunk1BeforeEnd"], true, "{seen}");
        assert_eq!(seen[key]["wroteChunk2"], true, "{seen}");
        assert_eq!(seen[key]["ended"], true, "{seen}");
        assert_eq!(seen[key]["received"], "echo:chunk-1echo:chunk-2", "{seen}");
    }
    assert!(h2c_counters.bidi_seen_before_eos.load(Ordering::SeqCst));
    assert!(tls_counters.bidi_seen_before_eos.load(Ordering::SeqCst));
}

#[test]
fn response_trailers_grpc_style() {
    let h2c = spawn_h2_server(None, ServerCounters::default());
    let script = format!(
        r#"
import http2 from "node:http2";

(async () => {{
  const session = http2.connect("http://127.0.0.1:{port}");

  const withBody = await new Promise((resolve) => {{
    const s = session.request({{ ":path": "/trailers" }});
    const events = [];
    s.on("response", (h, flags) => events.push(["response", h[":status"], h["content-type"], flags]));
    s.on("data", (d) => events.push(["data", d.toString("utf8")]));
    s.on("trailers", (t, flags) => events.push(["trailers", t["grpc-status"], t["grpc-message"], flags]));
    s.on("end", () => events.push(["end"]));
    s.on("close", () => {{ events.push(["close"]); resolve(events); }});
  }});

  const onlyTrailers = await new Promise((resolve) => {{
    const s = session.request({{ ":path": "/trailers-only" }});
    const events = [];
    s.on("response", (h) => events.push(["response", h[":status"]]));
    s.on("trailers", (t) => events.push(["trailers", t["grpc-status"], t["grpc-message"]]));
    s.on("end", () => events.push(["end"]));
    s.on("close", () => {{ events.push(["close"]); resolve(events); }});
  }});

  await new Promise((r) => session.close(r));
  console.log("REPORT " + JSON.stringify({{ withBody, onlyTrailers }}));
}})();
"#,
        port = h2c.port,
    );
    let seen = run_report(&script);
    assert_eq!(
        seen["withBody"],
        serde_json::json!([
            ["response", 200, "application/grpc", 4],
            ["data", "grpc-body"],
            ["trailers", "0", "ok", 5],
            ["end"],
            ["close"],
        ]),
        "{seen}"
    );
    assert_eq!(
        seen["onlyTrailers"],
        serde_json::json!([
            ["response", 200],
            ["trailers", "0", "empty"],
            ["end"],
            ["close"],
        ]),
        "{seen}"
    );
}

#[test]
fn backpressure_pause_resume_and_async_iter_pipe() {
    let counters = ServerCounters::default();
    let h2c = spawn_h2_server(None, counters.clone());
    let script = format!(
        r#"
import http2 from "node:http2";
import {{ PassThrough }} from "node:stream";

(async () => {{
  const session = http2.connect("http://127.0.0.1:{port}");

  // 1. pause/resume backpressure
  const s = session.request({{ ":path": "/large" }});
  let total = 0;
  let chunks = 0;
  let countWhilePaused = 0;
  let pausedSnapshot = 0;
  await new Promise((resolve) => {{
    s.on("data", (d) => {{
      total += d.byteLength;
      chunks += 1;
      if (chunks === 1) {{
        s.pause();
        pausedSnapshot = chunks;
        setTimeout(() => {{
          countWhilePaused = chunks;
          s.resume();
        }}, 120);
      }}
    }});
    s.on("close", resolve);
  }});

  // 2. for await
  const s2 = session.request({{ ":path": "/echo" }}, {{ endStream: false }});
  s2.end("iter-body");
  let iterText = "";
  for await (const chunk of s2) {{
    iterText += chunk.toString("utf8");
  }}

  // 3. pipe()
  const s3 = session.request({{ ":path": "/echo" }}, {{ endStream: false }});
  s3.end("pipe-body");
  const pt = new PassThrough();
  let pipeText = "";
  await new Promise((resolve) => {{
    pt.on("data", (d) => {{ pipeText += d.toString("utf8"); }});
    pt.on("end", resolve);
    s3.pipe(pt);
  }});

  await new Promise((r) => session.close(r));
  console.log("REPORT " + JSON.stringify({{
    total,
    pausedSnapshot,
    countWhilePaused,
    iterBody: JSON.parse(iterText).body,
    pipeBody: JSON.parse(pipeText).body,
  }}));
}})();
"#,
        port = h2c.port,
    );
    let seen = run_report(&script);
    assert_eq!(seen["pausedSnapshot"], 1, "{seen}");
    assert_eq!(seen["countWhilePaused"], 1, "{seen}");
    assert_eq!(seen["total"], 512 * 1024, "{seen}");
    assert_eq!(seen["iterBody"], "iter-body", "{seen}");
    assert_eq!(seen["pipeBody"], "pipe-body", "{seen}");
    // Confirm the server actually completed sending the full payload after resume.
    assert_eq!(counters.large_bytes_sent.load(Ordering::SeqCst), 512 * 1024);
}

#[test]
fn backpressure_limits_server_bytes_sent_while_paused() {
    let counters = ServerCounters::default();
    let h2c = spawn_h2_server(None, counters.clone());
    let (_realm, rx) = run_realm(format!(
        r#"
import http2 from "node:http2";
const session = http2.connect("http://127.0.0.1:{port}");
const s = session.request({{ ":path": "/large" }});
let gotFirst = false;
s.on("data", () => {{
  if (!gotFirst) {{
    gotFirst = true;
    s.pause();
    console.log("REPORT " + JSON.stringify({{ paused: true }}));
  }}
}});
"#,
        port = h2c.port,
    ));
    let seen = wait_report(&rx);
    assert_eq!(seen["paused"], true);
    std::thread::sleep(Duration::from_millis(120));
    let sent_while_paused = counters.large_bytes_sent.load(Ordering::SeqCst);
    assert!(
        sent_while_paused < 200 * 1024,
        "server sent {sent_while_paused} bytes while client was paused (expected < 204800)"
    );
}

#[test]
fn early_close_client_cancel_and_server_rst_stream() {
    let counters = ServerCounters::default();
    let h2c = spawn_h2_server(None, counters.clone());
    let script = format!(
        r#"
import http2 from "node:http2";
const {{ constants }} = http2;

(async () => {{
  const session = http2.connect("http://127.0.0.1:{port}");

  const cancelRes = await new Promise((resolve) => {{
    const s = session.request({{ ":path": "/cancel-me" }});
    let cbCalled = false;
    let closeEmitted = false;
    let errSeen = false;
    const finish = () => {{
      if (cbCalled && closeEmitted) {{
        resolve({{
          cbCalled,
          errSeen,
          rstCode: s.rstCode,
          closed: s.closed,
          destroyed: s.destroyed,
        }});
      }}
    }};
    s.on("error", () => {{ errSeen = true; }});
    s.on("data", () => {{
      s.close(constants.NGHTTP2_CANCEL, () => {{ cbCalled = true; finish(); }});
    }});
    s.on("close", () => {{ closeEmitted = true; finish(); }});
  }});

  const rstMid = await new Promise((resolve) => {{
    const s = session.request({{ ":method": "POST", ":path": "/rst-mid" }});
    s.write("hello");
    const events = [];
    s.on("aborted", () => events.push(["aborted", s.aborted, s.rstCode]));
    s.on("error", (e) => events.push(["error", e.code, s.rstCode]));
    s.on("close", () => resolve({{
      events,
      aborted: s.aborted,
      closed: s.closed,
      destroyed: s.destroyed,
      rstCode: s.rstCode,
    }}));
  }});

  const rstRefused = await new Promise((resolve) => {{
    const s = session.request({{ ":path": "/rst-refused" }});
    let errCode = null;
    let aborted = false;
    s.on("aborted", () => {{ aborted = true; }});
    s.on("error", (e) => {{ errCode = e.code; }});
    s.on("close", () => resolve({{ aborted, errCode, rstCode: s.rstCode }}));
  }});

  await new Promise((r) => session.close(r));
  console.log("REPORT " + JSON.stringify({{ cancelRes, rstMid, rstRefused }}));
}})();
"#,
        port = h2c.port,
    );
    let seen = run_report(&script);
    assert_eq!(seen["cancelRes"]["cbCalled"], true, "{seen}");
    assert_eq!(seen["cancelRes"]["errSeen"], false, "{seen}");
    assert_eq!(seen["cancelRes"]["rstCode"], 8, "{seen}");
    assert_eq!(seen["cancelRes"]["closed"], true, "{seen}");
    assert_eq!(seen["cancelRes"]["destroyed"], true, "{seen}");

    assert_eq!(seen["rstMid"]["aborted"], true, "{seen}");
    assert_eq!(seen["rstMid"]["closed"], true, "{seen}");
    assert_eq!(seen["rstMid"]["destroyed"], true, "{seen}");
    assert_eq!(seen["rstMid"]["rstCode"], 2, "{seen}");
    let evs = seen["rstMid"]["events"].as_array().unwrap();
    assert_eq!(evs[0][0], "aborted", "{seen}");
    assert_eq!(evs[1][0], "error", "{seen}");
    assert_eq!(evs[1][1], "ERR_HTTP2_STREAM_ERROR", "{seen}");

    assert_eq!(seen["rstRefused"]["aborted"], true, "{seen}");
    assert_eq!(seen["rstRefused"]["errCode"], "ERR_HTTP2_STREAM_ERROR", "{seen}");
    assert_eq!(seen["rstRefused"]["rstCode"], 7, "{seen}");

    let deadline = Instant::now() + Duration::from_secs(2);
    while !counters.saw_client_cancel.load(Ordering::SeqCst) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        counters.saw_client_cancel.load(Ordering::SeqCst),
        "server never observed RST_STREAM(CANCEL)"
    );
}

#[test]
fn session_ping_with_and_without_payload() {
    let h2c = spawn_h2_server(None, ServerCounters::default());
    let script = format!(
        r#"
import http2 from "node:http2";
import {{ Buffer }} from "node:buffer";

(async () => {{
  const session = http2.connect("http://127.0.0.1:{port}");
  const p1 = new Promise((r) => session.ping(Buffer.from("12345678"), (err, dur, payload) => {{
    r({{ err, durType: typeof dur, durNonNeg: dur >= 0, payload: payload.toString("utf8"), isBuf: Buffer.isBuffer(payload) }});
  }}));
  const p2 = new Promise((r) => session.ping((err, dur, payload) => {{
    r({{ err, durType: typeof dur, len: payload.byteLength, isBuf: Buffer.isBuffer(payload) }});
  }}));
  const [r1, r2] = await Promise.all([p1, p2]);
  let badCode = null;
  try {{
    session.ping(Buffer.from("short"), () => {{}});
  }} catch (e) {{
    badCode = e.code;
  }}
  await new Promise((r) => session.close(r));
  console.log("REPORT " + JSON.stringify({{ r1, r2, badCode }}));
}})();
"#,
        port = h2c.port,
    );
    let seen = run_report(&script);
    assert!(seen["r1"]["err"].is_null(), "{seen}");
    assert_eq!(seen["r1"]["durType"], "number", "{seen}");
    assert_eq!(seen["r1"]["durNonNeg"], true, "{seen}");
    assert_eq!(seen["r1"]["payload"], "12345678", "{seen}");
    assert_eq!(seen["r1"]["isBuf"], true, "{seen}");

    assert!(seen["r2"]["err"].is_null(), "{seen}");
    assert_eq!(seen["r2"]["durType"], "number", "{seen}");
    assert_eq!(seen["r2"]["len"], 8, "{seen}");
    assert_eq!(seen["r2"]["isBuf"], true, "{seen}");
    assert_eq!(seen["badCode"], "ERR_HTTP2_PING_LENGTH", "{seen}");
}

fn assert_clean_exit(script: &str) {
    let (tx, rx) = mpsc::channel();
    let code = script.to_string();
    std::thread::spawn(move || {
        let mut driver = entry::realm(Host::capture(), "").expect("realm");
        entry::evaluate_named(&mut driver, "exit.mjs", &code).expect("eval");
        let res = driver.run_until_idle_blocking();
        let rejected = driver.take_rejections();
        let _ = tx.send((res, rejected));
    });
    let (res, rejected) = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("event loop hung instead of exiting cleanly");
    assert!(res.is_ok(), "loop error: {res:?}");
    assert!(rejected.is_empty(), "unhandled rejections: {rejected:?}");
}

#[test]
fn session_close_destroy_unref_clean_event_loop_exit() {
    let h2c = spawn_h2_server(None, ServerCounters::default());
    assert_clean_exit(&format!(
        r#"
import http2 from "node:http2";
const s = http2.connect("http://127.0.0.1:{port}");
s.once("connect", () => s.close());
"#,
        port = h2c.port
    ));
    assert_clean_exit(&format!(
        r#"
import http2 from "node:http2";
const s = http2.connect("http://127.0.0.1:{port}");
const req = s.request({{ ":path": "/cancel-me" }});
req.on("data", () => s.destroy());
"#,
        port = h2c.port
    ));
    assert_clean_exit(&format!(
        r#"
import http2 from "node:http2";
const s = http2.connect("http://127.0.0.1:{port}");
s.unref();
"#,
        port = h2c.port
    ));
}

#[test]
fn server_goaway_emits_goaway_and_closes() {
    let h2c = spawn_h2_server(None, ServerCounters::default());
    let tls_srv = spawn_h2_server(
        Some(tls_acceptor(
            &tls::ServerOptions {
                cert: SERVER_CERT.into(),
                key: SERVER_KEY.into(),
                ..Default::default()
            },
            vec![b"h2".to_vec()],
        )),
        ServerCounters::default(),
    );
    let script = format!(
        r#"
import http2 from "node:http2";
const {{ constants }} = http2;
const TLS = {tls};

async function runGoaway(url, opts) {{
  const session = http2.connect(url, opts);
  let goawayCode = null;
  let sessionError = null;
  let closed = false;
  session.on("error", (err) => {{ sessionError = String(err && err.message ? err.message : err); }});
  session.on("goaway", (code) => {{ goawayCode = code; }});
  const done = new Promise((r) => session.once("close", () => {{ closed = true; r(); }}));
  const req = session.request({{ ":path": "/goaway" }});
  req.on("error", () => {{}});
  req.on("data", () => {{}});
  await done;
  return {{
    goawayCode,
    expectedCode: constants.NGHTTP2_ENHANCE_YOUR_CALM,
    sessionError,
    closed,
    sessionClosed: session.closed,
    sessionDestroyed: session.destroyed,
  }};
}}

(async () => {{
  const h2cRes = await runGoaway("http://127.0.0.1:{h2c_port}", {{}});
  const tlsRes = await runGoaway("https://127.0.0.1:{tls_port}", {{ ca: TLS.ca, servername: "localhost" }});
  console.log("REPORT " + JSON.stringify({{ h2cRes, tlsRes }}));
}})();
"#,
        tls = tls_fixtures_js(),
        h2c_port = h2c.port,
        tls_port = tls_srv.port,
    );
    let seen = run_report(&script);
    for key in ["h2cRes", "tlsRes"] {
        assert_eq!(seen[key]["goawayCode"], seen[key]["expectedCode"], "{seen}");
        assert_eq!(seen[key]["closed"], true, "{seen}");
        assert_eq!(seen[key]["sessionClosed"], true, "{seen}");
        assert_eq!(seen[key]["sessionDestroyed"], true, "{seen}");
    }
}
