//! sockets: connect() from the WinterCG sockets proposal, spelled the way cloudflare:sockets
//! spells it.
//!
//! There is no socket object on the JS side: a socket is an id, a ReadableStream and a
//! WritableStream built in js/sockets.js. A read happens because a reader asked for a chunk, a
//! write happens because a writer wrote one, so nothing here runs a loop per socket and nothing
//! buffers bytes the caller did not ask for.
//!
//! A UDPSocket is the same arrangement one step down: no connection, so the ids point at a bound
//! datagram socket, every read is one datagram and every write is one datagram. Message edges are
//! what the caller asked for, so the queue keeps them: an empty datagram is still a datagram.
//!
//! Name resolution is Tokio's, on a blocking thread, which is why there is no dns module under all
//! this. There is no TLS: secureTransport 'on' is refused rather than half done.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::net::Shutdown;
use std::rc::Rc;
use std::sync::Arc;

use tachyon::engine::api::core::{
    Context, JsString, NativeErrorKind, PromiseCapability, RuntimeError, Scope, Value,
};
use tokio::sync::{mpsc, watch};

use crate::driver::Driver;
use crate::host::Payload;
use crate::host::pending::Reply;
use crate::modules::bytes;

const PRELUDE: &str = include_str!("../../js/sockets.js");

/// What a read resolves with when the other side has nothing more to say.
const EOF: &str = "eof";

#[cfg(windows)]
mod win_pipe {
    use std::ffi::c_void;
    use std::io;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    const INVALID_HANDLE_VALUE: isize = -1;
    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const OPEN_EXISTING: u32 = 3;
    const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
    const FILE_FLAG_FIRST_PIPE_INSTANCE: u32 = 0x0008_0000;
    const PIPE_ACCESS_DUPLEX: u32 = 0x0000_0003;
    const PIPE_TYPE_BYTE: u32 = 0x0000_0000;
    const PIPE_READMODE_BYTE: u32 = 0x0000_0000;
    const PIPE_WAIT: u32 = 0x0000_0000;
    const PIPE_UNLIMITED_INSTANCES: u32 = 255;
    const PIPE_BUFFER_SIZE: u32 = 64 * 1024;
    const WAIT_OBJECT_0: u32 = 0;
    const INFINITE: u32 = 0xFFFF_FFFF;
    const ERROR_BROKEN_PIPE: u32 = 109;
    const ERROR_PIPE_BUSY: u32 = 231;
    const ERROR_NO_DATA: u32 = 232;
    const ERROR_PIPE_NOT_CONNECTED: u32 = 233;
    const ERROR_PIPE_CONNECTED: u32 = 535;
    const ERROR_OPERATION_ABORTED: u32 = 995;
    const ERROR_IO_PENDING: u32 = 997;

    #[repr(C)]
    struct Overlapped {
        internal: usize,
        internal_high: usize,
        offset: u32,
        offset_high: u32,
        h_event: isize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateNamedPipeW(
            name: *const u16,
            open_mode: u32,
            pipe_mode: u32,
            max_instances: u32,
            out_buffer_size: u32,
            in_buffer_size: u32,
            default_timeout: u32,
            security_attributes: *mut c_void,
        ) -> isize;
        fn ConnectNamedPipe(handle: isize, overlapped: *mut Overlapped) -> i32;
        fn CreateFileW(
            file_name: *const u16,
            desired_access: u32,
            share_mode: u32,
            security_attributes: *mut c_void,
            creation_disposition: u32,
            flags_and_attributes: u32,
            template_file: isize,
        ) -> isize;
        fn WaitNamedPipeW(named_pipe_name: *const u16, timeout: u32) -> i32;
        fn ReadFile(
            handle: isize,
            buffer: *mut u8,
            bytes_to_read: u32,
            bytes_read: *mut u32,
            overlapped: *mut Overlapped,
        ) -> i32;
        fn WriteFile(
            handle: isize,
            buffer: *const u8,
            bytes_to_write: u32,
            bytes_written: *mut u32,
            overlapped: *mut Overlapped,
        ) -> i32;
        fn CancelIoEx(handle: isize, overlapped: *mut Overlapped) -> i32;
        fn CloseHandle(handle: isize) -> i32;
        fn CreateEventW(
            event_attributes: *mut c_void,
            manual_reset: i32,
            initial_state: i32,
            name: *const u16,
        ) -> isize;
        fn SetEvent(handle: isize) -> i32;
        fn GetOverlappedResult(
            handle: isize,
            overlapped: *mut Overlapped,
            bytes_transferred: *mut u32,
            wait: i32,
        ) -> i32;
        fn WaitForMultipleObjects(
            count: u32,
            handles: *const isize,
            wait_all: i32,
            milliseconds: u32,
        ) -> u32;
        fn GetLastError() -> u32;
    }

    pub(super) fn normalize_pipe_name(path: &str) -> Option<String> {
        let slash = |b: u8| b == b'\\' || b == b'/';
        let bytes = path.as_bytes();
        if bytes.len() >= 9
            && slash(bytes[0])
            && slash(bytes[1])
            && (bytes[2] == b'.' || bytes[2] == b'?')
            && slash(bytes[3])
            && path
                .get(4..8)
                .is_some_and(|s| s.eq_ignore_ascii_case("pipe"))
            && slash(bytes[8])
        {
            let root = bytes[2] as char;
            let rest = path[9..].replace('/', "\\");
            return Some(format!(r"\\{root}\pipe\{rest}"));
        }
        None
    }

    fn to_wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn is_eof_error(err: u32) -> bool {
        matches!(
            err,
            ERROR_BROKEN_PIPE | ERROR_NO_DATA | ERROR_PIPE_NOT_CONNECTED | ERROR_OPERATION_ABORTED
        )
    }

    struct EventGuard(isize);

