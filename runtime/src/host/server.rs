//! Trillium owns sockets on Tokio workers. Bounded request queues hand only
//! Send connections to the local realm, which retains all engine values.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::rc::Rc;

use std::task::{Context, Poll};
use std::thread::JoinHandle;

use tokio::sync::{mpsc, oneshot};
use trillium::Conn;
pub use trillium::Upgrade;
use trillium_http::HttpConfig;
use trillium_rustls::futures_rustls::TlsAcceptor;

use crate::host::websocket::{Pipes, Ws};

use crate::host::net::{Net, TcpListener};

#[derive(Clone)]
pub enum Writer {
    Bounded(mpsc::Sender<Vec<u8>>),
    Immediate(mpsc::UnboundedSender<Vec<u8>>),
}
impl Writer {
    pub fn try_send(&self, chunk: Vec<u8>) -> Result<(), mpsc::error::TrySendError<Vec<u8>>> {
        match self {
            Self::Bounded(tx) => tx.try_send(chunk),
            Self::Immediate(tx) => tx
                .send(chunk)
                .map_err(|err| mpsc::error::TrySendError::Closed(err.0)),
        }
    }
    pub async fn send(&self, chunk: Vec<u8>) -> Result<(), mpsc::error::SendError<Vec<u8>>> {
        match self {
            Self::Bounded(tx) => tx.send(chunk).await,
            Self::Immediate(tx) => tx.send(chunk),
        }
    }
}
enum Chunks {
    Bounded(mpsc::Receiver<Vec<u8>>),
    Immediate(mpsc::UnboundedReceiver<Vec<u8>>),
}
impl Chunks {
    fn poll(&mut self, cx: &mut Context<'_>) -> Poll<Option<Vec<u8>>> {
        match self {
            Self::Bounded(rx) => rx.poll_recv(cx),
            Self::Immediate(rx) => rx.poll_recv(cx),
        }
    }
}

/// One answer from JS, in the flat shape a connection needs: no engine values, so the connection
/// future can hold it while it does socket work.
pub struct Answer {
    pub status: u16,
    pub status_text: String,
    /// Response headers as a NUL-joined name/value list, which is how pairs cross this boundary.
    pub headers: String,
    pub body: AnswerBody,
}

/// The body of an answer, either in hand or still arriving from the realm.
pub enum AnswerBody {
    /// The whole body, so trillium frames it with its length.
    Bytes(Vec<u8>),
    /// A body written after the head has gone out, framed chunked as it arrives. This is what
    /// server-sent events need: the client sees each chunk when the handler produces it, not when
    /// the handler is done.
    Stream(ChunkReader),
    /// Nothing of our own: the connection stops being HTTP after this answer, and what happens on
    /// it next is the WebSocket loop's business.
    Upgrade,
}

/// How many chunks of a streaming body may be queued ahead of the connection. A handler that
/// ignores backpressure fills this and then waits for the socket instead of holding the whole
/// response in memory.
const STREAM_CHUNKS: usize = 4;

/// Reads a streaming response body out of the channel the realm writes into.
///
/// The end of the body is the sender being dropped, which is what __serve_end does; the channel
/// being closed that way is also how a connection that went away shows up on the writing side.
pub struct ChunkReader {
    chunks: Chunks,
    current: Vec<u8>,
    offset: usize,
}

