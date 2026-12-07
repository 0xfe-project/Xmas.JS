//! node:http: Node's server shape, on trillium's HTTP/1.1 machinery, on the realm's own thread.
//!
//! The parsing, framing, keep-alive, pipelining and 100-continue are trillium's (host/server.rs
//! explains why the connections live on this thread at all). This file is the part Node code
//! expects around them: createServer(listener), IncomingMessage with a body, ServerResponse with
//! writeHead/write/end, and address().
//!
//! A request is a direct call into the realm: the connection future posts an event, the loop
//! answers it with the engine in hand, and the handler's socket writes come back through the same
//! slot the serve module uses. Nothing here is Send and nothing hops threads.
//!
//! node:https's server is this one with TLS in front: `__https_configure` gives a server id a
//! rustls configuration (host/tls.rs), and every connection that server accepts is handshaken
//! before trillium reads a byte of it. Everything after the handshake is the same code.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_lite::future;
use quickjs_oxide::engine::api::core::{
    CallableRef, Context, FromJs, IntoJs, PromiseCapability, RuntimeError, Scope, Value,
};
use trillium::{Conn, Transport};
use trillium_http::{Body, HttpConfig, HttpContext};
use trillium_rustls::RustlsServerTransport;
use trillium_rustls::futures_rustls::TlsAcceptor;
use trillium_smol::SmolTransport;

use crate::driver::Driver;
use crate::host::bridge::{Bridge, Event, Request as Incoming};
use crate::host::net::{Net, TcpListener};
use crate::host::pending::{Job, Payload};
use crate::host::server::{self as slots, Answer, AnswerBody};
use crate::host::tls::{self, ServerOptions};
use crate::modules::bytes;

const PRELUDE: &str = include_str!("../../js/http.js");

/// A request body larger than this is refused instead of read into memory. A handler sees the
/// whole body at once, so the cap is what keeps that promise affordable.
const MAX_BODY: usize = 128 * 1024 * 1024;

/// How long a TLS client has to finish its handshake before the connection is dropped, so a peer
/// that connects and says nothing does not hold a future open forever.
const HANDSHAKE_WITHIN: Duration = Duration::from_secs(10);

/// How long a handler may take before its connection is answered with 504. A streaming answer
/// settles its head at once, so this only bounds handlers that never answer at all.
const ANSWER_WITHIN: Duration = Duration::from_secs(60);

/// The servers this realm is listening on, by the id the JS side named them.
#[derive(Default)]
struct State {
    /// The realm's next server id comes from JS, so nothing is allocated here twice.
    servers: RefCell<BTreeMap<u64, smol::channel::Sender<Option<Job>>>>,
    /// The TLS configuration of each https server, by the same id. A server with none is plain.
    tls: RefCell<BTreeMap<u64, TlsAcceptor>>,
}