    impl EventGuard {
        fn new() -> io::Result<Self> {
            let handle = unsafe { CreateEventW(std::ptr::null_mut(), 1, 0, std::ptr::null()) };
            if handle == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(handle))
        }
    }

    impl Drop for EventGuard {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    pub(super) struct WinPipe {
        handle: isize,
        close_event: isize,
        closed: AtomicBool,
        pub(super) path: String,
    }

    impl WinPipe {
        pub(super) fn connect(path: &str) -> io::Result<Self> {
            let wide = to_wide(path);
            let mut handle;
            let mut retries = 0u32;
            loop {
                handle = unsafe {
                    CreateFileW(
                        wide.as_ptr(),
                        GENERIC_READ | GENERIC_WRITE,
                        0,
                        std::ptr::null_mut(),
                        OPEN_EXISTING,
                        FILE_FLAG_OVERLAPPED,
                        0,
                    )
                };
                if handle != INVALID_HANDLE_VALUE {
                    break;
                }
                let err = unsafe { GetLastError() };
                if err == ERROR_PIPE_BUSY && retries < 20 {
                    retries += 1;
                    unsafe {
                        WaitNamedPipeW(wide.as_ptr(), 250);
                    }
                    continue;
                }
                return Err(io::Error::from_raw_os_error(err as i32));
            }
            let close_event = unsafe { CreateEventW(std::ptr::null_mut(), 1, 0, std::ptr::null()) };
            if close_event == 0 {
                let err = io::Error::last_os_error();
                unsafe {
                    CloseHandle(handle);
                }
                return Err(err);
            }
            Ok(Self {
                handle,
                close_event,
                closed: AtomicBool::new(false),
                path: path.to_owned(),
            })
        }

        pub(super) fn read_vec(&self, max_len: usize) -> io::Result<Vec<u8>> {
            if self.closed.load(Ordering::SeqCst) {
                return Ok(Vec::new());
            }
            let ev = EventGuard::new()?;
            let mut buf = vec![0u8; max_len];
            let mut ov = Overlapped {
                internal: 0,
                internal_high: 0,
                offset: 0,
                offset_high: 0,
                h_event: ev.0,
            };
            let to_read = u32::try_from(max_len).unwrap_or(u32::MAX);
            let ok = unsafe {
                ReadFile(
                    self.handle,
                    buf.as_mut_ptr(),
                    to_read,
                    std::ptr::null_mut(),
                    &mut ov,
                )
            };
            if ok == 0 {
                let err = unsafe { GetLastError() };
                if err == ERROR_IO_PENDING {
                    let handles = [ev.0, self.close_event];
                    let waited =
                        unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
                    if waited != WAIT_OBJECT_0 {
                        unsafe {
                            CancelIoEx(self.handle, &mut ov);
                            let mut transferred = 0u32;
                            GetOverlappedResult(self.handle, &mut ov, &mut transferred, 1);
                        }
                        return Ok(Vec::new());
                    }
                } else if is_eof_error(err) {
                    return Ok(Vec::new());
                } else {
                    return Err(io::Error::from_raw_os_error(err as i32));
                }
            }
            let mut transferred = 0u32;
            if unsafe { GetOverlappedResult(self.handle, &mut ov, &mut transferred, 1) } == 0 {
                let err = unsafe { GetLastError() };
                if is_eof_error(err) {
                    return Ok(Vec::new());
                }
                return Err(io::Error::from_raw_os_error(err as i32));
            }
            buf.truncate(transferred as usize);
            Ok(buf)
        }

        pub(super) fn write_all(&self, data: &[u8]) -> io::Result<()> {
            if self.closed.load(Ordering::SeqCst) {
                return Err(io::Error::new(io::ErrorKind::BrokenPipe, "pipe is closed"));
            }
            let mut written = 0usize;
            while written < data.len() {
                let ev = EventGuard::new()?;
                let mut ov = Overlapped {
                    internal: 0,
                    internal_high: 0,
                    offset: 0,
                    offset_high: 0,
                    h_event: ev.0,
                };
                let chunk_len = u32::try_from(data.len() - written).unwrap_or(u32::MAX);
                let ok = unsafe {
                    WriteFile(
                        self.handle,
                        data[written..].as_ptr(),
                        chunk_len,
                        std::ptr::null_mut(),
                        &mut ov,
                    )
                };
                if ok == 0 {
                    let err = unsafe { GetLastError() };
                    if err != ERROR_IO_PENDING {
                        return Err(io::Error::from_raw_os_error(err as i32));
                    }
                }
                let mut transferred = 0u32;
                if unsafe { GetOverlappedResult(self.handle, &mut ov, &mut transferred, 1) } == 0 {
                    return Err(io::Error::last_os_error());
                }
                if transferred == 0 {
                    return Err(io::Error::new(io::ErrorKind::WriteZero, "write zero"));
                }
                written += transferred as usize;
            }
            Ok(())
        }

        pub(super) fn close_io(&self) {
            self.closed.store(true, Ordering::SeqCst);
            unsafe {
                SetEvent(self.close_event);
                CancelIoEx(self.handle, std::ptr::null_mut());
            }
        }
    }

    impl Drop for WinPipe {
        fn drop(&mut self) {
            unsafe {
                CancelIoEx(self.handle, std::ptr::null_mut());
                // Close without DisconnectNamedPipe so buffered bytes stay readable until drained.
                CloseHandle(self.handle);
                CloseHandle(self.close_event);
            }
        }
    }

    pub(super) struct WinPipeListener {
        pub(super) path: String,
        wide_name: Vec<u16>,
        next_instance: Mutex<Option<isize>>,
        stop_event: isize,
        closed: AtomicBool,
    }

    fn create_instance(wide_name: &[u16], first: bool) -> io::Result<isize> {
        let mut open_mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
        if first {
            open_mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
        }
        let handle = unsafe {
            CreateNamedPipeW(
                wide_name.as_ptr(),
                open_mode,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                PIPE_UNLIMITED_INSTANCES,
                PIPE_BUFFER_SIZE,
                PIPE_BUFFER_SIZE,
                0,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(handle)
    }

    impl WinPipeListener {
        pub(super) fn bind(path: &str) -> io::Result<Self> {
            let wide_name = to_wide(path);
            let stop_event = unsafe { CreateEventW(std::ptr::null_mut(), 1, 0, std::ptr::null()) };
            if stop_event == 0 {
                return Err(io::Error::last_os_error());
            }
            let handle = match create_instance(&wide_name, true) {
                Ok(handle) => handle,
                Err(err) => {
                    unsafe {
                        CloseHandle(stop_event);
                    }
                    return Err(err);
                }
            };
            Ok(Self {
                path: path.to_owned(),
                wide_name,
                next_instance: Mutex::new(Some(handle)),
                stop_event,
                closed: AtomicBool::new(false),
            })
        }

        pub(super) fn accept(&self) -> io::Result<WinPipe> {
            if self.closed.load(Ordering::SeqCst) {
                return Err(io::Error::new(io::ErrorKind::BrokenPipe, "listener closed"));
            }
            let cached = self
                .next_instance
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take();
            let handle = match cached {
                Some(handle) => handle,
                None => {
                    if self.closed.load(Ordering::SeqCst) {
                        return Err(io::Error::new(io::ErrorKind::BrokenPipe, "listener closed"));
                    }
                    create_instance(&self.wide_name, false)?
                }
            };
            let ev = match EventGuard::new() {
                Ok(ev) => ev,
                Err(err) => {
                    unsafe {
                        CloseHandle(handle);
                    }
                    return Err(err);
                }
            };
            let mut ov = Overlapped {
                internal: 0,
                internal_high: 0,
                offset: 0,
                offset_high: 0,
                h_event: ev.0,
            };
            let ok = unsafe { ConnectNamedPipe(handle, &mut ov) };
            if ok == 0 {
                let err = unsafe { GetLastError() };
                if err == ERROR_PIPE_CONNECTED {
                    // Client connected between CreateNamedPipeW and ConnectNamedPipe.
                } else if err == ERROR_IO_PENDING {
                    let handles = [ev.0, self.stop_event];
                    let waited =
                        unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
                    if waited == WAIT_OBJECT_0 {
                        let mut transferred = 0u32;
                        if unsafe { GetOverlappedResult(handle, &mut ov, &mut transferred, 0) } == 0
                        {
                            let gerr = unsafe { GetLastError() };
                            unsafe {
                                CloseHandle(handle);
                            }
                            return Err(io::Error::from_raw_os_error(gerr as i32));
                        }
                    } else {
                        unsafe {
                            CancelIoEx(handle, &mut ov);
                            let mut transferred = 0u32;
                            GetOverlappedResult(handle, &mut ov, &mut transferred, 1);
                            CloseHandle(handle);
                        }
                        return Err(io::Error::new(io::ErrorKind::BrokenPipe, "listener closed"));
                    }
                } else {
                    unsafe {
                        CloseHandle(handle);
                    }
                    return Err(io::Error::from_raw_os_error(err as i32));
                }
            }
            if self.closed.load(Ordering::SeqCst) {
                unsafe {
                    CloseHandle(handle);
                }
                return Err(io::Error::new(io::ErrorKind::BrokenPipe, "listener closed"));
            }
            if let Ok(next_handle) = create_instance(&self.wide_name, false) {
                let mut guard = self
                    .next_instance
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if self.closed.load(Ordering::SeqCst) || guard.is_some() {
                    unsafe {
                        CloseHandle(next_handle);
                    }
                } else {
                    *guard = Some(next_handle);
                }
            }
            let close_event = unsafe { CreateEventW(std::ptr::null_mut(), 1, 0, std::ptr::null()) };
            if close_event == 0 {
                let err = io::Error::last_os_error();
                unsafe {
                    CloseHandle(handle);
                }
                return Err(err);
            }
            Ok(WinPipe {
                handle,
                close_event,
                closed: AtomicBool::new(false),
                path: self.path.clone(),
            })
        }

        pub(super) fn close(&self) {
            self.closed.store(true, Ordering::SeqCst);
            unsafe {
                SetEvent(self.stop_event);
            }
            let mut guard = self
                .next_instance
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(handle) = guard.take() {
                unsafe {
                    CloseHandle(handle);
                }
            }
        }
    }

    impl Drop for WinPipeListener {
        fn drop(&mut self) {
            self.close();
            unsafe {
                CloseHandle(self.stop_event);
            }
        }
    }
}

/// A connected stream: TCP, Unix domain socket, or Windows named pipe / AF_UNIX socket.
#[derive(Clone)]
enum Stream {
    Tcp(Arc<tokio::net::TcpStream>),
    #[cfg(unix)]
    Unix(Arc<tokio::net::UnixStream>),
    #[cfg(windows)]
    WinPipe(Arc<win_pipe::WinPipe>),
    #[cfg(windows)]
    WinUnix(Arc<async_io::Async<socket2::Socket>>, String),
}

impl Stream {
    async fn read(&self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Stream::Tcp(stream) => loop {
                stream.readable().await?;
                match stream.try_read(buf) {
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
                    result => break result,
                }
            },
            #[cfg(unix)]
            Stream::Unix(stream) => loop {
                stream.readable().await?;
                match stream.try_read(buf) {
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
                    result => break result,
                }
            },
            #[cfg(windows)]
            Stream::WinPipe(pipe) => {
                let len = buf.len();
                let pipe = Arc::clone(pipe);
                let chunk = crate::host::unblock(move || pipe.read_vec(len)).await?;
                let count = chunk.len();
                buf[..count].copy_from_slice(&chunk);
                Ok(count)
            }
            #[cfg(windows)]
            Stream::WinUnix(stream, _) => {
                use std::io::Read as _;
                stream.read_with(|s| (&*s).read(buf)).await
            }
        }
    }

    async fn write_all(&self, buf: &[u8]) -> std::io::Result<()> {
        match self {
            Stream::Tcp(stream) => {
                let mut rest = buf;
                while !rest.is_empty() {
                    stream.writable().await?;
                    match stream.try_write(rest) {
                        Ok(0) => return Err(std::io::ErrorKind::WriteZero.into()),
                        Ok(n) => rest = &rest[n..],
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
                        Err(e) => return Err(e),
                    }
                }
                Ok(())
            }
            #[cfg(unix)]
            Stream::Unix(stream) => {
                let mut rest = buf;
                while !rest.is_empty() {
                    stream.writable().await?;
                    match stream.try_write(rest) {
                        Ok(0) => return Err(std::io::ErrorKind::WriteZero.into()),
                        Ok(n) => rest = &rest[n..],
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
                        Err(e) => return Err(e),
                    }
                }
                Ok(())
            }
            #[cfg(windows)]
            Stream::WinPipe(pipe) => {
                let data = buf.to_vec();
                let pipe = Arc::clone(pipe);
                crate::host::unblock(move || pipe.write_all(&data)).await
            }
            #[cfg(windows)]
            Stream::WinUnix(stream, _) => {
                use std::io::Write as _;
                let mut written = 0usize;
                while written < buf.len() {
                    let count = stream.write_with(|s| (&*s).write(&buf[written..])).await?;
                    if count == 0 {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::WriteZero,
                            "write zero",
                        ));
                    }
                    written += count;
                }
                Ok(())
            }
        }
    }

    fn shutdown(&self, how: Shutdown) -> std::io::Result<()> {
        match self {
            Stream::Tcp(stream) => socket2::SockRef::from(&**stream).shutdown(how),
            #[cfg(unix)]
            Stream::Unix(stream) => socket2::SockRef::from(&**stream).shutdown(how),
            #[cfg(windows)]
            Stream::WinPipe(pipe) => {
                if how != Shutdown::Write {
                    pipe.close_io();
                }
                Ok(())
            }
            #[cfg(windows)]
            Stream::WinUnix(stream, _) => stream.get_ref().shutdown(how),
        }
    }
}

