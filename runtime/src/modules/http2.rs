//! node:http2 client backend on Tokio + rustls + pure-Rust h2.
//!
//! Each ClientHttp2Session runs its h2 connection driver, serialized ping loop,
//! FIFO stream opener, and per-stream bidirectional tasks on `crate::host::io_runtime()`.
//! Events return to the realm thread through `crate::host::pending::Mailbox` so
//! JS values never leave the realm thread.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use h2::client::{Builder as H2Builder, Connection as H2Connection, ResponseFuture, SendRequest};
use h2::{Ping, Reason, RecvStream, SendStream};
use http::header::{HeaderName, HeaderValue};
use http::{HeaderMap, Method, Request, Uri, Version};
use tachyon::engine::api::core::{
    CallableRef, Context, FromJs, IntoJs, JsString, PropertyKey, RuntimeError, Scope, Value,
};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::pki_types::ServerName;

use crate::driver::Driver;
use crate::host::pending::{Letter, Mailbox, Pending};
use crate::host::tls::{self, ClientOptions};
use crate::host::{Console, Level};
use crate::modules::bytes as js_bytes;

const PRELUDE: &str = include_str!("../../js/http2.js");

/// Default client SETTINGS options passed from JS as JSON.
#[derive(serde::Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct H2Settings {
    header_table_size: Option<u32>,
    enable_push: Option<bool>,
    max_concurrent_streams: Option<u32>,
    initial_window_size: Option<u32>,
    max_frame_size: Option<u32>,
    max_header_list_size: Option<u32>,
}

struct SessionHandle {
    cmd_tx: mpsc::UnboundedSender<SessionCmd>,
    destroy_tx: Option<oneshot::Sender<u32>>,
    mailbox: Mailbox,
    listener_id: u64,
    pending: Pending,
    streams: HashMap<u64, mpsc::UnboundedSender<StreamCmd>>,
}

impl SessionHandle {
    fn teardown(&mut self, rst_code: u32) {
        self.streams.clear();
        if let Some(tx) = self.destroy_tx.take() {
            let _ = tx.send(rst_code);
        }
        self.mailbox.close();
        if self.listener_id != 0 {
            self.pending.detach(self.listener_id);
        }
    }
}

impl Drop for SessionHandle {
    fn drop(&mut self) {
        self.teardown(u32::from(Reason::CANCEL));
    }
}

#[derive(Default)]
struct Http2State {
    next_id: u64,
    sessions: HashMap<u64, SessionHandle>,
}

impl Http2State {
    fn alloc_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
}

struct OpenStreamReq {
    stream_id: u64,
    method: String,
    scheme: String,
    authority: String,
    path: String,
    headers: Vec<(String, String)>,
    end_stream: bool,
    cmd_rx: mpsc::UnboundedReceiver<StreamCmd>,
}

enum SessionCmd {
    OpenStream(OpenStreamReq),
    Ping { ping_id: u64, payload: [u8; 8] },
    Close,
}

enum StreamCmd {
    Write {
        bytes: Bytes,
        end_stream: bool,
        write_id: u64,
    },
    End {
        write_id: u64,
    },
    ReleaseAndPull(usize),
    Reset(u32),
}

struct PendingWrite {
    bytes: Bytes,
    end_stream: bool,
    write_id: u64,
}

enum SessionEvent {
    Connected {
        alpn: String,
    },
    ConnectError {
        message: String,
    },
    Response {
        stream_id: u64,
        status: u16,
        headers: String,
        end_stream: bool,
    },
    Data {
        stream_id: u64,
        bytes: Vec<u8>,
    },
    Trailers {
        stream_id: u64,
        headers: String,
    },
    StreamEnd {
        stream_id: u64,
    },
    WriteDone {
        stream_id: u64,
        write_id: u64,
        error: Option<String>,
    },
    StreamReset {
        stream_id: u64,
        rst_code: u32,
        is_remote: bool,
        message: String,
    },
    StreamDone {
        stream_id: u64,
    },
    Pong {
        ping_id: u64,
        duration_ms: f64,
        payload: [u8; 8],
        error: Option<String>,
    },
    GoAway {
        error_code: u32,
        last_stream_id: u32,
        debug_data: Vec<u8>,
    },
    FrameError {
        frame_type: u32,
        code: u32,
        stream_id: u32,
    },
    Error {
        message: String,
        code: Option<u32>,
    },
    Closed,
}