pub fn install(driver: &mut Driver) -> Result<(), String> {
    let global = driver
        .context()
        .global_object()
        .map_err(|error| format!("global: {error}"))?;

    let state = Rc::new(State::default());

    // __http_listen(id, hostname, port) -> the port the listener actually got.
    {
        let state = Rc::clone(&state);
        let bridge = driver.host.bridge.clone();
        let realm_slots = Rc::clone(&driver.server);
        driver
            .context()
            .define_function(
                &global,
                "__http_listen",
                3,
                move |scope: &mut Scope<'_>,
                      id: f64,
                      hostname: String,
                      port: f64|
                      -> Result<Value, RuntimeError> {
                    let id = id as u64;
                    let address = format!("{hostname}:{}", port as u16);
                    // Binding here rather than in a task is what lets listen() report a port and
                    // report EADDRINUSE as an error, the way Node's callback does.
                    let listener = Net.listen(&address).map_err(|error| {
                        super::throw(scope, &format!("listen {address}: {error}"))
                    })?;
                    let bound = listener
                        .local_addr()
                        .map(|address| address.port())
                        .unwrap_or(port as u16);

                    let (stop, stopped) = smol::channel::bounded::<Option<Job>>(1);
                    state.servers.borrow_mut().insert(id, stop);
                    let context = Arc::new(HttpContext::new().with_config(
                        HttpConfig::default().with_received_body_max_len(128 * 1024 * 1024),
                    ));
                    let acceptor = state.tls.borrow().get(&id).cloned();
                    bridge.spawn(accept(
                        listener,
                        id,
                        acceptor,
                        context,
                        bridge.clone(),
                        Rc::clone(&realm_slots),
                        stopped,
                    ));
                    (bound as f64).into_js(scope)
                },
            )
            .map_err(|error| format!("__http_listen: {error}"))?;
    }

    // __https_configure(id, key, cert, ca, requestCert, rejectUnauthorized): make server `id` a TLS
    // one. Called from the https.Server constructor, so a key or certificate that cannot be used is
    // an exception there and not a handshake that fails later.
    {
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__https_configure",
                6,
                move |scope: &mut Scope<'_>,
                      id: f64,
                      key: String,
                      cert: String,
                      ca: String,
                      request_cert: bool,
                      reject_unauthorized: bool|
                      -> Result<Value, RuntimeError> {
                    let options = ServerOptions {
                        key,
                        cert,
                        ca: Some(ca).filter(|ca| !ca.is_empty()),
                        request_cert,
                        reject_unauthorized,
                    };
                    let config = tls::server_config(&options)
                        .map_err(|error| super::throw(scope, &format!("node:https: {error}")))?;
                    state
                        .tls
                        .borrow_mut()
                        .insert(id as u64, TlsAcceptor::from(config));
                    Ok(Value::Undefined)
                },
            )
            .map_err(|error| format!("__https_configure: {error}"))?;
    }

    // __http_close(id): stop taking new connections, returning a Promise that resolves once the
    // accept loop drops the listener. Connections already open finish on their own.
    {
        let state = Rc::clone(&state);
        let pending = driver.host.pending.clone();
        driver
            .context()
            .define_function(
                &global,
                "__http_close",
                1,
                move |scope: &mut Scope<'_>, id: f64| -> Result<Value, RuntimeError> {
                    let Some(stop) = state.servers.borrow_mut().remove(&(id as u64)) else {
                        return Ok(Value::Undefined);
                    };
                    let capability: PromiseCapability = scope.new_promise()?;
                    let promise = capability.promise.clone();
                    let job = pending.park(Box::new(move |context: &mut Context, _reply| {
                        let _ = capability.resolve(context, Value::Undefined);
                    }));
                    if let Err(error) = stop.try_send(Some(job))
                        && let Some(job) = error.into_inner()
                    {
                        job.finish(Ok(Payload::Text(String::new())));
                    }
                    Ok(Value::Object(promise))
                },
            )
            .map_err(|error| format!("__http_close: {error}"))?;
    }

    // The whole answer at once: the head, and a body trillium frames with its length.
    {
        let realm_slots = Rc::clone(&driver.server);
        driver
            .context()
            .define_function(
                &global,
                "__http_respond",
                5,
                move |scope: &mut Scope<'_>,
                      id: f64,
                      status: f64,
                      status_text: String,
                      headers: String,
                      body: Value|
                      -> Result<Value, RuntimeError> {
                    let body = match body {
                        Value::Undefined | Value::Null => Vec::new(),
                        other => bytes::take(scope, &other)?,
                    };
                    let answer = Answer {
                        status: status as u16,
                        status_text,
                        headers,
                        body: AnswerBody::Bytes(body),
                    };
                    Ok(Value::Bool(realm_slots.settle(id as u64, Ok(answer))))
                },
            )
            .map_err(|error| format!("__http_respond: {error}"))?;
    }

    // The head now, the body as the handler writes it (server-sent events).
    {
        let realm_slots = Rc::clone(&driver.server);
        driver
            .context()
            .define_function(
                &global,
                "__http_stream",
                4,
                move |_scope: &mut Scope<'_>,
                      id: f64,
                      status: f64,
                      status_text: String,
                      headers: String|
                      -> Result<Value, RuntimeError> {
                    let id = id as u64;
                    let (_, reader) = realm_slots.open_stream_nowait(id);
                    let answer = Answer {
                        status: status as u16,
                        status_text,
                        headers,
                        body: AnswerBody::Stream(reader),
                    };
                    Ok(Value::Bool(realm_slots.settle(id, Ok(answer))))
                },
            )
            .map_err(|error| format!("__http_stream: {error}"))?;
    }

    // One chunk of a streaming body. res.write() is not allowed to wait, so the queue grows.
    {
        let realm_slots = Rc::clone(&driver.server);
        driver
            .context()
            .define_function(
                &global,
                "__http_chunk",
                2,
                move |scope: &mut Scope<'_>,
                      id: f64,
                      chunk: Value|
                      -> Result<Value, RuntimeError> {
                    let id = id as u64;
                    let bytes = bytes::take(scope, &chunk)?;
                    match realm_slots.stream(id) {
                        Some(sender) => Ok(Value::Bool(sender.try_send(bytes).is_ok())),
                        None => Ok(Value::Bool(false)),
                    }
                },
            )
            .map_err(|error| format!("__http_chunk: {error}"))?;
    }

    // The end of a streaming body: dropping the sender is what the reader sees as the end.
    {
        let realm_slots = Rc::clone(&driver.server);
        driver
            .context()
            .define_function(
                &global,
                "__http_end",
                1,
                move |_scope: &mut Scope<'_>, id: f64| -> Result<Value, RuntimeError> {
                    realm_slots.end_stream(id as u64);
                    Ok(Value::Undefined)
                },
            )
            .map_err(|error| format!("__http_end: {error}"))?;
    }

    // The handler gave up on a request nobody is listening for any more.
    {
        let realm_slots = Rc::clone(&driver.server);
        driver
            .context()
            .define_function(
                &global,
                "__http_forget",
                1,
                move |_scope: &mut Scope<'_>, id: f64| -> Result<Value, RuntimeError> {
                    realm_slots.close(id as u64);
                    Ok(Value::Undefined)
                },
            )
            .map_err(|error| format!("__http_forget: {error}"))?;
    }

    driver
        .context()
        .eval(PRELUDE)
        .map_err(|error| format!("http prelude: {error}"))?;

    // Keep the dispatcher instead of looking it up by name for every request.
    let dispatch = driver
        .context()
        .eval("__http_dispatch")
        .map_err(|error| format!("__http_dispatch: {error}"))?;
    let dispatch = CallableRef::from_js(driver.context(), dispatch)
        .map_err(|error| format!("__http_dispatch: {error}"))?;
    driver.host.bridge.set_http(dispatch);

    let module = driver
        .context()
        .eval("__http_module")
        .map_err(|error| format!("__http_module: {error}"))?;
    let exports = super::collect(
        driver,
        &module,
        &[
            "createServer",
            "Server",
            "IncomingMessage",
            "ServerResponse",
            "request",
            "get",
            "ClientRequest",
            "STATUS_CODES",
            "METHODS",
            // A default export, so `import http from "node:http"` resolves the way it does in Node.
            "default",
        ],
    )?;
    super::define_with_alias(driver, "http", exports)
}