/// A bound TCP, Unix domain socket, or Windows named pipe listener.
#[derive(Clone)]
enum ListenerSocket {
    Tcp(Arc<tokio::net::TcpListener>),
    #[cfg(unix)]
    Unix(Arc<tokio::net::UnixListener>),
    #[cfg(windows)]
    WinPipe(Arc<win_pipe::WinPipeListener>),
    #[cfg(windows)]
    WinUnix(Arc<async_io::Async<socket2::Socket>>, String),
}

struct Listener {
    socket: ListenerSocket,
    stop: watch::Sender<()>,
    stopped: watch::Receiver<()>,
}

impl ListenerSocket {
    async fn accept(&self) -> std::io::Result<(Stream, String)> {
        match self {
            ListenerSocket::Tcp(listener) => {
                let (stream, remote) = listener.accept().await?;
                Ok((Stream::Tcp(Arc::new(stream)), remote.to_string()))
            }
            #[cfg(unix)]
            ListenerSocket::Unix(listener) => {
                let (stream, _) = listener.accept().await?;
                let remote = stream
                    .peer_addr()
                    .ok()
                    .and_then(|a| a.as_pathname().map(|p| p.display().to_string()))
                    .unwrap_or_else(|| "(unnamed)".to_string());
                Ok((Stream::Unix(Arc::new(stream)), remote))
            }
            #[cfg(windows)]
            ListenerSocket::WinPipe(listener) => {
                let listener = Arc::clone(listener);
                let pipe = crate::host::unblock(move || listener.accept()).await?;
                let remote = pipe.path.clone();
                Ok((Stream::WinPipe(Arc::new(pipe)), remote))
            }
            #[cfg(windows)]
            ListenerSocket::WinUnix(listener, path) => {
                let (client, _) = listener.read_with(|s| s.accept()).await?;
                let async_client = async_io::Async::new(client)?;
                Ok((
                    Stream::WinUnix(Arc::new(async_client), path.clone()),
                    path.clone(),
                ))
            }
        }
    }

