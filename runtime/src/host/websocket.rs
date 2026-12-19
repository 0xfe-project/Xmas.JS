//! WebSocket over an upgraded connection: the frame codec, and the loop that runs it.
//!
//! trillium hands over an Upgrade once the 101 head has gone out. That is a plain byte stream with
//! no framing at all, so everything WebSocket lives here: the accept value for the handshake, the
//! frame header, masking (a client masks, a server does not), fragmentation, and the ping, pong and
//! close control frames.
//!
//! The loop runs on the worker thread next to the realm, so that a message never has to cross a
//! thread to reach JS: it goes into a queue that __ws_read pulls from. The loop stops reading the
//! socket while that queue is full, which is the only backpressure a socket gives you.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io;
use std::rc::Rc;

use futures_lite::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio_util::compat::TokioAsyncReadCompatExt;
use trillium::Upgrade;

use crate::host::pending::{Job, Payload};

use crate::host::tls::ClientOptions;

/// Not a wire opcode: the handshake is done, which is the JS side's cue to fire open.
pub const OP_OPEN: u8 = 0x00;
/// Not a wire opcode: connection or handshake failure delivered to JS as an error event.
pub const OP_ERROR: u8 = 0x0f;
const OP_CONTINUATION: u8 = 0x00;
const OP_TEXT: u8 = 0x01;
const OP_BINARY: u8 = 0x02;
const OP_CLOSE: u8 = 0x08;
const OP_PING: u8 = 0x09;
const OP_PONG: u8 = 0x0A;

/// How many messages may wait for the JS side before the socket stops being read.
const QUEUE: usize = 32;
/// A message bigger than this is refused rather than buffered; a peer can send a length and then
/// take its time, and nothing here should be talked into an arbitrary allocation.
const MAX_MESSAGE: usize = 128 << 20;

