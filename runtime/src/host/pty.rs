//! Pseudo-terminal (PTY) host support (`xmas:pty`).
//!
//! Spawns a child process attached to a fresh pseudo-terminal (Unix `posix_openpt` / `grantpt` /
//! `unlockpt` + `setsid` + `TIOCSCTTY`, or Windows `CreatePseudoConsole`), pumps master output over
//! an async channel, and supports writing, window resizing, signaling, and closing. On other
//! targets every entry point refuses with an explicit platform error.

/// Exit information delivered when the child process terminates.
pub struct PtyExit {
    pub code: Option<i32>,
    pub signal: Option<i32>,
}

pub use imp::Pty;

#[cfg(all(unix, feature = "libc"))]
mod imp {
    use std::ffi::CString;
    use std::os::unix::io::{FromRawFd, RawFd};
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::{Duration, Instant};

    use super::PtyExit;

    const READ_BUF: usize = 16 * 1024;
    const BACKLOG: usize = 32;
    const WATCH_EVERY: Duration = Duration::from_millis(5);
    const DRAIN_GRACE: Duration = Duration::from_millis(50);

    static PTSNAME_LOCK: Mutex<()> = Mutex::new(());

    struct SharedFds {
        /// Master fd used for writes and resizes; cleared on close. Only the reader thread actually
        /// calls `close(master_fd)` after waking via `wake_write` so `poll()` never races `close()`.
        master: Mutex<Option<RawFd>>,
        wake_write: Mutex<Option<RawFd>>,
    }

    pub struct Pty {
        pub pid: u32,
        shared: Arc<SharedFds>,
        child: Arc<Mutex<Child>>,
        pub output: crate::host::exec::PipeReader<Vec<u8>>,
        pub exited: crate::host::exec::PipeReader<PtyExit>,
    }