pub fn install(driver: &mut Driver) -> Result<(), String> {
    let global = driver
        .context()
        .global_object()
        .map_err(|error| format!("global: {error}"))?;
    let state = Rc::new(RefCell::new(Http2State::default()));
    let pending = driver.host.pending.clone();
    let console = driver.host.console.clone();

    // __http2_connect(host, port, is_https, ca, insecure, cert, key, servername, settings_json, on_event) -> session_id
    {
        let state = Rc::clone(&state);
        let pending = pending.clone();
        let console = console.clone();
        driver
            .context()
            .define_function(
                &global,
                "__http2_connect",
                10,
                move |scope: &mut Scope<'_>| {
                    let v0 = scope.arg(0);
                    let host = String::from_js(scope, v0)?;
                    let v1 = scope.arg(1);
                    let port = f64::from_js(scope, v1).unwrap_or(0.0) as u16;
                    let v2 = scope.arg(2);
                    let is_https = bool::from_js(scope, v2).unwrap_or(false);
                    let v3 = scope.arg(3);
                    let ca = opt_non_empty(String::from_js(scope, v3).unwrap_or_default());
                    let v4 = scope.arg(4);
                    let insecure = bool::from_js(scope, v4).unwrap_or(false);
                    let v5 = scope.arg(5);
                    let cert = opt_non_empty(String::from_js(scope, v5).unwrap_or_default());
                    let v6 = scope.arg(6);
                    let key = opt_non_empty(String::from_js(scope, v6).unwrap_or_default());
                    let v7 = scope.arg(7);
                    let servername = opt_non_empty(String::from_js(scope, v7).unwrap_or_default());
                    let v8 = scope.arg(8);
                    let settings_json = String::from_js(scope, v8).unwrap_or_default();
                    let v9 = scope.arg(9);
                    let on_event: CallableRef = FromJs::from_js(scope, v9).map_err(|_| {
                        super::throw(scope, "http2: event callback must be a function")
                    })?;

                    let tls_setup = if is_https {
                        let options = ClientOptions {
                            ca,
                            insecure,
                            cert,
                            key,
                            servername: servername.clone(),
                        };
                        let config = tls::client_config(&options).map_err(|error| {
                            super::throw(scope, &format!("node:http2: {error}"))
                        })?;
                        let sni_host = servername.unwrap_or_else(|| host.clone());
                        let server_name =
                            ServerName::try_from(sni_host.clone()).map_err(|error| {
                                super::throw(
                                    scope,
                                    &format!(
                                        "node:http2: invalid TLS server name '{sni_host}': {error}"
                                    ),
                                )
                            })?;
                        Some((config, server_name))
                    } else {
                        None
                    };

                    let settings = if settings_json.is_empty() {
                        H2Settings::default()
                    } else {
                        serde_json::from_str::<H2Settings>(&settings_json).map_err(|error| {
                            super::throw(scope, &format!("node:http2: invalid settings: {error}"))
                        })?
                    };
                    let builder = build_h2_builder(&settings)
                        .map_err(|error| super::throw(scope, &format!("node:http2: {error}")))?;

                    let session_id = state.borrow_mut().alloc_id();
                    let mailbox = Mailbox::new();
                    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
                    let (destroy_tx, destroy_rx) = oneshot::channel();
                    let listener_slot = Rc::new(Cell::new(0u64));

                    let listener_id = {
                        let state = Rc::clone(&state);
                        let pending_inner = pending.clone();
                        let mailbox_inner = mailbox.clone();
                        let listener_slot_inner = Rc::clone(&listener_slot);
                        let console_inner = console.clone();
                        pending.attach(
                            &mailbox,
                            true,
                            Box::new(move |context: &mut Context, letter: Letter| {
                                let Ok(event) = letter.downcast::<SessionEvent>() else {
                                    return;
                                };
                                let should_close = matches!(
                                    *event,
                                    SessionEvent::Closed | SessionEvent::ConnectError { .. }
                                );
                                if let SessionEvent::StreamDone { stream_id } = *event {
                                    if let Some(session) =
                                        state.borrow_mut().sessions.get_mut(&session_id)
                                    {
                                        session.streams.remove(&stream_id);
                                    }
                                    return;
                                }
                                if let SessionEvent::StreamReset { stream_id, .. } = *event
                                    && let Some(session) =
                                        state.borrow_mut().sessions.get_mut(&session_id)
                                {
                                    session.streams.remove(&stream_id);
                                }
                                deliver_event(context, &on_event, &console_inner, *event);
                                // Close and detach the mailbox only on the realm thread *after*
                                // delivering the terminal event; closing from Tokio would make
                                // Pending::deliver skip it.
                                if should_close {
                                    if let Some(mut session) =
                                        state.borrow_mut().sessions.remove(&session_id)
                                    {
                                        session.streams.clear();
                                        session.destroy_tx.take();
                                    }
                                    mailbox_inner.close();
                                    let lid = listener_slot_inner.get();
                                    if lid != 0 {
                                        pending_inner.detach(lid);
                                    }
                                }
                            }),
                        )
                    };
                    listener_slot.set(listener_id);

                    state.borrow_mut().sessions.insert(
                        session_id,
                        SessionHandle {
                            cmd_tx,
                            destroy_tx: Some(destroy_tx),
                            mailbox: mailbox.clone(),
                            listener_id,
                            pending: pending.clone(),
                            streams: HashMap::new(),
                        },
                    );

                    crate::host::io_runtime().spawn(run_session(
                        host, port, tls_setup, builder, cmd_rx, destroy_rx, mailbox,
                    ));

                    (session_id as f64).into_js(scope)
                },
            )
            .map_err(|error| format!("__http2_connect: {error}"))?;
    }

    // __http2_request(session_id, stream_id, method, scheme, authority, path, headers_flat, end_stream)
    {
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__http2_request",
                8,
                move |scope: &mut Scope<'_>| {
                    let v0 = scope.arg(0);
                    let session_id = f64::from_js(scope, v0).unwrap_or(0.0) as u64;
                    let v1 = scope.arg(1);
                    let stream_id = f64::from_js(scope, v1).unwrap_or(0.0) as u64;
                    let v2 = scope.arg(2);
                    let method = String::from_js(scope, v2)?;
                    let v3 = scope.arg(3);
                    let scheme = String::from_js(scope, v3)?;
                    let v4 = scope.arg(4);
                    let authority = String::from_js(scope, v4)?;
                    let v5 = scope.arg(5);
                    let path = String::from_js(scope, v5)?;
                    let v6 = scope.arg(6);
                    let headers = header_pairs(scope, &v6)?;
                    let v7 = scope.arg(7);
                    let end_stream = bool::from_js(scope, v7).unwrap_or(false);

                    let (stream_cmd_tx, stream_cmd_rx) = mpsc::unbounded_channel();
                    let mut table = state.borrow_mut();
                    let Some(session) = table.sessions.get_mut(&session_id) else {
                        return Err(super::throw(scope, "ERR_HTTP2_INVALID_SESSION"));
                    };
                    session.streams.insert(stream_id, stream_cmd_tx);
                    let _ = session.cmd_tx.send(SessionCmd::OpenStream(OpenStreamReq {
                        stream_id,
                        method,
                        scheme,
                        authority,
                        path,
                        headers,
                        end_stream,
                        cmd_rx: stream_cmd_rx,
                    }));
                    Ok::<Value, RuntimeError>(Value::Undefined)
                },
            )
            .map_err(|error| format!("__http2_request: {error}"))?;
    }

    // __http2_write(session_id, stream_id, chunk, end_stream, write_id)
    {
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(&global, "__http2_write", 5, move |scope: &mut Scope<'_>| {
                let v0 = scope.arg(0);
                let session_id = f64::from_js(scope, v0).unwrap_or(0.0) as u64;
                let v1 = scope.arg(1);
                let stream_id = f64::from_js(scope, v1).unwrap_or(0.0) as u64;
                let v2 = scope.arg(2);
                let chunk = js_bytes::take(scope, &v2)?;
                let v3 = scope.arg(3);
                let end_stream = bool::from_js(scope, v3).unwrap_or(false);
                let v4 = scope.arg(4);
                let write_id = f64::from_js(scope, v4).unwrap_or(0.0) as u64;

                if let Some(tx) = state
                    .borrow()
                    .sessions
                    .get(&session_id)
                    .and_then(|s| s.streams.get(&stream_id))
                {
                    let _ = tx.send(StreamCmd::Write {
                        bytes: Bytes::from(chunk),
                        end_stream,
                        write_id,
                    });
                }
                Ok::<Value, RuntimeError>(Value::Undefined)
            })
            .map_err(|error| format!("__http2_write: {error}"))?;
    }

    // __http2_end(session_id, stream_id, write_id)
    {
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(&global, "__http2_end", 3, move |scope: &mut Scope<'_>| {
                let v0 = scope.arg(0);
                let session_id = f64::from_js(scope, v0).unwrap_or(0.0) as u64;
                let v1 = scope.arg(1);
                let stream_id = f64::from_js(scope, v1).unwrap_or(0.0) as u64;
                let v2 = scope.arg(2);
                let write_id = f64::from_js(scope, v2).unwrap_or(0.0) as u64;

                if let Some(tx) = state
                    .borrow()
                    .sessions
                    .get(&session_id)
                    .and_then(|s| s.streams.get(&stream_id))
                {
                    let _ = tx.send(StreamCmd::End { write_id });
                }
                Ok::<Value, RuntimeError>(Value::Undefined)
            })
            .map_err(|error| format!("__http2_end: {error}"))?;
    }

    // __http2_stream_pull(session_id, stream_id, release_bytes)
    {
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__http2_stream_pull",
                3,
                move |scope: &mut Scope<'_>| {
                    let v0 = scope.arg(0);
                    let session_id = f64::from_js(scope, v0).unwrap_or(0.0) as u64;
                    let v1 = scope.arg(1);
                    let stream_id = f64::from_js(scope, v1).unwrap_or(0.0) as u64;
                    let v2 = scope.arg(2);
                    let release_bytes = f64::from_js(scope, v2).unwrap_or(0.0).max(0.0) as usize;

                    if let Some(tx) = state
                        .borrow()
                        .sessions
                        .get(&session_id)
                        .and_then(|s| s.streams.get(&stream_id))
                    {
                        let _ = tx.send(StreamCmd::ReleaseAndPull(release_bytes));
                    }
                    Ok::<Value, RuntimeError>(Value::Undefined)
                },
            )
            .map_err(|error| format!("__http2_stream_pull: {error}"))?;
    }

    // __http2_stream_close(session_id, stream_id, rst_code)
    {
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__http2_stream_close",
                3,
                move |scope: &mut Scope<'_>| {
                    let v0 = scope.arg(0);
                    let session_id = f64::from_js(scope, v0).unwrap_or(0.0) as u64;
                    let v1 = scope.arg(1);
                    let stream_id = f64::from_js(scope, v1).unwrap_or(0.0) as u64;
                    let v2 = scope.arg(2);
                    let rst_code = f64::from_js(scope, v2).unwrap_or(0.0) as u32;

                    if let Some(session) = state.borrow_mut().sessions.get_mut(&session_id)
                        && let Some(tx) = session.streams.remove(&stream_id)
                    {
                        let _ = tx.send(StreamCmd::Reset(rst_code));
                    }
                    Ok::<Value, RuntimeError>(Value::Undefined)
                },
            )
            .map_err(|error| format!("__http2_stream_close: {error}"))?;
    }

    // __http2_ping(session_id, ping_id, payload)
    {
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(&global, "__http2_ping", 3, move |scope: &mut Scope<'_>| {
                let v0 = scope.arg(0);
                let session_id = f64::from_js(scope, v0).unwrap_or(0.0) as u64;
                let v1 = scope.arg(1);
                let ping_id = f64::from_js(scope, v1).unwrap_or(0.0) as u64;
                let v2 = scope.arg(2);
                let raw = js_bytes::take(scope, &v2)?;
                let payload: [u8; 8] = raw
                    .try_into()
                    .map_err(|_| super::throw(scope, "Ping payload must be 8 bytes"))?;

                if let Some(session) = state.borrow().sessions.get(&session_id) {
                    let _ = session.cmd_tx.send(SessionCmd::Ping { ping_id, payload });
                }
                Ok::<Value, RuntimeError>(Value::Undefined)
            })
            .map_err(|error| format!("__http2_ping: {error}"))?;
    }

    // __http2_session_close(session_id)
    {
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__http2_session_close",
                1,
                move |scope: &mut Scope<'_>| {
                    let v0 = scope.arg(0);
                    let session_id = f64::from_js(scope, v0).unwrap_or(0.0) as u64;
                    if let Some(session) = state.borrow().sessions.get(&session_id) {
                        let _ = session.cmd_tx.send(SessionCmd::Close);
                    }
                    Ok::<Value, RuntimeError>(Value::Undefined)
                },
            )
            .map_err(|error| format!("__http2_session_close: {error}"))?;
    }

    // __http2_session_destroy(session_id, rst_code)
    {
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__http2_session_destroy",
                2,
                move |scope: &mut Scope<'_>| {
                    let v0 = scope.arg(0);
                    let session_id = f64::from_js(scope, v0).unwrap_or(0.0) as u64;
                    let v1 = scope.arg(1);
                    let rst_code = f64::from_js(scope, v1).unwrap_or(0.0) as u32;
                    if let Some(mut session) = state.borrow_mut().sessions.remove(&session_id) {
                        session.teardown(rst_code);
                    }
                    Ok::<Value, RuntimeError>(Value::Undefined)
                },
            )
            .map_err(|error| format!("__http2_session_destroy: {error}"))?;
    }

    // __http2_session_ref(session_id, keep_alive)
    {
        let state = Rc::clone(&state);
        let pending = pending.clone();
        driver
            .context()
            .define_function(
                &global,
                "__http2_session_ref",
                2,
                move |scope: &mut Scope<'_>| {
                    let v0 = scope.arg(0);
                    let session_id = f64::from_js(scope, v0).unwrap_or(0.0) as u64;
                    let v1 = scope.arg(1);
                    let keep_alive = bool::from_js(scope, v1).unwrap_or(true);
                    if let Some(session) = state.borrow().sessions.get(&session_id)
                        && session.listener_id != 0
                    {
                        pending.keep_alive(session.listener_id, keep_alive);
                    }
                    Ok::<Value, RuntimeError>(Value::Undefined)
                },
            )
            .map_err(|error| format!("__http2_session_ref: {error}"))?;
    }

    driver
        .context()
        .eval(PRELUDE)
        .map_err(|error| format!("http2 prelude: {error}"))?;

    let module = driver
        .context()
        .eval("globalThis.__http2_module")
        .map_err(|error| format!("__http2_module: {error}"))?;
    let names = [
        "connect",
        "constants",
        "ClientHttp2Session",
        "ClientHttp2Stream",
        "Http2Session",
        "Http2Stream",
        "sensitiveHeaders",
        "getDefaultSettings",
        "default",
    ];
    let exports = super::collect(driver, &module, &names)?;
    super::define_with_alias(driver, "http2", exports)
}

