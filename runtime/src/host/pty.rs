//! Pseudo-terminal (PTY) host support (`xmas:pty`).
//!
//! Spawns a child process attached to a fresh POSIX pseudo-terminal (`posix_openpt` / `grantpt` /
//! `unlockpt`, `setsid` + `TIOCSCTTY`), pumps master output over an async channel, and supports
//! writing, window resizing (`TIOCSWINSZ`), signaling, and explicit hangup (`close`). On non-Unix
//! targets every entry point refuses with an explicit platform error.

/// Exit information delivered when the child process terminates.
pub struct PtyExit {
    pub code: Option<i32>,
    pub signal: Option<i32>,
}

pub use imp::Pty;

#[cfg(unix)]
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
        pub output: smol::channel::Receiver<Vec<u8>>,
        pub exited: smol::channel::Receiver<PtyExit>,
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
                    Err(format!("fcntl F_DUPFD_CLOEXEC: {}", std::io::Error::last_os_error()))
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
            let (out_tx, output) = smol::channel::bounded(BACKLOG);
            let (exit_tx, exited) = smol::channel::bounded(1);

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
                        let rc = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) };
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
                                if smol::block_on(out_tx.send(buf[..n as usize].to_vec())).is_err() {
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
                        } else if (fds[0].revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL)) != 0
                        {
                            break;
                        }
                    }

                    // Only the reader closes `master_fd` and `wake_r`, preventing fd reuse races.
                    if let Some(fd) = shared.master.lock().unwrap_or_else(|e| e.into_inner()).take() {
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
                std::thread::spawn(move || loop {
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

                    let _ = exit_tx.send_blocking(PtyExit {
                        code: status.code(),
                        signal: status.signal(),
                    });
                    return;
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
                    libc::write(
                        fd,
                        data[written..].as_ptr().cast(),
                        data.len() - written,
                    )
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
                if matches!(err.raw_os_error(), Some(libc::EIO | libc::EBADF | libc::ENOTTY)) {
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

#[cfg(not(unix))]
mod imp {
    use super::PtyExit;

    pub struct Pty {
        pub pid: u32,
        pub output: smol::channel::Receiver<Vec<u8>>,
        pub exited: smol::channel::Receiver<PtyExit>,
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
            Err("xmas:pty is only supported on POSIX systems".to_string())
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