/// The accept value of the handshake: base64 of sha1 over the client's key and the fixed GUID.
pub fn accept_for(key: &str) -> String {
    use sha1::{Digest, Sha1};
    let mut hasher = Sha1::new();
    hasher.update(key.as_bytes());
    hasher.update(b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
    let digest = hasher.finalize();
    crate::modules::buffer::base64_encode(&digest)
}

/// One socket, seen from the realm side: the queue JS pulls from, and the queue it pushes into.
pub struct Ws {
    pub accept: String,
    inbound: RefCell<VecDeque<Vec<u8>>>,
    waiting: RefCell<Option<Job>>,
    outbox: mpsc::UnboundedSender<Vec<u8>>,
    room: mpsc::Sender<()>,
    ended: Cell<bool>,
}

/// The ends the frame loop holds. They are taken out of the state before the loop starts, so the
/// realm side cannot move them anywhere.
pub struct Pipes {
    outgoing: mpsc::UnboundedReceiver<Vec<u8>>,
    roomed: mpsc::Receiver<()>,
}

impl Ws {
    /// A socket waiting for its connection, plus the ends the frame loop will take.
    pub fn new(accept: String) -> (Rc<Ws>, Pipes) {
        // Unbounded: a handler that sends faster than the wire takes it buffers here. The other
        // end of a JS send would be a promise, and deno's socket.send is not one.
        let (outbox, outgoing) = mpsc::unbounded_channel();
        let (room, roomed) = mpsc::channel(1);
        let ws = Rc::new(Ws {
            accept,
            inbound: RefCell::new(VecDeque::new()),
            waiting: RefCell::new(None),
            outbox,
            room,
            ended: Cell::new(false),
        });
        (ws, Pipes { outgoing, roomed })
    }

    /// Hand a message to the JS side: straight to a parked read, or to the queue.
    pub fn deliver(&self, message: Vec<u8>) {
        match self.waiting.borrow_mut().take() {
            Some(job) => job.finish(Ok(Payload::Bytes(message))),
            None => self.inbound.borrow_mut().push_back(message),
        }
    }

    /// One message for the JS side, if there is one waiting.
    pub fn pull(&self) -> Option<Vec<u8>> {
        let message = self.inbound.borrow_mut().pop_front();
        if message.is_some() {
            // Reading made room, so the frame loop can take the socket again.
            let _ = self.room.try_send(());
        }
        message
    }

    /// The frame loop is finished: no more messages are coming, and a parked read has to hear it.
    pub fn end(&self) {
        self.ended.set(true);
        if let Some(job) = self.waiting.borrow_mut().take() {
            job.finish(Ok(Payload::Text("closed".to_string())));
        }
    }

    /// True once the connection is gone, or once a read parked and was answered "closed".
    pub fn ended(&self) -> bool {
        self.ended.get()
    }

    pub fn queued(&self) -> usize {
        self.inbound.borrow().len()
    }

    pub fn park(&self, job: Job) {
        *self.waiting.borrow_mut() = Some(job);
    }

    pub fn waiting(&self) -> bool {
        self.waiting.borrow().is_some()
    }

    /// Queue a message for the wire. False when the connection is already gone.
    pub fn send(&self, message: Vec<u8>) -> bool {
        self.outbox.send(message).is_ok()
    }
}

/// Run one upgraded server connection until it ends.
pub async fn serve(ws: Rc<Ws>, pipes: Pipes, upgrade: Upgrade) {
    let (initial_buf, transport) = upgrade.into_transport();
    run_loop(ws, pipes, transport, false, initial_buf, vec![OP_OPEN]).await;
}

/// Connect an outbound client WebSocket to `url`, run the HTTP/1.1 upgrade handshake, and run the frame loop.
pub async fn connect(
    ws: Rc<Ws>,
    pipes: Pipes,
    url: String,
    protocols: Vec<String>,
    extra_headers: Vec<(String, String)>,
) {
    if let Err(reason) =
        connect_inner(Rc::clone(&ws), pipes, &url, &protocols, &extra_headers).await
    {
        ws.deliver(with_opcode(OP_ERROR, reason.into_bytes()));
        ws.end();
    }
}

async fn connect_inner(
    ws: Rc<Ws>,
    pipes: Pipes,
    url: &str,
    protocols: &[String],
    extra_headers: &[(String, String)],
) -> Result<(), String> {
    let parsed = url::Url::parse(url).map_err(|e| format!("websocket: invalid url: {e}"))?;
    let tls = match parsed.scheme() {
        "ws" => false,
        "wss" => true,
        other => return Err(format!("websocket: unsupported scheme '{other}'")),
    };
    let host = parsed
        .host_str()
        .filter(|h| !h.is_empty())
        .ok_or_else(|| "websocket: missing host".to_string())?;
    let host_clean = host.trim_start_matches('[').trim_end_matches(']');
    let default_port = if tls { 443 } else { 80 };
    let port = parsed.port().unwrap_or(default_port);
    let host_header = if parsed.port().is_some_and(|p| p != default_port) {
        format!("{host}:{port}")
    } else {
        host.to_owned()
    };
    let path = if parsed.path().is_empty() {
        "/"
    } else {
        parsed.path()
    };
    let target = match parsed.query() {
        Some(q) => format!("{path}?{q}"),
        None => path.to_owned(),
    };

    let tcp = tokio::net::TcpStream::connect((host_clean, port))
        .await
        .map_err(|e| format!("websocket: connect {host}:{port}: {e}"))?;
    let _ = tcp.set_nodelay(true);
    let tcp = tcp.compat();

    if tls {
        let config = crate::host::tls::client_config(&ClientOptions::default())?;
        let connector = trillium_rustls::futures_rustls::TlsConnector::from(config);
        let server_name = rustls::pki_types::ServerName::try_from(host_clean.to_owned())
            .map_err(|e| format!("websocket: invalid TLS server name '{host_clean}': {e}"))?;
        let tls_stream = connector
            .connect(server_name, tcp)
            .await
            .map_err(|e| format!("websocket: tls handshake: {e}"))?;
        handshake_and_run(
            ws,
            pipes,
            tls_stream,
            &target,
            &host_header,
            protocols,
            extra_headers,
        )
        .await
    } else {
        handshake_and_run(
            ws,
            pipes,
            tcp,
            &target,
            &host_header,
            protocols,
            extra_headers,
        )
        .await
    }
}

async fn handshake_and_run<S: AsyncRead + AsyncWrite + Unpin>(
    ws: Rc<Ws>,
    pipes: Pipes,
    mut stream: S,
    target: &str,
    host_header: &str,
    protocols: &[String],
    extra_headers: &[(String, String)],
) -> Result<(), String> {
    let (initial_buf, negotiated) =
        client_handshake(&mut stream, target, host_header, protocols, extra_headers).await?;
    let mut open_payload = vec![OP_OPEN];
    if let Some(proto) = negotiated {
        open_payload.extend_from_slice(proto.as_bytes());
    }
    run_loop(ws, pipes, stream, true, initial_buf, open_payload).await;
    Ok(())
}

async fn client_handshake<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    target: &str,
    host_header: &str,
    protocols: &[String],
    extra_headers: &[(String, String)],
) -> Result<(Vec<u8>, Option<String>), String> {
    let mut nonce = [0u8; 16];
    getrandom::fill(&mut nonce).map_err(|e| format!("websocket: getrandom: {e}"))?;
    let key = crate::modules::buffer::base64_encode(&nonce);
    let expected_accept = accept_for(&key);

    let mut request = format!(
        "GET {target} HTTP/1.1\r\nHost: {host_header}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n"
    );
    if !protocols.is_empty() {
        request.push_str(&format!(
            "Sec-WebSocket-Protocol: {}\r\n",
            protocols.join(", ")
        ));
    }
    for (name, value) in extra_headers {
        if name.contains(['\r', '\n']) || value.contains(['\r', '\n']) {
            return Err("websocket: header contains CR/LF".to_string());
        }
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str("\r\n");

    stream
        .write_all(request.as_bytes())
        .await
        .map_err(|e| format!("websocket: write handshake: {e}"))?;
    stream
        .flush()
        .await
        .map_err(|e| format!("websocket: flush handshake: {e}"))?;

    const MAX_HEAD: usize = 64 * 1024;
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 2048];
    let head_end = loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        if buf.len() >= MAX_HEAD {
            return Err("websocket: handshake response headers too large".to_string());
        }
        let read = stream
            .read(&mut chunk)
            .await
            .map_err(|e| format!("websocket: read handshake: {e}"))?;
        if read == 0 {
            return Err("websocket: connection closed before handshake completed".to_string());
        }
        buf.extend_from_slice(&chunk[..read]);
    };

    let head = String::from_utf8_lossy(&buf[..head_end]);
    let trailing = buf[head_end + 4..].to_vec();

    let mut lines = head.split("\r\n");
    let status_line = lines
        .next()
        .ok_or_else(|| "websocket: empty handshake response".to_string())?;
    let mut status_parts = status_line.split_whitespace();
    let version = status_parts.next().unwrap_or("");
    let status_code = status_parts.next().unwrap_or("");
    if !version.starts_with("HTTP/") || status_code != "101" {
        return Err(format!(
            "websocket: unexpected server response: {status_line}"
        ));
    }

    let mut has_upgrade = false;
    let mut has_connection = false;
    let mut accept = None;
    let mut negotiated = None;

    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("upgrade") {
            has_upgrade = value.eq_ignore_ascii_case("websocket");
        } else if name.eq_ignore_ascii_case("connection") {
            has_connection = value
                .split(',')
                .any(|token| token.trim().eq_ignore_ascii_case("upgrade"));
        } else if name.eq_ignore_ascii_case("sec-websocket-accept") {
            accept = Some(value.to_string());
        } else if name.eq_ignore_ascii_case("sec-websocket-protocol") {
            negotiated = Some(value.to_string());
        }
    }

    if !has_upgrade || !has_connection {
        return Err("websocket: server response missing Upgrade/Connection headers".to_string());
    }
    if accept.as_deref() != Some(expected_accept.as_str()) {
        return Err("websocket: invalid Sec-WebSocket-Accept header".to_string());
    }
    if let Some(ref proto) = negotiated
        && (protocols.is_empty() || !protocols.iter().any(|p| p == proto))
    {
        return Err(format!(
            "websocket: server chose unrequested subprotocol '{proto}'"
        ));
    }

    Ok((trailing, negotiated))
}