fn opt_non_empty(text: String) -> Option<String> {
    if text.is_empty() { None } else { Some(text) }
}

fn build_h2_builder(settings: &H2Settings) -> Result<H2Builder, String> {
    let mut builder = H2Builder::new();
    builder.enable_push(settings.enable_push.unwrap_or(false));
    if let Some(v) = settings.header_table_size {
        builder.header_table_size(v);
    }
    if let Some(v) = settings.max_concurrent_streams {
        builder.max_concurrent_streams(v);
    }
    if let Some(v) = settings.initial_window_size {
        if v > 0x7fff_ffff {
            return Err(format!("initialWindowSize out of range: {v}"));
        }
        builder.initial_window_size(v);
        if v > 65_535 {
            builder.initial_connection_window_size(v);
        }
    }
    if let Some(v) = settings.max_frame_size {
        if !(16_384..=16_777_215).contains(&v) {
            return Err(format!("maxFrameSize out of range: {v}"));
        }
        builder.max_frame_size(v);
    }
    if let Some(v) = settings.max_header_list_size {
        builder.max_header_list_size(v);
    }
    Ok(builder)
}

fn header_pairs(
    scope: &mut Scope<'_>,
    value: &Value,
) -> Result<Vec<(String, String)>, RuntimeError> {
    let Value::Object(array) = value else {
        return Ok(Vec::new());
    };
    let len_val = scope.get_property(
        array,
        &PropertyKey::from_js_string(JsString::from_static("length")),
    )?;
    let len = f64::from_js(scope, len_val).unwrap_or(0.0).max(0.0) as u32;
    let mut out = Vec::with_capacity((len / 2) as usize);
    let mut index = 0;
    while index + 1 < len {
        let name_val = scope.get_property(array, &PropertyKey::index(index))?;
        let name = String::from_js(scope, name_val)?;
        let val_item = scope.get_property(array, &PropertyKey::index(index + 1))?;
        let val = String::from_js(scope, val_item)?;
        out.push((name, val));
        index += 2;
    }
    Ok(out)
}