    fn close(&self) {
        #[cfg(windows)]
        if let ListenerSocket::WinPipe(listener) = self {
            listener.close();
        }
    }
}

/// The largest payload a UDP datagram can carry over IPv4.
const MAX_DATAGRAM: usize = 65_507;

/// A bound datagram socket, plus the end of the channel that a pending read watches for a close.
struct Datagram {
    socket: Arc<tokio::net::UdpSocket>,
    stop: watch::Sender<()>,
    stopped: watch::Receiver<()>,
}

/// What a datagram read hands over: the socket and its close channel, both Send.
type Opened = (
    Arc<tokio::net::UdpSocket>,
    watch::Sender<()>,
    watch::Receiver<()>,
);

/// The open sockets of this realm. An id comes from JS, the same way fetch ids do.
#[derive(Default)]
struct State {
    sockets: RefCell<BTreeMap<u64, Stream>>,
    /// Sockets still being connected. The stream travels here because the connect task runs off
    /// the realm thread and the map is not Send.
    opening: RefCell<BTreeMap<u64, mpsc::Receiver<Stream>>>,
    datagrams: RefCell<BTreeMap<u64, Datagram>>,
    /// Datagram sockets still being bound, for the same reason.
    binding: RefCell<BTreeMap<u64, mpsc::Receiver<Opened>>>,
    listeners: RefCell<BTreeMap<u64, Listener>>,
    /// Listeners still being bound, for the same reason as `opening`.
    listening: RefCell<BTreeMap<u64, mpsc::Receiver<ListenerSocket>>>,
    /// Accepted connections on their way to `sockets`, keyed by the id JS gave the connection.
    accepting: RefCell<BTreeMap<u64, mpsc::Receiver<Stream>>>,
}