/// Take connections for one server until it is closed. Every connection is another future here,
/// so a server costs one accept loop and nothing else.
async fn accept(
    listener: TcpListener,
    server: u64,
    acceptor: Option<TlsAcceptor>,
    context: Arc<HttpContext>,
    bridge: Bridge,
    realm_slots: Rc<slots::State>,
    stopped: smol::channel::Receiver<Option<Job>>,
) {
    loop {
        let accepted = future::or(
            async {
                let job = stopped.recv().await.ok().flatten();
                Err(job)
            },
            async { Ok(listener.accept().await) },
        )
        .await;
        let accepted = match accepted {
            Ok(accepted) => accepted,
            Err(job) => {
                drop(listener);
                if let Some(job) = job {
                    job.finish(Ok(Payload::Text(String::new())));
                }
                return;
            }
        };
        match accepted {
            Ok((stream, peer)) => {
                let _ = stream.set_nodelay(true);
                let context = Arc::clone(&context);
                let connection_bridge = bridge.clone();
                let realm_slots = Rc::clone(&realm_slots);
                let acceptor = acceptor.clone();
                bridge.spawn(async move {
                    let transport = SmolTransport::from(stream);
                    let Some(acceptor) = acceptor else {
                        connection(
                            transport,
                            peer.ip(),
                            None,
                            context,
                            connection_bridge,
                            realm_slots,
                            server,
                        )
                        .await;
                        return;
                    };
                    let handshake =
                        future::or(async { Some(acceptor.accept(transport).await) }, async {
                            smol::Timer::after(HANDSHAKE_WITHIN).await;
                            None
                        })
                        .await;
                    // A client that does not finish its handshake (a plain-http request, a
                    // certificate it rejected, a port scanner) is that client's business: there is
                    // no request to answer and no one to tell.
                    if let Some(Ok(stream)) = handshake {
                        let servername = stream.get_ref().1.server_name().map(str::to_owned);
                        let transport = RustlsServerTransport::from(stream);
                        connection(
                            transport,
                            peer.ip(),
                            servername,
                            context,
                            connection_bridge,
                            realm_slots,
                            server,
                        )
                        .await;
                    }
                });
            }
            // A connection that dies during the handshake is the peer's business.
            Err(error) if error.kind() == io::ErrorKind::ConnectionAborted => {}
            Err(error) => {
                // One that keeps repeating would spin, so give up on this server.
                eprintln!("http accept failed: {error}");
                return;
            }
        }
    }
}