fn js_text(text: &str) -> Value {
    match JsString::try_from_utf8(text) {
        Ok(text) => Value::String(text),
        Err(_) => Value::Undefined,
    }
}

fn deliver_event(
    context: &mut Context,
    on_event: &CallableRef,
    console: &Console,
    event: SessionEvent,
) {
    let args: Vec<Value> = match event {
        SessionEvent::Connected { alpn } => vec![js_text("connect"), js_text(&alpn)],
        SessionEvent::ConnectError { message } => {
            vec![js_text("connectError"), js_text(&message)]
        }
        SessionEvent::Response {
            stream_id,
            status,
            headers,
            end_stream,
        } => vec![
            js_text("response"),
            Value::Float(stream_id as f64),
            Value::Int(i32::from(status)),
            js_text(&headers),
            Value::Bool(end_stream),
        ],
        SessionEvent::Data { stream_id, bytes } => {
            let buf = js_bytes::give(context, &bytes).unwrap_or(Value::Undefined);
            vec![js_text("data"), Value::Float(stream_id as f64), buf]
        }
        SessionEvent::Trailers { stream_id, headers } => vec![
            js_text("trailers"),
            Value::Float(stream_id as f64),
            js_text(&headers),
        ],
        SessionEvent::StreamEnd { stream_id } => {
            vec![js_text("streamEnd"), Value::Float(stream_id as f64)]
        }
        SessionEvent::WriteDone {
            stream_id,
            write_id,
            error,
        } => vec![
            js_text("writeDone"),
            Value::Float(stream_id as f64),
            Value::Float(write_id as f64),
            match error {
                Some(message) => js_text(&message),
                None => Value::Null,
            },
        ],
        SessionEvent::StreamReset {
            stream_id,
            rst_code,
            is_remote,
            message,
        } => vec![
            js_text("streamReset"),
            Value::Float(stream_id as f64),
            Value::Float(rst_code as f64),
            Value::Bool(is_remote),
            js_text(&message),
        ],
        SessionEvent::Pong {
            ping_id,
            duration_ms,
            payload,
            error,
        } => {
            let buf = js_bytes::give(context, &payload).unwrap_or(Value::Undefined);
            vec![
                js_text("pong"),
                Value::Float(ping_id as f64),
                Value::Float(duration_ms),
                buf,
                match error {
                    Some(message) => js_text(&message),
                    None => Value::Null,
                },
            ]
        }
        SessionEvent::GoAway {
            error_code,
            last_stream_id,
            debug_data,
        } => {
            let buf = js_bytes::give(context, &debug_data).unwrap_or(Value::Undefined);
            vec![
                js_text("goaway"),
                Value::Float(error_code as f64),
                Value::Float(last_stream_id as f64),
                buf,
            ]
        }
        SessionEvent::FrameError {
            frame_type,
            code,
            stream_id,
        } => vec![
            js_text("frameError"),
            Value::Float(frame_type as f64),
            Value::Float(code as f64),
            Value::Float(stream_id as f64),
        ],
        SessionEvent::Error { message, code } => vec![
            js_text("error"),
            js_text(&message),
            match code {
                Some(code) => Value::Float(code as f64),
                None => Value::Null,
            },
        ],
        SessionEvent::StreamDone { .. } => return,
        SessionEvent::Closed => vec![js_text("close")],
    };

    if let Err(error) = context.call(on_event, Value::Undefined, &args) {
        console.line(Level::Error, &format!("http2 event handler threw: {error}"));
    }
}