async fn run_loop<S: AsyncRead + AsyncWrite + Unpin>(
    ws: Rc<Ws>,
    mut pipes: Pipes,
    mut stream: S,
    mask_outgoing: bool,
    initial_buf: Vec<u8>,
    open_payload: Vec<u8>,
) {
    // The handshake went out; the JS side fires open when it sees this.
    ws.deliver(open_payload);

    let mut reader = Reader {
        buf: initial_buf,
        pos: 0,
    };
    let mut outgoing: VecDeque<Vec<u8>> = VecDeque::new();
    let mut assembling: Option<(u8, Vec<u8>)> = None;
    let mut closing = false;

    loop {
        // Everything JS asked to write, in order, each frame written whole.
        loop {
            let next = match outgoing.pop_front() {
                Some(message) => Some(message),
                None => pipes.outgoing.try_recv().ok(),
            };
            let Some(message) = next else { break };
            if message.first() == Some(&OP_CLOSE) {
                closing = true;
            }
            if write_frame(&mut stream, &message, mask_outgoing)
                .await
                .is_err()
            {
                ws.end();
                return;
            }
        }
        if stream.flush().await.is_err() {
            ws.end();
            return;
        }

        // Stop reading while the JS side is behind; the socket is the only place left to push back.
        while ws.queued() >= QUEUE && !ws.waiting() {
            if pipes.roomed.recv().await.is_none() {
                ws.end();
                return;
            }
        }

        let next = tokio::select! {
            frame=reader.frame(&mut stream)=>frame.map(Next::Frame),
            message=pipes.outgoing.recv()=>message.map(Next::Out),
        };

        match next {
            None => {
                ws.end();
                return;
            }
            Some(Next::Out(message)) => outgoing.push_back(message),
            Some(Next::Frame(frame)) => {
                match frame.opcode {
                    OP_TEXT | OP_BINARY => {
                        if frame.payload.len() > MAX_MESSAGE {
                            ws.end();
                            return;
                        }
                        if frame.fin {
                            ws.deliver(with_opcode(frame.opcode, frame.payload));
                        } else {
                            assembling = Some((frame.opcode, frame.payload));
                        }
                    }
                    OP_CONTINUATION => {
                        let Some((opcode, mut payload)) = assembling.take() else {
                            // A continuation with nothing to continue is a protocol error.
                            ws.end();
                            return;
                        };
                        if payload.len() + frame.payload.len() > MAX_MESSAGE {
                            ws.end();
                            return;
                        }
                        payload.extend_from_slice(&frame.payload);
                        if frame.fin {
                            ws.deliver(with_opcode(opcode, payload));
                        } else {
                            assembling = Some((opcode, payload));
                        }
                    }
                    OP_PING => {
                        outgoing.push_back(with_opcode(OP_PONG, frame.payload));
                    }
                    OP_PONG => {}
                    OP_CLOSE => {
                        // Echo the code back, hand the close to JS, and let the connection go.
                        outgoing.push_back(with_opcode(OP_CLOSE, frame.payload.clone()));
                        ws.deliver(with_opcode(OP_CLOSE, frame.payload));
                        while let Some(message) = outgoing.pop_front() {
                            let _ = write_frame(&mut stream, &message, mask_outgoing).await;
                        }
                        let _ = stream.flush().await;
                        ws.end();
                        return;
                    }
                    _ => {
                        // An opcode nobody defined: nothing sensible to do with it.
                        ws.end();
                        return;
                    }
                }
            }
        }

        if closing && ws.queued() == 0 {
            // The close frame is on the wire and there is nothing left to say.
            ws.end();
            return;
        }
    }
}