pub fn install(driver: &mut Driver) -> Result<(), String> {
    let global = driver
        .context()
        .global_object()
        .map_err(|error| format!("global: {error}"))?;
    let pending = driver.host.pending.clone();
    let state = Rc::new(State::default());

    {
        let pending = pending.clone();
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__sockets_connect",
                3,
                move |scope: &mut Scope<'_>,
                      id: f64,
                      hostname: String,
                      port: f64|
                      -> Result<Value, RuntimeError> {
                    let key = id as u64;
                    let capability = scope.new_promise()?;
                    let promise = capability.promise.clone();

                    let (stream_tx, stream_rx) = mpsc::channel::<Stream>(1);
                    state.opening.borrow_mut().insert(key, stream_rx);

                    let state_of_settle = Rc::clone(&state);
                    let parked =
                        pending.park(Box::new(move |context: &mut Context, reply: Reply| {
                            let opening = state_of_settle.opening.borrow_mut().remove(&key);
                            if reply.is_ok()
                                && let Some(mut opening) = opening
                            {
                                // The stream was sent before the job finished, so it is here.
                                if let Ok(stream) = opening.try_recv() {
                                    state_of_settle.sockets.borrow_mut().insert(key, stream);
                                }
                            }
                            settle(context, capability, reply);
                        }));

                    crate::host::io_runtime().spawn(async move {
                        match open(&hostname, port as u16).await {
                            Ok((stream, remote, local)) => {
                                let _ = stream_tx.send(stream).await;
                                parked.finish(Ok(Payload::Text(format!("{remote}\0{local}"))));
                            }
                            Err(message) => parked.finish(Err(message)),
                        }
                    });

                    Ok(Value::Object(promise))
                },
            )
            .map_err(|error| format!("__sockets_connect: {error}"))?;
    }

    {
        let pending = pending.clone();
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__sockets_connect_pipe",
                2,
                move |scope: &mut Scope<'_>,
                      id: f64,
                      path: String|
                      -> Result<Value, RuntimeError> {
                    let key = id as u64;
                    let capability = scope.new_promise()?;
                    let promise = capability.promise.clone();

                    let (stream_tx, stream_rx) = mpsc::channel::<Stream>(1);
                    state.opening.borrow_mut().insert(key, stream_rx);

                    let state_of_settle = Rc::clone(&state);
                    let parked =
                        pending.park(Box::new(move |context: &mut Context, reply: Reply| {
                            let opening = state_of_settle.opening.borrow_mut().remove(&key);
                            if reply.is_ok()
                                && let Some(mut opening) = opening
                                && let Ok(stream) = opening.try_recv()
                            {
                                state_of_settle.sockets.borrow_mut().insert(key, stream);
                            }
                            settle(context, capability, reply);
                        }));

                    crate::host::io_runtime().spawn(async move {
                        match open_pipe(&path).await {
                            Ok((stream, remote, local)) => {
                                let _ = stream_tx.send(stream).await;
                                parked.finish(Ok(Payload::Text(format!("{remote}\0{local}"))));
                            }
                            Err(message) => parked.finish(Err(message)),
                        }
                    });

                    Ok(Value::Object(promise))
                },
            )
            .map_err(|error| format!("__sockets_connect_pipe: {error}"))?;
    }

    {
        let pending = pending.clone();
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__sockets_read",
                1,
                move |scope: &mut Scope<'_>, id: f64| -> Result<Value, RuntimeError> {
                    let Some(stream) = state.sockets.borrow().get(&(id as u64)).cloned() else {
                        return Err(bytes::error(scope, "the socket is closed"));
                    };
                    let capability = scope.new_promise()?;
                    let promise = capability.promise.clone();
                    let parked =
                        pending.park(Box::new(move |context: &mut Context, reply: Reply| {
                            settle(context, capability, reply);
                        }));

                    crate::host::io_runtime().spawn(async move {
                        let mut buffer = vec![0u8; 16 * 1024];
                        let reply = match stream.read(&mut buffer).await {
                            Ok(0) => Ok(Payload::Text(EOF.to_string())),
                            Ok(read) => {
                                buffer.truncate(read);
                                Ok(Payload::Bytes(buffer))
                            }
                            Err(error) => Err(error.to_string()),
                        };
                        parked.finish(reply);
                    });

                    Ok(Value::Object(promise))
                },
            )
            .map_err(|error| format!("__sockets_read: {error}"))?;
    }

    {
        let pending = pending.clone();
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__sockets_write",
                2,
                move |scope: &mut Scope<'_>,
                      id: f64,
                      chunk: Value|
                      -> Result<Value, RuntimeError> {
                    let Some(stream) = state.sockets.borrow().get(&(id as u64)).cloned() else {
                        return Err(bytes::error(scope, "the socket is closed"));
                    };
                    // Copied here, on the realm thread, because the engine is not reachable from
                    // the task that does the writing.
                    let data = bytes::take(scope, &chunk)?;
                    let capability = scope.new_promise()?;
                    let promise = capability.promise.clone();
                    let parked =
                        pending.park(Box::new(move |context: &mut Context, reply: Reply| {
                            settle(context, capability, reply);
                        }));

                    crate::host::io_runtime().spawn(async move {
                        let reply = match stream.write_all(&data).await {
                            Ok(()) => Ok(Payload::Text(String::new())),
                            Err(error) => Err(error.to_string()),
                        };
                        parked.finish(reply);
                    });

                    Ok(Value::Object(promise))
                },
            )
            .map_err(|error| format!("__sockets_write: {error}"))?;
    }

    {
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__sockets_end",
                1,
                move |_scope: &mut Scope<'_>, id: f64| -> Result<Value, RuntimeError> {
                    if let Some(stream) = state.sockets.borrow().get(&(id as u64)).cloned() {
                        // A half close: the other side sees the end of the body while anything it
                        // sends is still readable here.
                        let _ = stream.shutdown(Shutdown::Write);
                    }
                    Ok(Value::Undefined)
                },
            )
            .map_err(|error| format!("__sockets_end: {error}"))?;
    }

    {
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__sockets_close",
                1,
                move |_scope: &mut Scope<'_>, id: f64| -> Result<Value, RuntimeError> {
                    if let Some(stream) = state.sockets.borrow_mut().remove(&(id as u64)) {
                        let _ = stream.shutdown(Shutdown::Both);
                    }
                    state.opening.borrow_mut().remove(&(id as u64));
                    Ok(Value::Undefined)
                },
            )
            .map_err(|error| format!("__sockets_close: {error}"))?;
    }

    {
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__sockets_nodelay",
                2,
                move |_scope: &mut Scope<'_>, id: f64, on: bool| {
                    // Nagle is a TCP option. A pipe has none, and node treats the call as a
                    // no-op there, so only a Tcp stream is reached.
                    if let Some(Stream::Tcp(stream)) = state.sockets.borrow().get(&(id as u64)) {
                        let _ = stream.set_nodelay(on);
                    }
                    Ok(Value::Undefined)
                },
            )
            .map_err(|error| format!("__sockets_nodelay: {error}"))?;
    }

    {
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__sockets_keepalive",
                3,
                move |_scope: &mut Scope<'_>, id: f64, on: bool, delay: f64| {
                    if let Some(Stream::Tcp(stream)) = state.sockets.borrow().get(&(id as u64)) {
                        let socket = socket2::SockRef::from(&**stream);
                        let _ = socket.set_keepalive(on);
                        if on && delay > 0.0 {
                            let keepalive = socket2::TcpKeepalive::new()
                                .with_time(std::time::Duration::from_secs(delay.max(1.0) as u64));
                            let _ = socket.set_tcp_keepalive(&keepalive);
                        }
                    }
                    Ok(Value::Undefined)
                },
            )
            .map_err(|error| format!("__sockets_keepalive: {error}"))?;
    }

    {
        let pending = pending.clone();
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__udp_open",
                5,
                move |scope: &mut Scope<'_>,
                      id: f64,
                      remote_host: String,
                      remote_port: f64,
                      local_host: String,
                      local_port: f64|
                      -> Result<Value, RuntimeError> {
                    let key = id as u64;
                    let capability = scope.new_promise()?;
                    let promise = capability.promise.clone();

                    let (opened_tx, opened_rx) = mpsc::channel::<Opened>(1);
                    state.binding.borrow_mut().insert(key, opened_rx);

                    let state_of_settle = Rc::clone(&state);
                    let parked =
                        pending.park(Box::new(move |context: &mut Context, reply: Reply| {
                            let binding = state_of_settle.binding.borrow_mut().remove(&key);
                            if reply.is_ok()
                                && let Some(mut binding) = binding
                                && let Ok((socket, stop, stopped)) = binding.try_recv()
                            {
                                state_of_settle.datagrams.borrow_mut().insert(
                                    key,
                                    Datagram {
                                        socket,
                                        stop,
                                        stopped,
                                    },
                                );
                            }
                            settle(context, capability, reply);
                        }));

                    crate::host::io_runtime().spawn(async move {
                        let bound = open_datagram(
                            &remote_host,
                            remote_port as u16,
                            &local_host,
                            local_port as u16,
                        )
                        .await;
                        match bound {
                            Ok((socket, stop, stopped, local)) => {
                                let _ = opened_tx.send((socket, stop, stopped)).await;
                                parked.finish(Ok(Payload::Text(local)));
                            }
                            Err(message) => parked.finish(Err(message)),
                        }
                    });

                    Ok(Value::Object(promise))
                },
            )
            .map_err(|error| format!("__udp_open: {error}"))?;
    }

    {
        let pending = pending.clone();
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__udp_send",
                2,
                move |scope: &mut Scope<'_>,
                      id: f64,
                      chunk: Value|
                      -> Result<Value, RuntimeError> {
                    let Some(socket) = state
                        .datagrams
                        .borrow()
                        .get(&(id as u64))
                        .map(|datagram| Arc::clone(&datagram.socket))
                    else {
                        return Err(bytes::error(scope, "the socket is closed"));
                    };
                    let data = bytes::take(scope, &chunk)?;
                    if data.len() > MAX_DATAGRAM {
                        return Err(scope_range_error(
                            scope,
                            "a datagram carries at most 65507 bytes",
                        ));
                    }
                    let capability = scope.new_promise()?;
                    let promise = capability.promise.clone();
                    let parked =
                        pending.park(Box::new(move |context: &mut Context, reply: Reply| {
                            settle(context, capability, reply);
                        }));

                    crate::host::io_runtime().spawn(async move {
                        let reply = match socket.send(&data).await {
                            Ok(_) => Ok(Payload::Text(String::new())),
                            Err(error) => Err(error.to_string()),
                        };
                        parked.finish(reply);
                    });

                    Ok(Value::Object(promise))
                },
            )
            .map_err(|error| format!("__udp_send: {error}"))?;
    }

    {
        let pending = pending.clone();
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__udp_recv",
                1,
                move |scope: &mut Scope<'_>, id: f64| -> Result<Value, RuntimeError> {
                    let Some((socket, mut stopped)) =
                        state.datagrams.borrow().get(&(id as u64)).map(|datagram| {
                            (Arc::clone(&datagram.socket), datagram.stopped.clone())
                        })
                    else {
                        return Err(bytes::error(scope, "the socket is closed"));
                    };
                    let capability = scope.new_promise()?;
                    let promise = capability.promise.clone();
                    let parked =
                        pending.park(Box::new(move |context: &mut Context, reply: Reply| {
                            settle(context, capability, reply);
                        }));

                    crate::host::io_runtime().spawn(async move {
                        // A datagram read has to be raceable against the socket being closed:
                        // nothing else will ever wake it, and a task parked forever keeps the
                        // socket alive.
                        let mut buffer = vec![0u8; MAX_DATAGRAM];
                        let reply = match tokio::select! {
                            result = socket.recv(&mut buffer) => result.map(|read| {
                                buffer.truncate(read);
                                Some(buffer)
                            }).map_err(|e| e.to_string()),
                            _ = stopped.changed() => Ok(None),
                        } {
                            // None is a socket that was closed under the read, and an empty
                            // datagram is not that: it comes back as zero bytes.
                            Ok(None) => Ok(Payload::Text(EOF.to_string())),
                            Ok(Some(bytes)) => Ok(Payload::Bytes(bytes)),
                            Err(message) => Err(message),
                        };
                        parked.finish(reply);
                    });

                    Ok(Value::Object(promise))
                },
            )
            .map_err(|error| format!("__udp_recv: {error}"))?;
    }

    {
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__udp_close",
                1,
                move |_scope: &mut Scope<'_>, id: f64| -> Result<Value, RuntimeError> {
                    if let Some(datagram) = state.datagrams.borrow_mut().remove(&(id as u64)) {
                        // Wake a read that is waiting: a datagram socket has no end of file, so
                        // this is the only way it hears about a close.
                        let _ = datagram.stop.send(());
                    }
                    state.binding.borrow_mut().remove(&(id as u64));
                    Ok(Value::Undefined)
                },
            )
            .map_err(|error| format!("__udp_close: {error}"))?;
    }

    {
        let pending = pending.clone();
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__sockets_listen",
                3,
                move |scope: &mut Scope<'_>,
                      id: f64,
                      hostname: String,
                      port: f64|
                      -> Result<Value, RuntimeError> {
                    let key = id as u64;
                    let capability = scope.new_promise()?;
                    let promise = capability.promise.clone();

                    let (bound_tx, bound_rx) = mpsc::channel(1);
                    state.listening.borrow_mut().insert(key, bound_rx);

                    let state_of_settle = Rc::clone(&state);
                    let parked =
                        pending.park(Box::new(move |context: &mut Context, reply: Reply| {
                            let listening = state_of_settle.listening.borrow_mut().remove(&key);
                            if reply.is_ok()
                                && let Some(mut listening) = listening
                                && let Ok(socket) = listening.try_recv()
                            {
                                let (stop, stopped) = watch::channel(());
                                state_of_settle.listeners.borrow_mut().insert(
                                    key,
                                    Listener {
                                        socket,
                                        stop,
                                        stopped,
                                    },
                                );
                            }
                            settle(context, capability, reply);
                        }));

                    crate::host::io_runtime().spawn(async move {
                        match bind(&hostname, port as u16).await {
                            Ok((socket, local)) => {
                                let _ = bound_tx.send(socket).await;
                                parked.finish(Ok(Payload::Text(local)));
                            }
                            Err(message) => parked.finish(Err(message)),
                        }
                    });

                    Ok(Value::Object(promise))
                },
            )
            .map_err(|error| format!("__sockets_listen: {error}"))?;
    }

    {
        let pending = pending.clone();
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__sockets_listen_pipe",
                2,
                move |scope: &mut Scope<'_>,
                      id: f64,
                      path: String|
                      -> Result<Value, RuntimeError> {
                    let key = id as u64;
                    let capability = scope.new_promise()?;
                    let promise = capability.promise.clone();

                    let (bound_tx, bound_rx) = mpsc::channel(1);
                    state.listening.borrow_mut().insert(key, bound_rx);

                    let state_of_settle = Rc::clone(&state);
                    let parked =
                        pending.park(Box::new(move |context: &mut Context, reply: Reply| {
                            let listening = state_of_settle.listening.borrow_mut().remove(&key);
                            if reply.is_ok()
                                && let Some(mut listening) = listening
                                && let Ok(socket) = listening.try_recv()
                            {
                                let (stop, stopped) = watch::channel(());
                                state_of_settle.listeners.borrow_mut().insert(
                                    key,
                                    Listener {
                                        socket,
                                        stop,
                                        stopped,
                                    },
                                );
                            }
                            settle(context, capability, reply);
                        }));

                    crate::host::io_runtime().spawn(async move {
                        match bind_pipe(&path).await {
                            Ok((socket, local)) => {
                                let _ = bound_tx.send(socket).await;
                                parked.finish(Ok(Payload::Text(local)));
                            }
                            Err(message) => parked.finish(Err(message)),
                        }
                    });

                    Ok(Value::Object(promise))
                },
            )
            .map_err(|error| format!("__sockets_listen_pipe: {error}"))?;
    }

    {
        let pending = pending.clone();
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__sockets_accept",
                2,
                move |scope: &mut Scope<'_>,
                      id: f64,
                      connection: f64|
                      -> Result<Value, RuntimeError> {
                    let Some((socket, mut stopped)) = state
                        .listeners
                        .borrow()
                        .get(&(id as u64))
                        .map(|listener| (listener.socket.clone(), listener.stopped.clone()))
                    else {
                        return Err(bytes::error(scope, "the listener is closed"));
                    };
                    let key = connection as u64;
                    let capability = scope.new_promise()?;
                    let promise = capability.promise.clone();

                    let (stream_tx, stream_rx) = mpsc::channel::<Stream>(1);
                    state.accepting.borrow_mut().insert(key, stream_rx);

                    let state_of_settle = Rc::clone(&state);
                    let parked =
                        pending.park(Box::new(move |context: &mut Context, reply: Reply| {
                            let accepting = state_of_settle.accepting.borrow_mut().remove(&key);
                            if let Some(mut accepting) = accepting
                                && let Ok(stream) = accepting.try_recv()
                            {
                                state_of_settle.sockets.borrow_mut().insert(key, stream);
                            }
                            settle(context, capability, reply);
                        }));

                    crate::host::io_runtime().spawn(async move {
                        let reply = match tokio::select! {
                            result = socket.accept() => result.map(Some),
                            _ = stopped.changed() => Ok(None),
                        } {
                            Ok(None) => Ok(Payload::Text(EOF.to_string())),
                            Ok(Some((stream, remote))) => {
                                let local = match &stream {
                                    Stream::Tcp(s) => s
                                        .local_addr()
                                        .ok()
                                        .map(|a| a.to_string())
                                        .unwrap_or_default(),
                                    #[cfg(unix)]
                                    Stream::Unix(s) => s
                                        .local_addr()
                                        .ok()
                                        .and_then(|a| {
                                            a.as_pathname().map(|p| p.display().to_string())
                                        })
                                        .unwrap_or_default(),
                                    #[cfg(windows)]
                                    Stream::WinPipe(pipe) => pipe.path.clone(),
                                    #[cfg(windows)]
                                    Stream::WinUnix(_, path) => path.clone(),
                                };
                                let _ = stream_tx.send(stream).await;
                                Ok(Payload::Text(format!("{remote}\0{local}")))
                            }
                            Err(e) => Err(e.to_string()),
                        };
                        parked.finish(reply);
                    });

                    Ok(Value::Object(promise))
                },
            )
            .map_err(|error| format!("__sockets_accept: {error}"))?;
    }

    {
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__sockets_unlisten",
                1,
                move |_scope: &mut Scope<'_>, id: f64| -> Result<Value, RuntimeError> {
                    if let Some(listener) = state.listeners.borrow_mut().remove(&(id as u64)) {
                        // Wake an accept that is waiting; dropping the last Arc closes the socket.
                        listener.socket.close();
                        let _ = listener.stop.send(());
                    }
                    state.listening.borrow_mut().remove(&(id as u64));
                    Ok(Value::Undefined)
                },
            )
            .map_err(|error| format!("__sockets_unlisten: {error}"))?;
    }

    driver
        .context()
        .eval(PRELUDE)
        .map_err(|error| format!("sockets prelude: {error}"))?;
    let module = driver
        .context()
        .eval("__sockets_module")
        .map_err(|error| format!("__sockets_module: {error}"))?;
    let exports = super::collect(
        driver,
        &module,
        &["connect", "listen", "UDPSocket", "default"],
    )?;
    // Two names, no node: alias: this is a web API that Cloudflare spells cloudflare:sockets.
    super::define_name(driver, "sockets", exports.clone())?;
    super::define_name(driver, "cloudflare:sockets", exports)
}