fn post(mailbox: &Mailbox, event: SessionEvent) {
    mailbox.post(Box::new(event));
}

/// Wrapper around `TcpStream` that treats `ENOTCONN` on `poll_shutdown` as `Ok(())`.
///
/// On macOS/BSD, calling `shutdown(SHUT_WR)` after the peer has already closed returns
/// `ENOTCONN`, which would otherwise cause `h2` in `State::Closing` to bail out before
/// surfacing a received remote `GOAWAY`. This matches `tokio-rustls`.
struct H2TcpStream(TcpStream);

impl tokio::io::AsyncRead for H2TcpStream {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

impl tokio::io::AsyncWrite for H2TcpStream {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.0).poll_write(cx, buf)
    }

    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.0).poll_flush(cx)
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match std::pin::Pin::new(&mut self.0).poll_shutdown(cx) {
            std::task::Poll::Ready(Err(err)) if err.kind() == std::io::ErrorKind::NotConnected => {
                std::task::Poll::Ready(Ok(()))
            }
            other => other,
        }
    }

    fn poll_write_vectored(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        bufs: &[std::io::IoSlice<'_>],
    ) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.0).poll_write_vectored(cx, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.0.is_write_vectored()
    }
}

async fn run_session(
    host: String,
    port: u16,
    tls_setup: Option<(Arc<tokio_rustls::rustls::ClientConfig>, ServerName<'static>)>,
    builder: H2Builder,
    cmd_rx: mpsc::UnboundedReceiver<SessionCmd>,
    mut destroy_rx: oneshot::Receiver<u32>,
    mailbox: Mailbox,
) {
    if let Some((tls_config, server_name)) = tls_setup {
        let handshake = async {
            let tcp = TcpStream::connect((host.as_str(), port))
                .await
                .map_err(|error| format!("connect {host}:{port}: {error}"))?;
            let _ = tcp.set_nodelay(true);
            let connector = TlsConnector::from(tls_config);
            let tls = connector
                .with_alpn(vec![b"h2".to_vec()])
                .connect(server_name, tcp)
                .await
                .map_err(|error| format!("tls handshake {host}:{port}: {error}"))?;
            if tls.get_ref().1.alpn_protocol() != Some(b"h2") {
                return Err("ALPN negotiation failed: server did not select h2".to_string());
            }
            builder
                .handshake(tls)
                .await
                .map_err(|error| format!("h2 handshake {host}:{port}: {error}"))
        };

        let result = tokio::select! {
            result = handshake => result,
            _ = &mut destroy_rx => return,
        };
        match result {
            Ok((send_request, connection)) => {
                post(
                    &mailbox,
                    SessionEvent::Connected {
                        alpn: "h2".to_string(),
                    },
                );
                drive_session(send_request, connection, cmd_rx, destroy_rx, mailbox).await;
            }
            Err(message) => {
                post(&mailbox, SessionEvent::ConnectError { message });
            }
        }
    } else {
        let handshake = async {
            let tcp = TcpStream::connect((host.as_str(), port))
                .await
                .map_err(|error| format!("connect {host}:{port}: {error}"))?;
            let _ = tcp.set_nodelay(true);
            builder
                .handshake(H2TcpStream(tcp))
                .await
                .map_err(|error| format!("h2 handshake {host}:{port}: {error}"))
        };

        let result = tokio::select! {
            result = handshake => result,
            _ = &mut destroy_rx => return,
        };
        match result {
            Ok((send_request, connection)) => {
                post(
                    &mailbox,
                    SessionEvent::Connected {
                        alpn: "h2c".to_string(),
                    },
                );
                drive_session(send_request, connection, cmd_rx, destroy_rx, mailbox).await;
            }
            Err(message) => {
                post(&mailbox, SessionEvent::ConnectError { message });
            }
        }
    }
}

async fn drive_session<T>(
    send_request: SendRequest<Bytes>,
    mut connection: H2Connection<T, Bytes>,
    mut cmd_rx: mpsc::UnboundedReceiver<SessionCmd>,
    mut destroy_rx: oneshot::Receiver<u32>,
    mailbox: Mailbox,
) where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let ping_pong = connection.ping_pong();
    let (conn_abort_tx, conn_abort_rx) = oneshot::channel::<()>();
    let (conn_done_tx, mut conn_done_rx) = oneshot::channel::<Option<Result<(), h2::Error>>>();
    let conn_task = tokio::spawn(async move {
        let res = tokio::select! {
            r = connection => Some(r),
            _ = conn_abort_rx => None,
        };
        let _ = conn_done_tx.send(res);
    });

    let (ping_tx, mut ping_rx) = mpsc::unbounded_channel::<(u64, [u8; 8])>();
    let ping_mailbox = mailbox.clone();
    let ping_task = tokio::spawn(async move {
        let Some(mut pp) = ping_pong else {
            while let Some((ping_id, payload)) = ping_rx.recv().await {
                post(
                    &ping_mailbox,
                    SessionEvent::Pong {
                        ping_id,
                        duration_ms: 0.0,
                        payload,
                        error: Some("ping unavailable on this session".to_string()),
                    },
                );
            }
            return;
        };
        while let Some((ping_id, payload)) = ping_rx.recv().await {
            let start = Instant::now();
            match pp.ping(Ping::opaque()).await {
                Ok(_pong) => {
                    post(
                        &ping_mailbox,
                        SessionEvent::Pong {
                            ping_id,
                            duration_ms: start.elapsed().as_secs_f64() * 1000.0,
                            payload,
                            error: None,
                        },
                    );
                }
                Err(error) => {
                    post(
                        &ping_mailbox,
                        SessionEvent::Pong {
                            ping_id,
                            duration_ms: start.elapsed().as_secs_f64() * 1000.0,
                            payload,
                            error: Some(error.to_string()),
                        },
                    );
                    break;
                }
            }
        }
    });

    let (open_tx, mut open_rx) = mpsc::unbounded_channel::<OpenStreamReq>();
    let (spawned_tx, mut spawned_rx) = mpsc::unbounded_channel::<JoinHandle<()>>();
    let open_mailbox = mailbox.clone();
    let open_task = tokio::spawn(async move {
        let sr = send_request;
        while let Some(req) = open_rx.recv().await {
            let http_req = match build_request(&req) {
                Ok(http_req) => http_req,
                Err(message) => {
                    post(
                        &open_mailbox,
                        SessionEvent::StreamReset {
                            stream_id: req.stream_id,
                            rst_code: u32::from(Reason::PROTOCOL_ERROR),
                            is_remote: false,
                            message,
                        },
                    );
                    continue;
                }
            };
            let mut ready = match sr.clone().ready().await {
                Ok(ready) => ready,
                Err(error) => {
                    let (rst_code, is_remote) = classify_error(&error);
                    post(
                        &open_mailbox,
                        SessionEvent::StreamReset {
                            stream_id: req.stream_id,
                            rst_code,
                            is_remote,
                            message: error.to_string(),
                        },
                    );
                    continue;
                }
            };
            match ready.send_request(http_req, req.end_stream) {
                Ok((response_future, send_stream)) => {
                    let stream_mailbox = open_mailbox.clone();
                    let handle = tokio::spawn(run_stream(
                        req.stream_id,
                        response_future,
                        send_stream,
                        req.cmd_rx,
                        req.end_stream,
                        stream_mailbox,
                    ));
                    let _ = spawned_tx.send(handle);
                }
                Err(error) => {
                    let (rst_code, is_remote) = classify_error(&error);
                    post(
                        &open_mailbox,
                        SessionEvent::StreamReset {
                            stream_id: req.stream_id,
                            rst_code,
                            is_remote,
                            message: error.to_string(),
                        },
                    );
                }
            }
        }
        // Dropping `sr` here lets h2::client::Connection send GOAWAY(NO_ERROR)
        // and finish once all active streams complete.
        drop(sr);
    });

    let mut open_tx = Some(open_tx);
    let mut ping_tx = Some(ping_tx);
    let mut stream_tasks: Vec<JoinHandle<()>> = Vec::new();
    let mut cmd_open = true;

    let conn_outcome = loop {
        stream_tasks.retain(|handle| !handle.is_finished());
        tokio::select! {
            Some(handle) = spawned_rx.recv() => {
                stream_tasks.push(handle);
            }
            cmd = cmd_rx.recv(), if cmd_open => {
                match cmd {
                    Some(SessionCmd::OpenStream(req)) => {
                        match &open_tx {
                            Some(tx) => {
                                if let Err(err) = tx.send(req) {
                                    post(
                                        &mailbox,
                                        SessionEvent::StreamReset {
                                            stream_id: err.0.stream_id,
                                            rst_code: u32::from(Reason::REFUSED_STREAM),
                                            is_remote: false,
                                            message: "session is closing".to_string(),
                                        },
                                    );
                                }
                            }
                            None => {
                                post(
                                    &mailbox,
                                    SessionEvent::StreamReset {
                                        stream_id: req.stream_id,
                                        rst_code: u32::from(Reason::REFUSED_STREAM),
                                        is_remote: false,
                                        message: "session is closing".to_string(),
                                    },
                                );
                            }
                        }
                    }
                    Some(SessionCmd::Ping { ping_id, payload }) => {
                        let sent = ping_tx
                            .as_ref()
                            .is_some_and(|tx| tx.send((ping_id, payload)).is_ok());
                        if !sent {
                            post(
                                &mailbox,
                                SessionEvent::Pong {
                                    ping_id,
                                    duration_ms: 0.0,
                                    payload,
                                    error: Some("session is closing".to_string()),
                                },
                            );
                        }
                    }
                    Some(SessionCmd::Close) => {
                        open_tx = None;
                        ping_tx = None;
                    }
                    None => {
                        cmd_open = false;
                        open_tx = None;
                        ping_tx = None;
                    }
                }
            }
            Ok(res) = &mut conn_done_rx => {
                break Some(res);
            }
            Ok(_rst_code) = &mut destroy_rx => {
                break None;
            }
        }
    };

    drop(open_tx);
    drop(ping_tx);
    while let Ok(handle) = spawned_rx.try_recv() {
        stream_tasks.push(handle);
    }

    let Some(conn_res) = conn_outcome else {
        // Immediate destroy: abort every background task without waiting.
        open_task.abort();
        ping_task.abort();
        for handle in stream_tasks {
            handle.abort();
        }
        let _ = conn_abort_tx.send(());
        let _ = conn_task.await;
        return;
    };

    // Graceful or peer-terminated connection exit: allow stream tasks a short
    // moment to deliver their final reset/end events before posting `Closed`.
    ping_task.abort();
    let _ = tokio::time::timeout(Duration::from_millis(250), async {
        let _ = open_task.await;
        while let Ok(handle) = spawned_rx.try_recv() {
            stream_tasks.push(handle);
        }
        for handle in &mut stream_tasks {
            let _ = handle.await;
        }
    })
    .await;
    for handle in stream_tasks {
        if !handle.is_finished() {
            handle.abort();
        }
    }

    if let Some(Err(error)) = conn_res {
        let code = error.reason().map(u32::from);
        if error.is_go_away() {
            post(
                &mailbox,
                SessionEvent::GoAway {
                    error_code: code.unwrap_or(0),
                    last_stream_id: 0,
                    debug_data: Vec::new(),
                },
            );
        }
        if error.is_library() || error.reason() == Some(Reason::FRAME_SIZE_ERROR) {
            post(
                &mailbox,
                SessionEvent::FrameError {
                    frame_type: 0,
                    code: code.unwrap_or(u32::from(Reason::PROTOCOL_ERROR)),
                    stream_id: 0,
                },
            );
        }
        if error.reason() != Some(Reason::NO_ERROR) {
            post(
                &mailbox,
                SessionEvent::Error {
                    message: error.to_string(),
                    code,
                },
            );
        }
    }

    post(&mailbox, SessionEvent::Closed);
}