impl futures_lite::AsyncRead for ChunkReader {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut [u8],
    ) -> Poll<io::Result<usize>> {
        loop {
            if self.offset < self.current.len() {
                let take = (self.current.len() - self.offset).min(buf.len());
                buf[..take].copy_from_slice(&self.current[self.offset..self.offset + take]);
                self.offset += take;
                return Poll::Ready(Ok(take));
            }
            if buf.is_empty() {
                return Poll::Ready(Ok(0));
            }
            match self.chunks.poll(cx) {
                Poll::Ready(Some(chunk)) => {
                    self.current = chunk;
                    self.offset = 0;
                }
                Poll::Ready(None) => return Poll::Ready(Ok(0)),
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}

/// The realm side of a server: which request is waiting for which answer.
///
/// The JS side names a request by the id it was given, so an answer that arrives long after the
/// call returned still finds its connection. A request whose answer has already arrived is found
/// in the map and sent immediately, which is what makes a synchronous handler cost no await.
#[derive(Default)]
pub struct State {
    next: Cell<u64>,
    waiting: RefCell<BTreeMap<u64, mpsc::Sender<Result<Answer, String>>>>,
    /// The realm's request dispatcher, installed with the server module. Looked up once so a
    /// request never pays for a property lookup.
    pub dispatch: RefCell<Option<tachyon::engine::api::core::CallableRef>>,
    /// Streaming answers in flight: the end the realm writes chunks into, by request id.
    streams: RefCell<BTreeMap<u64, Writer>>,
    /// WebSocket sockets, by the id the realm named them.
    ws: RefCell<BTreeMap<u64, Rc<Ws>>>,
    /// Handshakes that have not been upgraded yet, by the client's key, and the ends their frame
    /// loop will take.
    ws_keys: RefCell<BTreeMap<String, u64>>,
    ws_pipes: RefCell<BTreeMap<u64, Pipes>>,
    next_ws: Cell<u64>,
    /// How this worker's accept loop is told to stop, so a realm can ask for it from the inside
    /// (xmas:server's own stop()). Unset for a realm nobody is serving on, such as a test.
    stop_signal: RefCell<Option<mpsc::Sender<()>>>,
}

impl State {
    /// Record how to stop the accept loop this realm is served by. Called once, before the first
    /// request, by the worker that built the realm.
    pub fn set_stop_signal(&self, stop: mpsc::Sender<()>) {
        *self.stop_signal.borrow_mut() = Some(stop);
    }

    /// Ask this realm's accept loop to stop taking new connections. Connections already accepted
    /// finish on their own; this only closes the door. A no-op when nothing is serving this realm.
    pub fn stop_serving(&self) {
        if let Some(stop) = self.stop_signal.borrow().as_ref() {
            let _ = stop.try_send(());
        }
    }

    /// Reserve a slot for one request. The id is what JS hands back to __serve_respond.
    pub fn open(&self) -> (u64, mpsc::Receiver<Result<Answer, String>>) {
        let id = self.next.get();
        self.next.set(id + 1);
        let (sender, receiver) = mpsc::channel(1);
        self.waiting.borrow_mut().insert(id, sender);
        (id, receiver)
    }

    /// Deliver an answer. Returns false when nothing is waiting under that id, which means the
    /// connection is already gone and the answer has nowhere to land.
    pub fn settle(&self, id: u64, outcome: Result<Answer, String>) -> bool {
        match self.waiting.borrow_mut().remove(&id) {
            Some(sender) => sender.try_send(outcome).is_ok(),
            None => false,
        }
    }

    /// Forget a slot: the connection gave up before the answer arrived.
    pub fn close(&self, id: u64) {
        self.waiting.borrow_mut().remove(&id);
        self.streams.borrow_mut().remove(&id);
    }

    /// Forget only the slot. A streaming answer outlives the slot that carried its head: the body
    /// is still being written, so its channel has to stay open until it ends.
    pub fn forget(&self, id: u64) {
        self.waiting.borrow_mut().remove(&id);
    }

    /// Start a streaming answer. The head is settled by the caller; the body is written into the
    /// returned sender, and the reader is what trillium frames onto the connection.
    pub fn open_stream(&self, id: u64) -> (Writer, ChunkReader) {
        let (sender, receiver) = mpsc::channel(STREAM_CHUNKS);
        let sender = Writer::Bounded(sender);
        self.streams.borrow_mut().insert(id, sender.clone());
        (
            sender,
            ChunkReader {
                chunks: Chunks::Bounded(receiver),
                current: Vec::new(),
                offset: 0,
            },
        )
    }

    /// Start a streaming answer whose writer is never blocked. node:http's res.write() answers
    /// with a boolean and cannot wait for room, so a chunk the connection has not taken yet sits
    /// in the queue instead of being refused.
    pub fn open_stream_nowait(&self, id: u64) -> (Writer, ChunkReader) {
        let (sender, receiver) = mpsc::unbounded_channel();
        let sender = Writer::Immediate(sender);
        self.streams.borrow_mut().insert(id, sender.clone());
        (
            sender,
            ChunkReader {
                chunks: Chunks::Immediate(receiver),
                current: Vec::new(),
                offset: 0,
            },
        )
    }

    /// The writing end of a streaming answer, if it is still open.
    pub fn stream(&self, id: u64) -> Option<Writer> {
        self.streams.borrow().get(&id).cloned()
    }

    /// End a streaming body: dropping the sender is what the reader sees as the end.
    pub fn end_stream(&self, id: u64) {
        self.streams.borrow_mut().remove(&id);
    }

    /// Register a socket the realm asked for, and compute the accept value its handler answers the
    /// handshake with. The client's key is how the upgrade, when it arrives, finds its socket.
    pub fn open_ws(&self, key: &str) -> (u64, String) {
        let id = self.next_ws.get();
        self.next_ws.set(id + 1);
        let accept = crate::host::websocket::accept_for(key);
        let (ws, pipes) = Ws::new(accept.clone());
        self.ws.borrow_mut().insert(id, ws);
        self.ws_pipes.borrow_mut().insert(id, pipes);
        self.ws_keys.borrow_mut().insert(key.to_string(), id);
        (id, accept)
    }

    /// Register an outbound client socket and return its id, realm handle, and frame-loop pipes.
    pub fn open_client_ws(&self) -> (u64, Rc<Ws>, Pipes) {
        let id = self.next_ws.get();
        self.next_ws.set(id + 1);
        let (ws, pipes) = Ws::new(String::new());
        self.ws.borrow_mut().insert(id, Rc::clone(&ws));
        (id, ws, pipes)
    }

    /// The socket and its frame-loop ends for this handshake, once the connection has upgraded.
    pub fn take_ws(&self, key: &str) -> Option<(Rc<Ws>, Pipes)> {
        let id = self.ws_keys.borrow_mut().remove(key)?;
        let ws = self.ws.borrow().get(&id).cloned()?;
        let pipes = self.ws_pipes.borrow_mut().remove(&id)?;
        Some((ws, pipes))
    }

    /// One socket the realm is holding, by the id it named it.
    pub fn ws(&self, id: u64) -> Option<Rc<Ws>> {
        self.ws.borrow().get(&id).cloned()
    }

    /// Drop a socket for good: the realm is done with it.
    pub fn forget_ws(&self, id: u64) {
        self.ws.borrow_mut().remove(&id);
        self.ws_pipes.borrow_mut().remove(&id);
        self.ws_keys.borrow_mut().retain(|_, value| *value != id);
    }
}

/// A running server. Dropping it stops accepting and drops the connections in flight.
pub struct Server {
    addr: SocketAddr,
    stop: Vec<mpsc::Sender<()>>,
    threads: Vec<JoinHandle<()>>,
}

impl Server {
    /// The address actually bound, which is how a caller discovers a port it asked for as 0.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Stop accepting and wait for the worker threads. A connection that is still open is dropped
    /// with its worker, which is what a test wants; a real deployment drains with a deadline.
    pub fn stop(&mut self) {
        for stop in self.stop.drain(..) {
            let _ = stop.try_send(());
        }
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

/// What happens to a connection that stopped being HTTP. One per worker, built on the worker's
/// thread, so it can hold the realm that owns the sockets on those connections.
pub type Upgraded = Box<dyn Fn(Upgrade)>;

/// An upgrade handler for a server that has nothing to do with upgraded connections.
pub fn no_upgrade() -> Upgraded {
    Box::new(|_| {})
}

/// Serve on addr with one worker thread per core, each with its own listener and its own handler.
///
/// make is called once per worker, on that worker's own thread, so whatever the handler holds is
/// built where it will run. A worker binds its own SO_REUSEPORT listener into the same group, so
/// the kernel decides which worker gets a connection and no userspace hand-off is needed.
///
/// On a platform where SO_REUSEPORT does not distribute connections the extra workers still work,
/// they just do not share the load as evenly; one worker is the safe choice there.
pub fn serve<F, H, Fut>(addr: &str, workers: usize, make: F) -> io::Result<Server>
where
    F: Fn(usize, mpsc::Sender<()>) -> (H, Upgraded) + Send + Sync + Clone + 'static,
    H: Fn(Conn) -> Fut + 'static,
    Fut: Future<Output = Conn> + 'static,
{
    let workers = workers.max(1);
    // Bind here so a port of 0 resolves once, and so a bad address fails in the caller rather than
    // in a worker thread nobody is watching. One worker needs no reuseport group, and asking for
    // one on port 0 lets two servers land on the same port, which is a test's worst nightmare.
    let mut prebound = Some(if workers == 1 {
        Net.listen(addr)?
    } else {
        Net.listen_reuseport(addr)?
    });
    let bound = Net::local_addr(prebound.as_ref().expect("just bound"))?;

    let mut stop_channels = Vec::with_capacity(workers);
    let mut threads = Vec::with_capacity(workers);

    for index in 0..workers {
        let own = if index == 0 { prebound.take() } else { None };
        let (stop, stopped) = mpsc::channel::<()>(1);
        let make = make.clone();
        let name = format!("xmas-http-{index}");
        let in_worker = stop.clone();
        let thread = std::thread::Builder::new().name(name).spawn(move || {
            let listener = match own {
                Some(listener) => listener,
                None => match Net.listen_reuseport(&bound.to_string()) {
                    Ok(listener) => listener,
                    Err(error) => {
                        eprintln!("worker {index} could not bind {bound}: {error}");
                        return;
                    }
                },
            };
            work(listener, make, index, in_worker, stopped);
        })?;
        stop_channels.push(stop);
        threads.push(thread);
    }

    Ok(Server {
        addr: bound,
        stop: stop_channels,
        threads,
    })
}

/// A worker drives realm-owned futures locally, including the JS job pump.
fn work<F, H, Fut>(
    listener: TcpListener,
    make: F,
    index: usize,
    stop: mpsc::Sender<()>,
    stopped: mpsc::Receiver<()>,
) where
    F: Fn(usize, mpsc::Sender<()>) -> (H, Upgraded),
    H: Fn(Conn) -> Fut + 'static,
    Fut: Future<Output = Conn> + 'static,
{
    let local = tokio::task::LocalSet::new();
    crate::host::block_on(local.run_until(async move {
        let (handler, upgraded) = make(index, stop);
        dispatch(listener, None, stopped, move |event| match event {
            Incoming::Request(conn, tx) => {
                let result = handler(conn);
                tokio::task::spawn_local(reply(result, tx));
            }
            Incoming::Upgrade(upgrade) => upgraded(upgrade),
        })
        .await;
    }));
}

pub(crate) enum Incoming {
    Request(Conn, oneshot::Sender<Conn>),
    Upgrade(Upgrade),
}

pub(crate) async fn reply(answer: impl Future<Output = Conn>, mut tx: oneshot::Sender<Conn>) {
    tokio::select! {
        _=tx.closed()=>{},
        conn=answer=>{let _=tx.send(conn);}
    }
}
pub(crate) struct ServerName(pub String);
struct WireHeaders(trillium_http::Headers);
pub(crate) fn wire_headers(conn: &Conn) -> &trillium_http::Headers {
    conn.state::<WireHeaders>()
        .map_or_else(|| conn.request_headers(), |headers| &headers.0)
}
struct Forward(mpsc::Sender<Incoming>);
impl trillium::Handler for Forward {
    async fn run(&self, conn: Conn) -> Conn {
        // Keep the actual transport here, so tearing down the realm mid-request
        // is an ordinary 503 rather than a lost connection or a panic.
        let mut conn = conn;
        let body = match conn
            .request_body()
            .with_max_len(128 * 1024 * 1024)
            .read_bytes()
            .await
        {
            Ok(body) => body,
            Err(err) => {
                return conn
                    .with_status(400)
                    .with_body(format!("could not read the request body: {err}"));
            }
        };
        let body_len = body.len();
        let mut request = Conn::from(trillium_http::Conn::new_synthetic(
            conn.method(),
            conn.path_and_query(),
            body,
        ));
        request.set_peer_ip(conn.peer_ip());
        *request.request_headers_mut() = conn.request_headers().clone();
        // The wire reader has already sent 100 Continue and decoded chunk framing.
        // Synthetic transports cannot write an interim response. Keep original
        // headers for JS, but do not repeat these protocol steps on the realm.
        let headers = request.request_headers_mut();
        let continued = headers.remove("expect").is_some();
        if headers.remove("transfer-encoding").is_some() || continued {
            request.insert_state(WireHeaders(conn.request_headers().clone()));
            request
                .request_headers_mut()
                .insert("content-length", body_len.to_string());
        }
        if conn.is_secure() {
            let name = Cell::new(None);
            let inner = conn
                .into_inner::<Box<dyn trillium::Transport>>()
                .map_transport(|transport| {
                    name.set(server_name(&*transport));
                    transport
                });
            conn = Conn::from(inner);
            if let Some(name) = name.take() {
                request.insert_state(ServerName(name));
            }
        }
        let (tx, rx) = oneshot::channel();
        if self.0.send(Incoming::Request(request, tx)).await.is_err() {
            return conn.with_status(503);
        }
        let Ok(mut response) = rx.await else {
            return conn.with_status(503);
        };
        if let Some(status) = response.status() {
            conn.set_status(status);
        }
        *conn.response_headers_mut() = std::mem::take(response.response_headers_mut());
        if let Some(body) = response.take_response_body() {
            conn.set_body(body);
        }
        if response
            .into_inner::<Box<dyn trillium::Transport>>()
            .should_upgrade()
        {
            conn.upgrade()
        } else {
            conn
        }
    }
    fn has_upgrade(&self, _: &Upgrade) -> bool {
        true
    }
    async fn upgrade(&self, upgrade: Upgrade) {
        let _ = self.0.send(Incoming::Upgrade(upgrade)).await;
    }
}
fn server_name(transport: &dyn std::any::Any) -> Option<String> {
    use trillium_tokio::{TokioTransport, async_compat::Compat};
    type TcpTransport = TokioTransport<Compat<tokio::net::TcpStream>>;
    #[cfg(unix)]
    type Wire =
        trillium_tokio::Binding<TcpTransport, TokioTransport<Compat<tokio::net::UnixStream>>>;
    #[cfg(not(unix))]
    type Wire = TcpTransport;
    let tls = transport.downcast_ref::<trillium_rustls::RustlsServerTransport<Wire>>()?;
    tls.as_ref().server_name().map(str::to_owned)
}
// Bound the TLS handshake without taking over Trillium's accept loop.
#[derive(Clone)]
struct TimedTls(trillium_rustls::RustlsAcceptor);

impl<T: trillium::Transport> trillium_server_common::Acceptor<T> for TimedTls {
    type Output = trillium_rustls::RustlsServerTransport<T>;
    type Error = io::Error;

    async fn accept(&self, input: T) -> io::Result<Self::Output> {
        tokio::time::timeout(std::time::Duration::from_secs(10), self.0.accept(input))
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "TLS handshake timed out"))?
    }
}

struct Shutdown(trillium_tokio::Swansong);
impl Drop for Shutdown {
    fn drop(&mut self) {
        drop(self.0.shut_down());
    }
}

pub(crate) async fn dispatch<T>(
    listener: TcpListener,
    tls: Option<TlsAcceptor>,
    mut stop: mpsc::Receiver<T>,
    mut next: impl FnMut(Incoming),
) -> Option<T> {
    let (tx, mut rx) = mpsc::channel(64);
    let config = trillium_tokio::config()
        .without_signals()
        .with_nodelay()
        .with_prebound_server(listener)
        .with_http_config(HttpConfig::default().with_received_body_max_len(128 * 1024 * 1024));
    let handle = match tls {
        Some(tls) => config
            .with_acceptor(TimedTls(tls.into()))
            .spawn(Forward(tx)),
        None => config.spawn(Forward(tx)),
    };
    let _guard = Shutdown(handle.swansong());
    let result = loop {
        tokio::select! {
            command=stop.recv()=>break command,
            event=rx.recv()=>match event { Some(event)=>next(event),None=>break None },
        }
    };
    drop(rx);
    let _ = tokio::time::timeout(std::time::Duration::from_millis(100), handle.shut_down()).await;
    result
}