    impl Pty {
        pub fn spawn(
            file: &str,
            args: &[String],
            cwd: Option<&str>,
            env: &[(String, String)],
            cols: u16,
            rows: u16,
        ) -> Result<Self, String> {
            let real = crate::vfs::for_spawn(file, args, cwd)?;
            let (file, args, cwd) = match &real {
                Some((file, args, cwd)) => (file.as_str(), args.as_slice(), cwd.as_deref()),
                None => (file, args, cwd),
            };
            let master_fd = unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY) };
            if master_fd < 0 {
                return Err(format!("posix_openpt: {}", std::io::Error::last_os_error()));
            }
            if unsafe { libc::fcntl(master_fd, libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
                let err = std::io::Error::last_os_error();
                unsafe { libc::close(master_fd) };
                return Err(format!("fcntl master FD_CLOEXEC: {err}"));
            }
            if unsafe { libc::grantpt(master_fd) } != 0 {
                let err = std::io::Error::last_os_error();
                unsafe { libc::close(master_fd) };
                return Err(format!("grantpt: {err}"));
            }
            if unsafe { libc::unlockpt(master_fd) } != 0 {
                let err = std::io::Error::last_os_error();
                unsafe { libc::close(master_fd) };
                return Err(format!("unlockpt: {err}"));
            }
            let slave_path = {
                let _guard = PTSNAME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
                let ptr = unsafe { libc::ptsname(master_fd) };
                if ptr.is_null() {
                    let err = std::io::Error::last_os_error();
                    unsafe { libc::close(master_fd) };
                    return Err(format!("ptsname: {err}"));
                }
                unsafe { std::ffi::CStr::from_ptr(ptr) }.to_owned()
            };
            let slave_fd = unsafe {
                libc::open(
                    slave_path.as_ptr(),
                    libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC,
                )
            };
            if slave_fd < 0 {
                let err = std::io::Error::last_os_error();
                unsafe { libc::close(master_fd) };
                return Err(format!("open slave pty: {err}"));
            }

            let ws = libc::winsize {
                ws_row: rows.max(1),
                ws_col: cols.max(1),
                ws_xpixel: 0,
                ws_ypixel: 0,
            };
            unsafe {
                libc::ioctl(master_fd, libc::TIOCSWINSZ, &ws);
            }

            let dup_cloexec = |fd: RawFd| -> Result<RawFd, String> {
                let duped = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 0) };
                if duped < 0 {
                    Err(format!(
                        "fcntl F_DUPFD_CLOEXEC: {}",
                        std::io::Error::last_os_error()
                    ))
                } else {
                    Ok(duped)
                }
            };
            let stdin_fd = match dup_cloexec(slave_fd) {
                Ok(fd) => fd,
                Err(err) => {
                    unsafe {
                        libc::close(slave_fd);
                        libc::close(master_fd);
                    }
                    return Err(err);
                }
            };
            let stdout_fd = match dup_cloexec(slave_fd) {
                Ok(fd) => fd,
                Err(err) => {
                    unsafe {
                        libc::close(stdin_fd);
                        libc::close(slave_fd);
                        libc::close(master_fd);
                    }
                    return Err(err);
                }
            };
            let stderr_fd = match dup_cloexec(slave_fd) {
                Ok(fd) => fd,
                Err(err) => {
                    unsafe {
                        libc::close(stdin_fd);
                        libc::close(stdout_fd);
                        libc::close(slave_fd);
                        libc::close(master_fd);
                    }
                    return Err(err);
                }
            };

            let mut wake = [0 as RawFd; 2];
            if unsafe { libc::pipe(wake.as_mut_ptr()) } < 0 {
                let err = std::io::Error::last_os_error();
                unsafe {
                    libc::close(stdin_fd);
                    libc::close(stdout_fd);
                    libc::close(stderr_fd);
                    libc::close(slave_fd);
                    libc::close(master_fd);
                }
                return Err(format!("pipe: {err}"));
            }
            unsafe {
                libc::fcntl(wake[0], libc::F_SETFD, libc::FD_CLOEXEC);
                libc::fcntl(wake[1], libc::F_SETFD, libc::FD_CLOEXEC);
            }

            let mut cmd = Command::new(file);
            cmd.args(args);
            if let Some(dir) = cwd {
                cmd.current_dir(dir);
            }
            cmd.env_clear();
            for (k, v) in env {
                cmd.env(k, v);
            }
            unsafe {
                cmd.stdin(Stdio::from_raw_fd(stdin_fd));
                cmd.stdout(Stdio::from_raw_fd(stdout_fd));
                cmd.stderr(Stdio::from_raw_fd(stderr_fd));
                cmd.pre_exec(|| {
                    if libc::setsid() < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    if libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }

            let spawned = cmd.spawn();
            // Always close parent's original slave descriptor so master reads observe EOF when the
            // child exits.
            unsafe {
                libc::close(slave_fd);
            }
            let child = match spawned {
                Ok(child) => child,
                Err(err) => {
                    unsafe {
                        libc::close(wake[0]);
                        libc::close(wake[1]);
                        libc::close(master_fd);
                    }
                    let _ = CString::new(file);
                    return Err(format!("{file}: {err}"));
                }
            };

            let pid = child.id();
            let shared = Arc::new(SharedFds {
                master: Mutex::new(Some(master_fd)),
                wake_write: Mutex::new(Some(wake[1])),
            });
            let (out_tx, output) = crate::host::exec::pipe_channel(BACKLOG);
            let (exit_tx, exited) = crate::host::exec::pipe_channel(1);

            let drained = Arc::new((Mutex::new(false), Condvar::new()));
            let closed_flag = Arc::new(AtomicBool::new(false));

            {
                let shared = Arc::clone(&shared);
                let drained = Arc::clone(&drained);
                let wake_r = wake[0];
                std::thread::spawn(move || {
                    let mut buf = vec![0u8; READ_BUF];
                    loop {
                        let mut fds = [
                            libc::pollfd {
                                fd: master_fd,
                                events: libc::POLLIN,
                                revents: 0,
                            },
                            libc::pollfd {
                                fd: wake_r,
                                events: libc::POLLIN,
                                revents: 0,
                            },
                        ];
                        let rc =
                            unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) };
                        if rc < 0 {
                            let err = std::io::Error::last_os_error();
                            if err.kind() == std::io::ErrorKind::Interrupted {
                                continue;
                            }
                            break;
                        }
                        if fds[1].revents != 0 {
                            break;
                        }
                        if (fds[0].revents & libc::POLLIN) != 0 {
                            let n = unsafe {
                                libc::read(master_fd, buf.as_mut_ptr().cast(), buf.len())
                            };
                            if n > 0 {
                                if out_tx.blocking_send(buf[..n as usize].to_vec()).is_err() {
                                    break;
                                }
                            } else if n == 0 {
                                break;
                            } else {
                                let err = std::io::Error::last_os_error();
                                match err.raw_os_error() {
                                    Some(libc::EINTR | libc::EAGAIN) => continue,
                                    _ => break,
                                }
                            }
                        } else if (fds[0].revents
                            & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL))
                            != 0
                        {
                            break;
                        }
                    }

                    // Only the reader closes `master_fd` and `wake_r`, preventing fd reuse races.
                    if let Some(fd) = shared
                        .master
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .take()
                    {
                        unsafe {
                            libc::close(fd);
                        }
                    }
                    if let Some(fd) = shared
                        .wake_write
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .take()
                    {
                        unsafe {
                            libc::close(fd);
                        }
                    }
                    unsafe {
                        libc::close(wake_r);
                    }
                    drop(out_tx);
                    let (lock, cv) = &*drained;
                    let mut done = lock.lock().unwrap_or_else(|e| e.into_inner());
                    *done = true;
                    cv.notify_all();
                });
            }

            let child = Arc::new(Mutex::new(child));
            {
                let child = Arc::clone(&child);
                let drained = Arc::clone(&drained);
                let closed_flag = Arc::clone(&closed_flag);
                std::thread::spawn(move || {
                    loop {
                        let status = {
                            let mut guard = match child.lock() {
                                Ok(guard) => guard,
                                Err(_) => return,
                            };
                            match guard.try_wait() {
                                Ok(Some(status)) => status,
                                Ok(None) => {
                                    drop(guard);
                                    std::thread::sleep(WATCH_EVERY);
                                    continue;
                                }
                                Err(_) => return,
                            }
                        };

                        if !closed_flag.load(Ordering::Relaxed) {
                            let (lock, cv) = &*drained;
                            let mut done = lock.lock().unwrap_or_else(|e| e.into_inner());
                            let deadline = Instant::now() + DRAIN_GRACE;
                            while !*done {
                                let left = deadline.saturating_duration_since(Instant::now());
                                if left.is_zero() {
                                    break;
                                }
                                let (next, res) = cv
                                    .wait_timeout(done, left)
                                    .unwrap_or_else(|e| e.into_inner());
                                done = next;
                                if res.timed_out() {
                                    break;
                                }
                            }
                        }

                        let _ = exit_tx.blocking_send(PtyExit {
                            code: status.code(),
                            signal: status.signal(),
                        });
                        return;
                    }
                });
            }

            Ok(Pty {
                pid,
                shared,
                child,
                output,
                exited,
            })
        }

        pub fn write(&self, data: &[u8]) -> Result<(), String> {
            let guard = self
                .shared
                .master
                .lock()
                .map_err(|_| "pty master lock poisoned".to_string())?;
            let Some(fd) = *guard else {
                return Ok(());
            };
            let mut written = 0;
            while written < data.len() {
                let n = unsafe {
                    libc::write(fd, data[written..].as_ptr().cast(), data.len() - written)
                };
                if n > 0 {
                    written += n as usize;
                } else if n < 0 {
                    let err = std::io::Error::last_os_error();
                    match err.raw_os_error() {
                        Some(libc::EINTR) => continue,
                        Some(libc::EIO | libc::EBADF) => return Ok(()),
                        _ => return Err(format!("pty write: {err}")),
                    }
                } else {
                    break;
                }
            }
            Ok(())
        }

        pub fn resize(&self, cols: u16, rows: u16) -> Result<(), String> {
            let guard = self
                .shared
                .master
                .lock()
                .map_err(|_| "pty master lock poisoned".to_string())?;
            let Some(fd) = *guard else {
                return Ok(());
            };
            let ws = libc::winsize {
                ws_row: rows.max(1),
                ws_col: cols.max(1),
                ws_xpixel: 0,
                ws_ypixel: 0,
            };
            if unsafe { libc::ioctl(fd, libc::TIOCSWINSZ, &ws) } < 0 {
                let err = std::io::Error::last_os_error();
                if matches!(
                    err.raw_os_error(),
                    Some(libc::EIO | libc::EBADF | libc::ENOTTY)
                ) {
                    return Ok(());
                }
                return Err(format!("pty resize: {err}"));
            }
            Ok(())
        }

        pub fn kill(&self, signal: Option<i32>) -> Result<(), String> {
            let mut guard = self
                .child
                .lock()
                .map_err(|_| "pty child lock poisoned".to_string())?;
            if guard.try_wait().map_err(|e| e.to_string())?.is_some() {
                return Ok(());
            }
            let sig = signal.unwrap_or(libc::SIGTERM);
            if unsafe { libc::kill(self.pid as libc::pid_t, sig) } < 0 {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::ESRCH) {
                    return Ok(());
                }
                return Err(format!("pty kill: {err}"));
            }
            Ok(())
        }

        pub fn close(&self) {
            self.output.close();
            if let Ok(mut guard) = self.shared.wake_write.lock()
                && let Some(wake_fd) = guard.take()
            {
                let byte = [1u8; 1];
                unsafe {
                    libc::write(wake_fd, byte.as_ptr().cast(), 1);
                    libc::close(wake_fd);
                }
            }
        }
    }

    impl Drop for Pty {
        fn drop(&mut self) {
            self.close();
        }
    }
}