fn build_request(req: &OpenStreamReq) -> Result<Request<()>, String> {
    let method = Method::from_bytes(req.method.as_bytes())
        .map_err(|error| format!("invalid HTTP method '{}': {error}", req.method))?;
    let path = if req.path.is_empty() {
        "/"
    } else {
        req.path.as_str()
    };
    let uri = Uri::builder()
        .scheme(req.scheme.as_str())
        .authority(req.authority.as_str())
        .path_and_query(path)
        .build()
        .map_err(|error| {
            format!(
                "invalid URI {}://{}{}: {error}",
                req.scheme, req.authority, path
            )
        })?;
    let mut headers = HeaderMap::with_capacity(req.headers.len());
    for (name, value) in &req.headers {
        let header_name = HeaderName::from_bytes(name.as_bytes())
            .map_err(|error| format!("invalid header name '{name}': {error}"))?;
        let header_value = HeaderValue::from_bytes(value.as_bytes())
            .map_err(|error| format!("invalid header value for '{name}': {error}"))?;
        headers.append(header_name, header_value);
    }
    let mut builder = Request::builder()
        .version(Version::HTTP_2)
        .method(method)
        .uri(uri);
    if let Some(map) = builder.headers_mut() {
        *map = headers;
    }
    builder
        .body(())
        .map_err(|error| format!("invalid HTTP/2 request: {error}"))
}