/// Connect, and report both ends as text.
async fn open(hostname: &str, port: u16) -> Result<(Stream, String, String), String> {
    let addresses = tokio::net::lookup_host((hostname, port))
        .await
        .map_err(|error| format!("{hostname}: {error}"))?;
    let mut last = format!("{hostname}: {port} did not resolve to anything");
    for address in addresses {
        match tokio::net::TcpStream::connect(address).await {
            Ok(stream) => {
                let remote = stream
                    .peer_addr()
                    .map(|address| address.to_string())
                    .unwrap_or_default();
                let local = stream
                    .local_addr()
                    .map(|address| address.to_string())
                    .unwrap_or_default();
                return Ok((Stream::Tcp(Arc::new(stream)), remote, local));
            }
            Err(error) => last = error.to_string(),
        }
    }
    Err(last)
}

/// Connect to a Unix domain socket or Windows named pipe.
#[cfg(unix)]
async fn open_pipe(path: &str) -> Result<(Stream, String, String), String> {
    let stream = tokio::net::UnixStream::connect(path)
        .await
        .map_err(|error| format!("{path}: {error}"))?;
    let local = stream
        .local_addr()
        .ok()
        .and_then(|a| a.as_pathname().map(|p| p.display().to_string()))
        .unwrap_or_default();
    Ok((Stream::Unix(Arc::new(stream)), path.to_string(), local))
}