/// Serve one connection: every request on it, until either side closes.
async fn connection<T: Transport>(
    transport: T,
    peer_ip: std::net::IpAddr,
    servername: Option<String>,
    context: Arc<HttpContext>,
    bridge: Bridge,
    realm_slots: Rc<slots::State>,
    server: u64,
) {
    let served = context
        .run(transport, move |http| {
            let mut conn = Conn::from(http);
            conn.set_peer_ip(Some(peer_ip));
            let bridge = bridge.clone();
            let realm_slots = Rc::clone(&realm_slots);
            let servername = servername.clone();
            async move {
                answer(conn, bridge, realm_slots, server, servername)
                    .await
                    .into_inner()
            }
        })
        .await;

    let served = match served {
        Ok(_) => Ok(()),
        // Nothing here upgrades: an answer that asks for one is the handler's mistake.
        Err(error) => Err(error),
    };
    if let Err(error) = served {
        let quiet = match &error {
            trillium_http::Error::Io(io) => matches!(
                io.kind(),
                io::ErrorKind::BrokenPipe
                    | io::ErrorKind::ConnectionReset
                    | io::ErrorKind::ConnectionAborted
                    | io::ErrorKind::UnexpectedEof
                    | io::ErrorKind::WouldBlock
            ),
            trillium_http::Error::Closed => true,
            _ => false,
        };
        if !quiet {
            eprintln!("http error: {error:?}");
        }
    }
}

/// One request: read it, hand it to the realm, wait for the answer, put it on the connection.
async fn answer(
    mut conn: Conn,
    bridge: Bridge,
    realm_slots: Rc<slots::State>,
    server: u64,
    servername: Option<String>,
) -> Conn {
    let method = conn.method().to_string();
    let url = conn.path_and_query().to_string();
    let headers = request_headers(&conn);
    let peer = conn.peer_ip().map(|ip| ip.to_string()).unwrap_or_default();

    // The body is read before the handler sees it: what the handler gets is a stream over bytes
    // already in memory, so nothing has to stay half-parsed while JS runs.
    let body = match conn
        .request_body()
        .with_max_len(MAX_BODY as u64)
        .read_bytes()
        .await
    {
        Ok(body) => body,
        Err(error) => {
            return conn
                .with_status(400)
                .with_body(format!("could not read the request body: {error}"));
        }
    };

    let (id, receiver) = realm_slots.open();
    let keeper = Keeper {
        realm_slots: Rc::clone(&realm_slots),
        id,
    };
    bridge.post(Event::Request(Incoming {
        server,
        request: id,
        method,
        url,
        headers,
        body,
        peer,
        servername,
    }));

    let ready = future::or(
        async {
            Some(
                receiver
                    .recv()
                    .await
                    .unwrap_or_else(|error| Err(format!("the request slot closed: {error}"))),
            )
        },
        async {
            smol::Timer::after(ANSWER_WITHIN).await;
            None
        },
    )
    .await;

    match ready {
        Some(ready) => {
            drop(keeper);
            settle(conn, ready)
        }
        None => {
            // The handler never answered. Drop the slot first so a late answer has nowhere to
            // land, then say why on the connection itself.
            let id = keeper.id;
            drop(keeper);
            realm_slots.close(id);
            conn = conn.with_status(504);
            conn.with_response_header("content-type", "text/plain")
                .with_body(format!(
                    "the handler did not answer within {}s",
                    ANSWER_WITHIN.as_secs()
                ))
        }
    }
}

/// Holds a request's slot open for as long as the connection is waiting for it.
struct Keeper {
    realm_slots: Rc<slots::State>,
    id: u64,
}

impl Drop for Keeper {
    fn drop(&mut self) {
        // Only the slot: a streaming answer writes its body under the same id.
        self.realm_slots.forget(self.id);
    }
}

/// Put an answer onto the connection. The body carries its own length, so trillium frames it.
fn settle(conn: Conn, ready: Result<Answer, String>) -> Conn {
    let answer = match ready {
        Ok(answer) => answer,
        Err(message) => {
            return conn
                .with_status(500)
                .with_response_header("content-type", "text/plain")
                .with_body(message);
        }
    };
    let mut conn = conn.with_status(answer.status);
    for (name, value) in pairs(&answer.headers) {
        conn = conn.with_response_header(name, value);
    }
    match answer.body {
        AnswerBody::Bytes(body) => conn.with_body(body),
        // No length: trillium frames it chunked and writes each chunk as the handler produces it.
        AnswerBody::Stream(reader) => conn.with_body(Body::new_streaming(reader, None)),
        // Nothing here upgrades: no body, and the connection ends after this answer.
        AnswerBody::Upgrade => conn.with_body(Vec::new()),
    }
}

/// The request head as a NUL-joined name/value list, the shape every other boundary uses.
fn request_headers(conn: &Conn) -> String {
    let mut out = String::new();
    for (name, value) in conn.request_headers().iter() {
        out.push_str(name.as_ref());
        out.push('\0');
        // A header the client repeated arrives as several values; join them the way one line
        // would read, so the handler sees one string per name.
        out.push_str(value.as_str().unwrap_or_default());
        out.push('\0');
    }
    out
}

/// Split a NUL-joined header list back into pairs.
fn pairs(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut parts = text.split('\0');
    while let (Some(name), Some(value)) = (parts.next(), parts.next()) {
        if !name.is_empty() {
            out.push((name.to_string(), value.to_string()));
        }
    }
    out
}