fn flatten_headers(map: &HeaderMap) -> String {
    let mut out = String::new();
    for (name, value) in map.iter() {
        out.push_str(name.as_str());
        out.push('\0');
        out.push_str(&String::from_utf8_lossy(value.as_bytes()));
        out.push('\0');
    }
    out
}

fn classify_error(error: &h2::Error) -> (u32, bool) {
    let code = error
        .reason()
        .map(u32::from)
        .unwrap_or_else(|| u32::from(Reason::INTERNAL_ERROR));
    (code, error.is_remote())
}

enum RecvPhase {
    AwaitingResponse(ResponseFuture),
    Receiving(RecvStream),
    AwaitingTrailers(RecvStream),
    Done,
}

struct StreamDoneGuard {
    stream_id: u64,
    mailbox: Mailbox,
}

impl Drop for StreamDoneGuard {
    fn drop(&mut self) {
        post(
            &self.mailbox,
            SessionEvent::StreamDone {
                stream_id: self.stream_id,
            },
        );
    }
}

async fn run_stream(
    stream_id: u64,
    response_future: ResponseFuture,
    mut send_stream: SendStream<Bytes>,
    mut cmd_rx: mpsc::UnboundedReceiver<StreamCmd>,
    initial_end_stream: bool,
    mailbox: Mailbox,
) {
    let _done_guard = StreamDoneGuard {
        stream_id,
        mailbox: mailbox.clone(),
    };
    let mut phase = RecvPhase::AwaitingResponse(response_future);
    let mut write_queue: VecDeque<PendingWrite> = VecDeque::new();
    let mut pending_write: Option<PendingWrite> = None;
    let mut write_closed = initial_end_stream;
    let mut read_allowed = false;

    loop {
        while pending_write.is_none() && !write_closed {
            let Some(next) = write_queue.pop_front() else {
                break;
            };
            if next.bytes.is_empty() {
                let err = if next.end_stream {
                    write_closed = true;
                    send_stream
                        .send_data(Bytes::new(), true)
                        .err()
                        .map(|error| error.to_string())
                } else {
                    None
                };
                post(
                    &mailbox,
                    SessionEvent::WriteDone {
                        stream_id,
                        write_id: next.write_id,
                        error: err,
                    },
                );
            } else {
                send_stream.reserve_capacity(next.bytes.len());
                pending_write = Some(next);
            }
        }

        if matches!(phase, RecvPhase::Done) && write_closed {
            break;
        }

        let wait_send = pending_write.is_some();
        let wait_reset = !wait_send && !read_allowed && !matches!(phase, RecvPhase::Done);
        let wait_recv = matches!(
            phase,
            RecvPhase::AwaitingResponse(_) | RecvPhase::AwaitingTrailers(_)
        ) || (read_allowed && matches!(phase, RecvPhase::Receiving(_)));

        enum RecvPoll {
            Response(Result<http::Response<RecvStream>, h2::Error>),
            Data(Option<Result<Bytes, h2::Error>>),
            Trailers(Result<Option<HeaderMap>, h2::Error>),
        }
        enum SendPoll {
            Capacity(Option<Result<usize, h2::Error>>),
            Reset(Result<Reason, h2::Error>),
        }

        tokio::select! {
            cmd = cmd_rx.recv() => {
                match cmd {
                    Some(StreamCmd::Write { bytes, end_stream, write_id }) => {
                        if write_closed {
                            post(
                                &mailbox,
                                SessionEvent::WriteDone {
                                    stream_id,
                                    write_id,
                                    error: Some("write after end".to_string()),
                                },
                            );
                        } else {
                            write_queue.push_back(PendingWrite {
                                bytes,
                                end_stream,
                                write_id,
                            });
                        }
                    }
                    Some(StreamCmd::End { write_id }) => {
                        if write_closed {
                            post(
                                &mailbox,
                                SessionEvent::WriteDone {
                                    stream_id,
                                    write_id,
                                    error: None,
                                },
                            );
                        } else {
                            write_queue.push_back(PendingWrite {
                                bytes: Bytes::new(),
                                end_stream: true,
                                write_id,
                            });
                        }
                    }
                    Some(StreamCmd::ReleaseAndPull(release)) => {
                        if release > 0
                            && let RecvPhase::Receiving(recv) = &mut phase
                        {
                            let _ = recv.flow_control().release_capacity(release);
                        }
                        read_allowed = true;
                    }
                    Some(StreamCmd::Reset(code)) => {
                        send_stream.send_reset(Reason::from(code));
                        break;
                    }
                    None => {
                        if !write_closed || !matches!(phase, RecvPhase::Done) {
                            send_stream.send_reset(Reason::CANCEL);
                        }
                        break;
                    }
                }
            }
            send_ev = std::future::poll_fn(|cx| {
                if wait_send {
                    send_stream.poll_capacity(cx).map(SendPoll::Capacity)
                } else {
                    send_stream.poll_reset(cx).map(SendPoll::Reset)
                }
            }), if wait_send || wait_reset => {
                match send_ev {
                    SendPoll::Capacity(cap) => {
                        let mut current = pending_write.take().expect("guarded by wait_send");
                        match cap {
                            Some(Ok(available)) if available > 0 => {
                                let take = available.min(current.bytes.len());
                                let chunk = current.bytes.split_to(take);
                                let done_chunk = current.bytes.is_empty();
                                let eos = done_chunk && current.end_stream;
                                if let Err(error) = send_stream.send_data(chunk, eos) {
                                    let (rst_code, is_remote) = classify_error(&error);
                                    let message = error.to_string();
                                    post(
                                        &mailbox,
                                        SessionEvent::WriteDone {
                                            stream_id,
                                            write_id: current.write_id,
                                            error: Some(message.clone()),
                                        },
                                    );
                                    post(
                                        &mailbox,
                                        SessionEvent::StreamReset {
                                            stream_id,
                                            rst_code,
                                            is_remote,
                                            message,
                                        },
                                    );
                                    break;
                                }
                                if done_chunk {
                                    if current.end_stream {
                                        write_closed = true;
                                    }
                                    post(
                                        &mailbox,
                                        SessionEvent::WriteDone {
                                            stream_id,
                                            write_id: current.write_id,
                                            error: None,
                                        },
                                    );
                                } else {
                                    send_stream.reserve_capacity(current.bytes.len());
                                    pending_write = Some(current);
                                }
                            }
                            Some(Ok(_)) => {
                                send_stream.reserve_capacity(current.bytes.len());
                                pending_write = Some(current);
                            }
                            Some(Err(error)) => {
                                let (rst_code, is_remote) = classify_error(&error);
                                let message = error.to_string();
                                post(
                                    &mailbox,
                                    SessionEvent::WriteDone {
                                        stream_id,
                                        write_id: current.write_id,
                                        error: Some(message.clone()),
                                    },
                                );
                                post(
                                    &mailbox,
                                    SessionEvent::StreamReset {
                                        stream_id,
                                        rst_code,
                                        is_remote,
                                        message,
                                    },
                                );
                                break;
                            }
                            None => {
                                let message = "Stream closed before write completed".to_string();
                                post(
                                    &mailbox,
                                    SessionEvent::WriteDone {
                                        stream_id,
                                        write_id: current.write_id,
                                        error: Some(message.clone()),
                                    },
                                );
                                post(
                                    &mailbox,
                                    SessionEvent::StreamReset {
                                        stream_id,
                                        rst_code: u32::from(Reason::CANCEL),
                                        is_remote: false,
                                        message,
                                    },
                                );
                                break;
                            }
                        }
                    }
                    SendPoll::Reset(reset) => match reset {
                        Ok(reason) => {
                            post(
                                &mailbox,
                                SessionEvent::StreamReset {
                                    stream_id,
                                    rst_code: u32::from(reason),
                                    is_remote: true,
                                    message: format!("Stream closed with error code {reason:?}"),
                                },
                            );
                            break;
                        }
                        Err(error) => {
                            let (rst_code, is_remote) = classify_error(&error);
                            post(
                                &mailbox,
                                SessionEvent::StreamReset {
                                    stream_id,
                                    rst_code,
                                    is_remote,
                                    message: error.to_string(),
                                },
                            );
                            break;
                        }
                    },
                }
            }
            recv_ev = async {
                match &mut phase {
                    RecvPhase::AwaitingResponse(fut) => RecvPoll::Response(fut.await),
                    RecvPhase::Receiving(recv) => RecvPoll::Data(recv.data().await),
                    RecvPhase::AwaitingTrailers(recv) => RecvPoll::Trailers(recv.trailers().await),
                    RecvPhase::Done => std::future::pending().await,
                }
            }, if wait_recv => {
                match recv_ev {
                    RecvPoll::Response(res) => match res {
                        Ok(response) => {
                            let status = response.status().as_u16();
                            let headers = flatten_headers(response.headers());
                            let recv = response.into_body();
                            let eos = recv.is_end_stream();
                            post(
                                &mailbox,
                                SessionEvent::Response {
                                    stream_id,
                                    status,
                                    headers,
                                    end_stream: eos,
                                },
                            );
                            if eos {
                                post(&mailbox, SessionEvent::StreamEnd { stream_id });
                                phase = RecvPhase::Done;
                            } else {
                                phase = RecvPhase::Receiving(recv);
                                // Perform one initial read so empty-body trailers deliver
                                // promptly and the first DATA frame arrives without needing
                                // a separate round trip. Subsequent reads wait for JS pull.
                                read_allowed = true;
                            }
                        }
                        Err(error) => {
                            let (rst_code, is_remote) = classify_error(&error);
                            post(
                                &mailbox,
                                SessionEvent::StreamReset {
                                    stream_id,
                                    rst_code,
                                    is_remote,
                                    message: error.to_string(),
                                },
                            );
                            break;
                        }
                    },
                    RecvPoll::Data(item) => match item {
                        Some(Ok(bytes)) => {
                            if !bytes.is_empty() {
                                read_allowed = false;
                                post(
                                    &mailbox,
                                    SessionEvent::Data {
                                        stream_id,
                                        bytes: bytes.to_vec(),
                                    },
                                );
                            }
                        }
                        None => {
                            if let RecvPhase::Receiving(recv) =
                                std::mem::replace(&mut phase, RecvPhase::Done)
                            {
                                phase = RecvPhase::AwaitingTrailers(recv);
                            }
                        }
                        Some(Err(error)) => {
                            let (rst_code, is_remote) = classify_error(&error);
                            post(
                                &mailbox,
                                SessionEvent::StreamReset {
                                    stream_id,
                                    rst_code,
                                    is_remote,
                                    message: error.to_string(),
                                },
                            );
                            break;
                        }
                    },
                    RecvPoll::Trailers(tr) => match tr {
                        Ok(Some(map)) => {
                            post(
                                &mailbox,
                                SessionEvent::Trailers {
                                    stream_id,
                                    headers: flatten_headers(&map),
                                },
                            );
                            post(&mailbox, SessionEvent::StreamEnd { stream_id });
                            phase = RecvPhase::Done;
                        }
                        Ok(None) => {
                            post(&mailbox, SessionEvent::StreamEnd { stream_id });
                            phase = RecvPhase::Done;
                        }
                        Err(error) => {
                            let (rst_code, is_remote) = classify_error(&error);
                            post(
                                &mailbox,
                                SessionEvent::StreamReset {
                                    stream_id,
                                    rst_code,
                                    is_remote,
                                    message: error.to_string(),
                                },
                            );
                            break;
                        }
                    },
                }
            }
        }
    }
}