#[cfg(windows)]
mod imp {
    use std::collections::HashSet;
    use std::ffi::c_void;
    use std::fs::File;
    use std::io::{Read, Write};
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::{Duration, Instant};

    use super::PtyExit;

    const READ_BUF: usize = 16 * 1024;
    const BACKLOG: usize = 32;
    const DRAIN_GRACE: Duration = Duration::from_millis(500);
    const PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE: usize = 0x0002_0016;
    const EXTENDED_STARTUPINFO_PRESENT: u32 = 0x0008_0000;
    const CREATE_UNICODE_ENVIRONMENT: u32 = 0x0000_0400;
    const STARTF_USESTDHANDLES: u32 = 0x0000_0100;
    const INFINITE: u32 = 0xFFFF_FFFF;
    const ERROR_BROKEN_PIPE: i32 = 109;
    const ERROR_NO_DATA: i32 = 232;

    type Handle = *mut c_void;

    #[derive(Clone, Copy)]
    struct SendHandle(Handle);

    unsafe impl Send for SendHandle {}
    unsafe impl Sync for SendHandle {}

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Coord {
        x: i16,
        y: i16,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct StartupInfoW {
        cb: u32,
        lp_reserved: *mut u16,
        lp_desktop: *mut u16,
        lp_title: *mut u16,
        dw_x: u32,
        dw_y: u32,
        dw_x_size: u32,
        dw_y_size: u32,
        dw_x_count_chars: u32,
        dw_y_count_chars: u32,
        dw_fill_attribute: u32,
        dw_flags: u32,
        w_show_window: u16,
        cb_reserved2: u16,
        lp_reserved2: *mut u8,
        h_std_input: Handle,
        h_std_output: Handle,
        h_std_error: Handle,
    }

    #[repr(C)]
    struct StartupInfoExW {
        startup_info: StartupInfoW,
        lp_attribute_list: *mut c_void,
    }

    #[repr(C)]
    struct ProcessInformation {
        h_process: Handle,
        h_thread: Handle,
        dw_process_id: u32,
        dw_thread_id: u32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreatePipe(
            read_pipe: *mut Handle,
            write_pipe: *mut Handle,
            security_attributes: *const c_void,
            size: u32,
        ) -> i32;
        fn CreatePseudoConsole(
            size: Coord,
            input: Handle,
            output: Handle,
            flags: u32,
            hpc: *mut Handle,
        ) -> i32;
        fn ResizePseudoConsole(hpc: Handle, size: Coord) -> i32;
        fn ClosePseudoConsole(hpc: Handle);
        fn InitializeProcThreadAttributeList(
            attribute_list: *mut c_void,
            attribute_count: u32,
            flags: u32,
            size: *mut usize,
        ) -> i32;
        fn UpdateProcThreadAttribute(
            attribute_list: *mut c_void,
            flags: u32,
            attribute: usize,
            value: *const c_void,
            size: usize,
            previous_value: *mut c_void,
            return_size: *const usize,
        ) -> i32;
        fn DeleteProcThreadAttributeList(attribute_list: *mut c_void);
        fn CreateProcessW(
            application_name: *const u16,
            command_line: *mut u16,
            process_attributes: *const c_void,
            thread_attributes: *const c_void,
            inherit_handles: i32,
            creation_flags: u32,
            environment: *const c_void,
            current_directory: *const u16,
            startup_info: *const StartupInfoExW,
            process_information: *mut ProcessInformation,
        ) -> i32;
        fn CreateJobObjectW(security_attributes: *const c_void, name: *const u16) -> Handle;
        fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
        fn TerminateJobObject(job: Handle, exit_code: u32) -> i32;
        fn TerminateProcess(process: Handle, exit_code: u32) -> i32;
        fn WaitForSingleObject(handle: Handle, milliseconds: u32) -> u32;
        fn GetExitCodeProcess(process: Handle, exit_code: *mut u32) -> i32;
    }

    struct AttrList {
        buf: Vec<usize>,
        initialized: bool,
    }

    impl AttrList {
        fn with_pseudoconsole(hpc: Handle) -> Result<Self, String> {
            let mut bytes = 0usize;
            unsafe {
                InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut bytes);
            }
            if bytes == 0 {
                return Err(format!(
                    "InitializeProcThreadAttributeList size: {}",
                    std::io::Error::last_os_error()
                ));
            }
            let words = bytes.div_ceil(std::mem::size_of::<usize>());
            let mut list = Self {
                buf: vec![0usize; words],
                initialized: false,
            };
            if unsafe {
                InitializeProcThreadAttributeList(list.buf.as_mut_ptr().cast(), 1, 0, &mut bytes)
            } == 0
            {
                return Err(format!(
                    "InitializeProcThreadAttributeList: {}",
                    std::io::Error::last_os_error()
                ));
            }
            list.initialized = true;
            if unsafe {
                UpdateProcThreadAttribute(
                    list.buf.as_mut_ptr().cast(),
                    0,
                    PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
                    hpc.cast_const(),
                    std::mem::size_of::<Handle>(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            } == 0
            {
                return Err(format!(
                    "UpdateProcThreadAttribute: {}",
                    std::io::Error::last_os_error()
                ));
            }
            Ok(list)
        }

        fn as_mut_ptr(&mut self) -> *mut c_void {
            self.buf.as_mut_ptr().cast()
        }
    }

    impl Drop for AttrList {
        fn drop(&mut self) {
            if self.initialized {
                unsafe {
                    DeleteProcThreadAttributeList(self.buf.as_mut_ptr().cast());
                }
            }
        }
    }

    struct SharedHandles {
        hpc: Mutex<Option<SendHandle>>,
        in_write: Mutex<Option<File>>,
        job: Mutex<Option<OwnedHandle>>,
        process: Mutex<Option<OwnedHandle>>,
        closed: AtomicBool,
    }

    impl SharedHandles {
        fn close_in_write(&self) {
            let file = self.in_write.lock().ok().and_then(|mut guard| guard.take());
            drop(file);
        }

        fn close_conpty(&self) {
            if let Ok(mut guard) = self.hpc.lock()
                && let Some(hpc) = guard.take()
            {
                drop(guard);
                unsafe {
                    ClosePseudoConsole(hpc.0);
                }
            }
        }

        fn close_conpty_async(&self) {
            if let Ok(mut guard) = self.hpc.lock()
                && let Some(hpc) = guard.take()
            {
                drop(guard);
                std::thread::spawn(move || {
                    let hpc = hpc;
                    unsafe {
                        ClosePseudoConsole(hpc.0);
                    }
                });
            }
        }

        fn terminate(&self) {
            if let Ok(guard) = self.job.lock()
                && let Some(job) = guard.as_ref()
            {
                unsafe {
                    TerminateJobObject(job.as_raw_handle(), 1);
                }
            }
            if let Ok(guard) = self.process.lock()
                && let Some(proc) = guard.as_ref()
            {
                unsafe {
                    TerminateProcess(proc.as_raw_handle(), 1);
                }
            }
        }
    }

    pub struct Pty {
        pub pid: u32,
        shared: Arc<SharedHandles>,
        pub output: crate::host::exec::PipeReader<Vec<u8>>,
        pub exited: crate::host::exec::PipeReader<PtyExit>,
    }

    fn to_wide_null(text: &str) -> Vec<u16> {
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        wide.push(0);
        wide
    }

    fn push_win_arg(out: &mut String, arg: &str) {
        if !arg.is_empty()
            && !arg
                .chars()
                .any(|c| matches!(c, ' ' | '\t' | '"' | '\n' | '\x0b'))
        {
            out.push_str(arg);
            return;
        }
        out.push('"');
        let mut backslashes = 0usize;
        for ch in arg.chars() {
            if ch == '\\' {
                backslashes += 1;
            } else if ch == '"' {
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            } else {
                if backslashes > 0 {
                    out.extend(std::iter::repeat_n('\\', backslashes));
                    backslashes = 0;
                }
                out.push(ch);
            }
        }
        if backslashes > 0 {
            out.extend(std::iter::repeat_n('\\', backslashes * 2));
        }
        out.push('"');
    }

    fn build_command_line(program: &str, args: &[String]) -> Vec<u16> {
        let mut line = String::new();
        push_win_arg(&mut line, program);
        for arg in args {
            line.push(' ');
            push_win_arg(&mut line, arg);
        }
        to_wide_null(&line)
    }

    fn build_env_block(env: &[(String, String)]) -> Vec<u16> {
        let mut seen = HashSet::new();
        let mut deduped: Vec<(&str, &str)> = Vec::with_capacity(env.len());
        for (k, v) in env.iter().rev() {
            if k.is_empty() || k.contains('=') {
                continue;
            }
            if seen.insert(k.to_ascii_uppercase()) {
                deduped.push((k.as_str(), v.as_str()));
            }
        }
        deduped.sort_by_key(|(a, _)| a.to_ascii_uppercase());
        let mut block = Vec::new();
        for (k, v) in deduped {
            block.extend(k.encode_utf16());
            block.push(b'=' as u16);
            block.extend(v.encode_utf16());
            block.push(0);
        }
        if block.is_empty() {
            block.push(0);
        }
        block.push(0);
        block
    }

    fn coord_from(cols: u16, rows: u16) -> Coord {
        Coord {
            x: cols.clamp(1, i16::MAX as u16) as i16,
            y: rows.clamp(1, i16::MAX as u16) as i16,
        }
    }

    impl Pty {
        pub fn spawn(
            file: &str,
            args: &[String],
            cwd: Option<&str>,
            env: &[(String, String)],
            cols: u16,
            rows: u16,
        ) -> Result<Self, String> {
            let real = crate::vfs::for_spawn(file, args, cwd)?;
            let (file, args, cwd) = match &real {
                Some((file, args, cwd)) => (file.as_str(), args.as_slice(), cwd.as_deref()),
                None => (file, args, cwd),
            };
            let resolved = crate::host::exec::resolve_program(file, env)?;
            let resolved_str = resolved.to_string_lossy().replace('/', "\\");
            let is_batch = Path::new(&resolved_str)
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("bat") || e.eq_ignore_ascii_case("cmd"));

            let (app_wide, mut cmdline) = if is_batch {
                let cmd_exe = crate::host::exec::resolve_program("cmd.exe", env)?;
                let cmd_str = cmd_exe.to_string_lossy().replace('/', "\\");
                let mut cmd_args = Vec::with_capacity(args.len() + 2);
                cmd_args.push("/c".to_string());
                cmd_args.push(resolved_str);
                cmd_args.extend(args.iter().cloned());
                (
                    Some(to_wide_null(&cmd_str)),
                    build_command_line(&cmd_str, &cmd_args),
                )
            } else {
                let app = Path::new(&resolved_str)
                    .is_file()
                    .then(|| to_wide_null(&resolved_str));
                let line = build_command_line(&resolved_str, args);
                (app, line)
            };

            let mut in_read: Handle = std::ptr::null_mut();
            let mut in_write: Handle = std::ptr::null_mut();
            if unsafe { CreatePipe(&mut in_read, &mut in_write, std::ptr::null(), 0) } == 0 {
                return Err(format!(
                    "CreatePipe(in): {}",
                    std::io::Error::last_os_error()
                ));
            }
            let in_read = unsafe { OwnedHandle::from_raw_handle(in_read) };
            let in_write = unsafe { File::from_raw_handle(in_write) };

            let mut out_read: Handle = std::ptr::null_mut();
            let mut out_write: Handle = std::ptr::null_mut();
            if unsafe { CreatePipe(&mut out_read, &mut out_write, std::ptr::null(), 0) } == 0 {
                return Err(format!(
                    "CreatePipe(out): {}",
                    std::io::Error::last_os_error()
                ));
            }
            let out_read = unsafe { File::from_raw_handle(out_read) };
            let out_write = unsafe { OwnedHandle::from_raw_handle(out_write) };

            let mut hpc: Handle = std::ptr::null_mut();
            let hr = unsafe {
                CreatePseudoConsole(
                    coord_from(cols, rows),
                    in_read.as_raw_handle(),
                    out_write.as_raw_handle(),
                    0,
                    &mut hpc,
                )
            };
            if hr < 0 {
                return Err(format!("CreatePseudoConsole failed: 0x{:08x}", hr as u32));
            }

            let mut attr_list = match AttrList::with_pseudoconsole(hpc) {
                Ok(list) => list,
                Err(err) => {
                    unsafe {
                        ClosePseudoConsole(hpc);
                    }
                    return Err(err);
                }
            };

            let si = StartupInfoExW {
                startup_info: StartupInfoW {
                    cb: std::mem::size_of::<StartupInfoExW>() as u32,
                    lp_reserved: std::ptr::null_mut(),
                    lp_desktop: std::ptr::null_mut(),
                    lp_title: std::ptr::null_mut(),
                    dw_x: 0,
                    dw_y: 0,
                    dw_x_size: 0,
                    dw_y_size: 0,
                    dw_x_count_chars: 0,
                    dw_y_count_chars: 0,
                    dw_fill_attribute: 0,
                    // Clear standard handle inheritance on the ConPTY startup block so ConPTY binds stdio cleanly.
                    dw_flags: STARTF_USESTDHANDLES,
                    w_show_window: 0,
                    cb_reserved2: 0,
                    lp_reserved2: std::ptr::null_mut(),
                    h_std_input: std::ptr::null_mut(),
                    h_std_output: std::ptr::null_mut(),
                    h_std_error: std::ptr::null_mut(),
                },
                lp_attribute_list: attr_list.as_mut_ptr(),
            };

            let env_block = build_env_block(env);
            let cwd_wide = cwd.map(to_wide_null);
            let mut pi = ProcessInformation {
                h_process: std::ptr::null_mut(),
                h_thread: std::ptr::null_mut(),
                dw_process_id: 0,
                dw_thread_id: 0,
            };

            let created = unsafe {
                CreateProcessW(
                    app_wide.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
                    cmdline.as_mut_ptr(),
                    std::ptr::null(),
                    std::ptr::null(),
                    0,
                    EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
                    env_block.as_ptr().cast(),
                    cwd_wide.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
                    &si,
                    &mut pi,
                )
            };
            drop(attr_list);
            // Close parent-side ConPTY pipe ends only after CreateProcessW attaches the child process.
            drop(in_read);
            drop(out_write);
            if created == 0 {
                let err = std::io::Error::last_os_error();
                unsafe {
                    ClosePseudoConsole(hpc);
                }
                return Err(format!("{file}: {err}"));
            }
            let process = unsafe { OwnedHandle::from_raw_handle(pi.h_process) };
            if !pi.h_thread.is_null() {
                drop(unsafe { OwnedHandle::from_raw_handle(pi.h_thread) });
            }

            let job_raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            let job = if !job_raw.is_null() {
                let job_handle = unsafe { OwnedHandle::from_raw_handle(job_raw) };
                if unsafe {
                    AssignProcessToJobObject(job_handle.as_raw_handle(), process.as_raw_handle())
                } == 0
                {
                    None
                } else {
                    Some(job_handle)
                }
            } else {
                None
            };

            let pid = pi.dw_process_id;
            let proc_handle = SendHandle(process.as_raw_handle());
            let shared = Arc::new(SharedHandles {
                hpc: Mutex::new(Some(SendHandle(hpc))),
                in_write: Mutex::new(Some(in_write)),
                job: Mutex::new(job),
                process: Mutex::new(Some(process)),
                closed: AtomicBool::new(false),
            });

            let (out_tx, output) = crate::host::exec::pipe_channel(BACKLOG);
            let (exit_tx, exited) = crate::host::exec::pipe_channel(1);
            let drained = Arc::new((Mutex::new(false), Condvar::new()));

            {
                let shared = Arc::clone(&shared);
                let drained = Arc::clone(&drained);
                std::thread::spawn(move || {
                    let mut out_read = out_read;
                    let mut out_tx = Some(out_tx);
                    let mut buf = vec![0u8; READ_BUF];
                    loop {
                        match out_read.read(&mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                let drop_tx = if shared.closed.load(Ordering::Acquire) {
                                    true
                                } else if let Some(tx) = out_tx.as_ref() {
                                    tx.blocking_send(buf[..n].to_vec()).is_err()
                                } else {
                                    false
                                };
                                if drop_tx {
                                    // Keep draining out_read until EOF so ClosePseudoConsole cannot
                                    // block on an un-drained pipe buffer after close().
                                    out_tx = None;
                                }
                            }
                        }
                    }
                    drop(out_read);
                    drop(out_tx);
                    let (lock, cv) = &*drained;
                    let mut done = lock.lock().unwrap_or_else(|e| e.into_inner());
                    *done = true;
                    cv.notify_all();
                });
            }

            {
                let shared = Arc::clone(&shared);
                let drained = Arc::clone(&drained);
                std::thread::spawn(move || {
                    let proc_handle = proc_handle;
                    unsafe {
                        WaitForSingleObject(proc_handle.0, INFINITE);
                    }
                    let mut exit_code = 0u32;
                    let has_code =
                        unsafe { GetExitCodeProcess(proc_handle.0, &mut exit_code) } != 0;

                    shared.close_in_write();
                    shared.close_conpty();

                    let (lock, cv) = &*drained;
                    let mut done = lock.lock().unwrap_or_else(|e| e.into_inner());
                    let deadline = Instant::now() + DRAIN_GRACE;
                    while !*done {
                        let left = deadline.saturating_duration_since(Instant::now());
                        if left.is_zero() {
                            break;
                        }
                        let (next, res) = cv
                            .wait_timeout(done, left)
                            .unwrap_or_else(|e| e.into_inner());
                        done = next;
                        if res.timed_out() {
                            break;
                        }
                    }

                    let process = shared.process.lock().ok().and_then(|mut g| g.take());
                    drop(process);
                    let job = shared.job.lock().ok().and_then(|mut g| g.take());
                    drop(job);

                    let _ = exit_tx.blocking_send(PtyExit {
                        code: has_code.then_some(exit_code as i32),
                        signal: None,
                    });
                });
            }

            Ok(Pty {
                pid,
                shared,
                output,
                exited,
            })
        }

        pub fn write(&self, data: &[u8]) -> Result<(), String> {
            let mut guard = self
                .shared
                .in_write
                .lock()
                .map_err(|_| "pty input lock poisoned".to_string())?;
            let Some(file) = guard.as_mut() else {
                return Ok(());
            };
            let mut written = 0usize;
            while written < data.len() {
                match file.write(&data[written..]) {
                    Ok(0) => break,
                    Ok(n) => written += n,
                    Err(err) => {
                        if err.kind() == std::io::ErrorKind::BrokenPipe
                            || matches!(err.raw_os_error(), Some(ERROR_BROKEN_PIPE | ERROR_NO_DATA))
                        {
                            return Ok(());
                        }
                        return Err(format!("pty write: {err}"));
                    }
                }
            }
            Ok(())
        }

        pub fn resize(&self, cols: u16, rows: u16) -> Result<(), String> {
            let guard = self
                .shared
                .hpc
                .lock()
                .map_err(|_| "pty console lock poisoned".to_string())?;
            let Some(hpc) = *guard else {
                return Ok(());
            };
            let hr = unsafe { ResizePseudoConsole(hpc.0, coord_from(cols, rows)) };
            if hr < 0 {
                return Err(format!("ResizePseudoConsole failed: 0x{:08x}", hr as u32));
            }
            Ok(())
        }

        pub fn kill(&self, _signal: Option<i32>) -> Result<(), String> {
            self.shared.terminate();
            Ok(())
        }

        pub fn close(&self) {
            self.shared.closed.store(true, Ordering::Release);
            self.output.close();
            self.shared.close_in_write();
            self.shared.close_conpty_async();
        }
    }

    impl Drop for Pty {
        fn drop(&mut self) {
            self.shared.terminate();
            self.close();
        }
    }
}

#[cfg(not(any(all(unix, feature = "libc"), windows)))]
mod imp {
    use super::PtyExit;

    pub struct Pty {
        pub pid: u32,
        pub output: crate::host::exec::PipeReader<Vec<u8>>,
        pub exited: crate::host::exec::PipeReader<PtyExit>,
    }

    impl Pty {
        pub fn spawn(
            _file: &str,
            _args: &[String],
            _cwd: Option<&str>,
            _env: &[(String, String)],
            _cols: u16,
            _rows: u16,
        ) -> Result<Self, String> {
            Err("xmas:pty is not supported on this platform".to_string())
        }

        pub fn write(&self, _data: &[u8]) -> Result<(), String> {
            Ok(())
        }

        pub fn resize(&self, _cols: u16, _rows: u16) -> Result<(), String> {
            Ok(())
        }

        pub fn kill(&self, _signal: Option<i32>) -> Result<(), String> {
            Ok(())
        }

        pub fn close(&self) {}
    }
}