#[cfg(windows)]
async fn open_pipe(path: &str) -> Result<(Stream, String, String), String> {
    if let Some(pipe_name) = win_pipe::normalize_pipe_name(path) {
        let name_for_open = pipe_name.clone();
        let pipe = crate::host::unblock(move || win_pipe::WinPipe::connect(&name_for_open))
            .await
            .map_err(|error| format!("{path}: {error}"))?;
        return Ok((
            Stream::WinPipe(Arc::new(pipe)),
            pipe_name.clone(),
            pipe_name,
        ));
    }
    let addr = socket2::SockAddr::unix(path).map_err(|error| format!("{path}: {error}"))?;
    let socket = socket2::Socket::new(socket2::Domain::UNIX, socket2::Type::STREAM, None)
        .map_err(|error| format!("{path}: {error}"))?;
    socket
        .set_nonblocking(true)
        .map_err(|error| format!("{path}: {error}"))?;
    match socket.connect(&addr) {
        Ok(()) => {}
        Err(error)
            if error.kind() == std::io::ErrorKind::WouldBlock
                || error.raw_os_error() == Some(10035) => {}
        Err(error) => return Err(format!("{path}: {error}")),
    }
    let async_sock =
        async_io::Async::new_nonblocking(socket).map_err(|error| format!("{path}: {error}"))?;
    async_sock
        .writable()
        .await
        .map_err(|error| format!("{path}: {error}"))?;
    if let Ok(Some(error)) = async_sock.get_ref().take_error() {
        return Err(format!("{path}: {error}"));
    }
    Ok((
        Stream::WinUnix(Arc::new(async_sock), path.to_string()),
        path.to_string(),
        path.to_string(),
    ))
}