enum Next {
    Frame(Frame),
    Out(Vec<u8>),
}

fn with_opcode(opcode: u8, payload: Vec<u8>) -> Vec<u8> {
    let mut message = Vec::with_capacity(payload.len() + 1);
    message.push(opcode);
    message.extend_from_slice(&payload);
    message
}

struct Frame {
    fin: bool,
    opcode: u8,
    payload: Vec<u8>,
}

/// Reads one frame at a time, keeping everything it has already taken off the socket.
///
/// The buffered form is what makes this safe to cancel: this read is raced against the outgoing
/// queue, and a race that ends in the other branch drops the future mid-frame. Bytes are appended
/// to the buffer before the next await, so a dropped future loses nothing and the next call carries
/// on where this one stopped.
#[derive(Default)]
struct Reader {
    buf: Vec<u8>,
    pos: usize,
}

impl Reader {
    async fn frame<S: futures_lite::AsyncRead + Unpin>(&mut self, stream: &mut S) -> Option<Frame> {
        // Two bytes say how long the rest of the header is.
        self.need(stream, 2).await?;
        let b0 = self.buf[self.pos];
        let b1 = self.buf[self.pos + 1];
        let masked = b1 & 0x80 != 0;
        let short = (b1 & 0x7f) as usize;
        let extra = match short {
            126 => 2,
            127 => 8,
            _ => 0,
        };
        let head = 2 + extra + if masked { 4 } else { 0 };
        self.need(stream, head).await?;

        let start = self.pos;
        let length = match extra {
            0 => short,
            2 => {
                let mut bytes = [0u8; 2];
                bytes.copy_from_slice(&self.buf[start + 2..start + 4]);
                u16::from_be_bytes(bytes) as usize
            }
            _ => {
                let mut bytes = [0u8; 8];
                bytes.copy_from_slice(&self.buf[start + 2..start + 10]);
                u64::from_be_bytes(bytes) as usize
            }
        };
        // Nothing here may be talked into an allocation by a length a peer made up.
        if length > MAX_MESSAGE {
            return None;
        }

        self.need(stream, head + length).await?;
        let mut payload = self.buf[start + head..start + head + length].to_vec();
        if masked {
            let mut key = [0u8; 4];
            key.copy_from_slice(&self.buf[start + 2 + extra..start + 2 + extra + 4]);
            for (index, byte) in payload.iter_mut().enumerate() {
                *byte ^= key[index % 4];
            }
        }

        self.pos = start + head + length;
        // Keep the buffer from growing forever on a long connection.
        if self.pos > 1 << 16 {
            self.buf.drain(..self.pos);
            self.pos = 0;
        }

        Some(Frame {
            fin: b0 & 0x80 != 0,
            opcode: b0 & 0x0f,
            payload,
        })
    }

    /// Fill the buffer until it holds n bytes from the read point.
    async fn need<S: futures_lite::AsyncRead + Unpin>(
        &mut self,
        stream: &mut S,
        n: usize,
    ) -> Option<()> {
        while self.buf.len() - self.pos < n {
            let mut chunk = [0u8; 8192];
            let read = stream.read(&mut chunk).await.ok()?;
            if read == 0 {
                return None;
            }
            self.buf.extend_from_slice(&chunk[..read]);
        }
        Some(())
    }
}

/// One frame out: clients mask every frame (RFC 6455 §5.3), servers never do; every frame is final.
async fn write_frame<S: AsyncWriteExt + Unpin>(
    stream: &mut S,
    message: &[u8],
    mask: bool,
) -> io::Result<()> {
    let Some((&opcode, payload)) = message.split_first() else {
        return Ok(());
    };
    let mask_bit = if mask { 0x80u8 } else { 0x00u8 };
    let len = payload.len();
    let extra = if len < 126 {
        0
    } else if len <= u16::MAX as usize {
        2
    } else {
        8
    };
    let mut frame = Vec::with_capacity(2 + extra + if mask { 4 } else { 0 } + len);
    frame.push(0x80 | opcode);
    if len < 126 {
        frame.push(mask_bit | len as u8);
    } else if len <= u16::MAX as usize {
        frame.push(mask_bit | 126);
        frame.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        frame.push(mask_bit | 127);
        frame.extend_from_slice(&(len as u64).to_be_bytes());
    }
    if mask {
        let mut key = [0u8; 4];
        getrandom::fill(&mut key).map_err(|e| io::Error::other(format!("getrandom: {e}")))?;
        frame.extend_from_slice(&key);
        for (i, b) in payload.iter().enumerate() {
            frame.push(b ^ key[i % 4]);
        }
    } else {
        frame.extend_from_slice(payload);
    }
    stream.write_all(&frame).await
}