/// Bind a Unix domain socket or Windows named pipe listener.
#[cfg(unix)]
async fn bind_pipe(path: &str) -> Result<(ListenerSocket, String), String> {
    // Remove existing socket file if present
    let _ = std::fs::remove_file(path);
    let listener =
        tokio::net::UnixListener::bind(path).map_err(|error| format!("bind {path}: {error}"))?;
    Ok((ListenerSocket::Unix(Arc::new(listener)), path.to_string()))
}

#[cfg(windows)]
async fn bind_pipe(path: &str) -> Result<(ListenerSocket, String), String> {
    if let Some(pipe_name) = win_pipe::normalize_pipe_name(path) {
        let name_for_bind = pipe_name.clone();
        let listener =
            crate::host::unblock(move || win_pipe::WinPipeListener::bind(&name_for_bind))
                .await
                .map_err(|error| format!("bind {path}: {error}"))?;
        return Ok((ListenerSocket::WinPipe(Arc::new(listener)), pipe_name));
    }
    let _ = std::fs::remove_file(path);
    let addr = socket2::SockAddr::unix(path).map_err(|error| format!("bind {path}: {error}"))?;
    let socket = socket2::Socket::new(socket2::Domain::UNIX, socket2::Type::STREAM, None)
        .map_err(|error| format!("bind {path}: {error}"))?;
    socket
        .bind(&addr)
        .map_err(|error| format!("bind {path}: {error}"))?;
    socket
        .listen(128)
        .map_err(|error| format!("bind {path}: {error}"))?;
    let async_sock =
        async_io::Async::new(socket).map_err(|error| format!("bind {path}: {error}"))?;
    Ok((
        ListenerSocket::WinUnix(Arc::new(async_sock), path.to_string()),
        path.to_string(),
    ))
}

/// Bind a TCP listener on every address the name resolves to until one takes, and report the
/// address it actually got (port 0 asks the kernel for one).
async fn bind(hostname: &str, port: u16) -> Result<(ListenerSocket, String), String> {
    let addresses = tokio::net::lookup_host((hostname, port))
        .await
        .map_err(|error| format!("{hostname}: {error}"))?;
    let mut last = format!("{hostname}: {port} did not resolve to anything");
    for address in addresses {
        match tokio::net::TcpListener::bind(address).await {
            Ok(listener) => {
                let local = listener
                    .local_addr()
                    .map(|address| format!("{}\u{0}{}", address.ip(), address.port()))
                    .unwrap_or_default();
                return Ok((ListenerSocket::Tcp(Arc::new(listener)), local));
            }
            Err(error) => last = format!("bind {address}: {error}"),
        }
    }
    Err(last)
}

/// Bind a datagram socket and point it at the remote end. Both ends report back as text, because
/// the JS side wants the local address it actually got.
async fn open_datagram(
    remote_host: &str,
    remote_port: u16,
    local_host: &str,
    local_port: u16,
) -> Result<
    (
        Arc<tokio::net::UdpSocket>,
        watch::Sender<()>,
        watch::Receiver<()>,
        String,
    ),
    String,
> {
    let address = tokio::net::lookup_host((remote_host, remote_port))
        .await
        .map_err(|error| format!("{remote_host}: {error}"))?
        .next()
        .ok_or_else(|| format!("{remote_host}: did not resolve to anything"))?;

    // A datagram socket is always bound: with no local preference that is the wildcard on the
    // remote's family, with one it is exactly what the caller asked for.
    let bind = if local_host.is_empty() {
        if address.is_ipv6() {
            "[::]:0".to_string()
        } else {
            "0.0.0.0:0".to_string()
        }
    } else if local_host.contains(':') {
        format!("[{local_host}]:{local_port}")
    } else {
        format!("{local_host}:{local_port}")
    };
    let socket = tokio::net::UdpSocket::bind(bind.as_str())
        .await
        .map_err(|error| format!("bind {bind}: {error}"))?;
    // Connect on a datagram socket only fixes the peer: the kernel drops datagrams from anyone
    // else, which is what a socket with one remote end means.
    socket
        .connect(address)
        .await
        .map_err(|error| format!("{remote_host}:{remote_port}: {error}"))?;

    let local = socket
        .local_addr()
        .map(|address| format!("{}\u{0}{}", address.ip(), address.port()))
        .unwrap_or_default();
    let (stop, stopped) = watch::channel(());
    Ok((Arc::new(socket), stop, stopped, local))
}

/// The RangeError thrown when a value is out of range.
fn scope_range_error(scope: &mut Scope<'_>, message: &str) -> RuntimeError {
    match scope.new_native_error(NativeErrorKind::Range, message) {
        Ok(value) => RuntimeError::Exception(value),
        Err(error) => error,
    }
}

/// Resolve or reject the promise JS is holding.
fn settle(context: &mut Context, capability: PromiseCapability, reply: Reply) {
    match reply {
        Ok(payload) => {
            let value = match payload {
                Payload::Bytes(bytes) => bytes::give(context, &bytes).unwrap_or(Value::Undefined),
                Payload::Text(text) if text == EOF => Value::String(JsString::from_static(EOF)),
                Payload::Text(text) => match JsString::try_from_utf8(&text) {
                    Ok(text) => Value::String(text),
                    Err(_) => Value::Undefined,
                },
            };
            let _ = capability.resolve(context, value);
        }
        Err(message) => {
            let value = match context.new_native_error(NativeErrorKind::Type, &message) {
                Ok(value) => value,
                Err(_) => Value::Undefined,
            };
            let _ = capability.reject(context, value);
        }
    }
}
