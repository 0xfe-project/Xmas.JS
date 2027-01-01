//! fs: asynchronous file operations, shaped after Node's fs.promises.
//!
//! Every operation is: create a promise, park the settlement closure, hand the work off to crate::host::io_runtime().spawn, return the promise.
//! The work runs on Tokio's thread pool (tokio::fs internally just uses unblock); the result goes through host::pending's
//! channel back to the thread that owns the realm and settles there, so the JS side sees a normal promise.
//!
//! All byte input/output goes through ArrayBuffer (modules::bytes), no longer detouring through base64:
//! An 8MB file encoded as base64 takes up three times as much on the heap.

use std::io::Write;
use std::path::PathBuf;
use std::time::UNIX_EPOCH;

use tachyon::engine::api::core::{
    Context, Js, JsString, NativeErrorKind, ObjectRef, PromiseCapability, RuntimeError, Scope,
    Value,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::driver::Driver;
use crate::host::Payload;
use crate::host::pending::{Job, Pending, Reply};
use crate::modules::bytes;
use crate::modules::quote;
use crate::modules::throw;

const PRELUDE: &str = include_str!("../../js/fs.js");

pub fn install(driver: &mut Driver) -> Result<(), String> {
    use tachyon::engine::api::core::Js;

    let global = driver
        .context()
        .global_object()
        .map_err(|error| format!("global: {error}"))?;
    let pending = driver.host.pending.clone();

    {
        let pending = pending.clone();
        driver
            .context()
            .define_function(
                &global,
                "__fs_read_file",
                1,
                move |scope: &mut Scope<'_>, path: String| {
                    start(scope, &pending, async move {
                        if let Some(read) = crate::vfs::read(&path) {
                            return read
                                .map(Payload::Bytes)
                                .map_err(|error| describe_path(&error, "open", &path));
                        }
                        tokio::fs::read(&path)
                            .await
                            .map(Payload::Bytes)
                            .map_err(|error| describe_path(&error, "open", &path))
                    })
                },
            )
            .map_err(|error| format!("__fs_read_file: {error}"))?;
    }

    {
        let pending = pending.clone();
        driver
            .context()
            .define_function(
                &global,
                "__fs_write_file",
                4,
                move |scope: &mut Scope<'_>,
                      path: String,
                      data: Value,
                      append: bool,
                      _encoding: String| {
                    let bytes = bytes::take(scope, &data)?;
                    start(scope, &pending, async move {
                        if let Some(error) = crate::vfs::deny_write(&path) {
                            return Err(describe_path(&error, "open", &path));
                        }
                        if append {
                            let mut file = tokio::fs::OpenOptions::new()
                                .create(true)
                                .write(true)
                                .append(true)
                                .open(&path)
                                .await
                                .map_err(|error| describe_path(&error, "open", &path))?;
                            file.write_all(&bytes)
                                .await
                                .map_err(|error| describe_path(&error, "write", &path))?;
                            file.flush()
                                .await
                                .map_err(|error| describe_path(&error, "write", &path))?;
                        } else {
                            tokio::fs::write(&path, bytes)
                                .await
                                .map_err(|error| describe_path(&error, "open", &path))?;
                        }
                        Ok(Payload::Bytes(Vec::new()))
                    })
                },
            )
            .map_err(|error| format!("__fs_write_file: {error}"))?;
    }

    {
        let pending = pending.clone();
        driver
            .context()
            .define_function(
                &global,
                "__fs_mkdir",
                3,
                move |scope: &mut Scope<'_>, path: String, recursive: bool, mode: f64| {
                    start(scope, &pending, async move {
                        let target = path.clone();
                        crate::host::unblock(move || mkdir_checked(&target, recursive, mode))
                            .await
                            .map(|()| Payload::Bytes(Vec::new()))
                            .map_err(|error| describe_path(&error, "mkdir", &path))
                    })
                },
            )
            .map_err(|error| format!("__fs_mkdir: {error}"))?;
    }

    {
        let pending = pending.clone();
        driver
            .context()
            .define_function(
                &global,
                "__fs_rm",
                3,
                move |scope: &mut Scope<'_>, path: String, recursive: bool, force: bool| {
                    start(scope, &pending, async move {
                        let target = PathBuf::from(&path);
                        if let Some(error) = crate::vfs::deny_write(&target) {
                            return Err(describe_path(&error, "rm", &path));
                        }
                        match tokio::fs::metadata(&target).await {
                            Err(_) if force => Ok(Payload::Bytes(Vec::new())),
                            Err(error) => Err(describe_path(&error, "stat", &path)),
                            Ok(meta) if meta.is_dir() => {
                                if !recursive {
                                    return Err(format!(
                                        "EISDIR: target is a directory, rm '{path}'"
                                    ));
                                }
                                tokio::fs::remove_dir_all(&target)
                                    .await
                                    .map(|()| Payload::Bytes(Vec::new()))
                                    .map_err(|error| describe_path(&error, "rm", &path))
                            }
                            Ok(_) => tokio::fs::remove_file(&target)
                                .await
                                .map(|()| Payload::Bytes(Vec::new()))
                                .map_err(|error| describe_path(&error, "rm", &path)),
                        }
                    })
                },
            )
            .map_err(|error| format!("__fs_rm: {error}"))?;
    }

    {
        let pending = pending.clone();
        driver
            .context()
            .define_function(
                &global,
                "__fs_rmdir",
                2,
                move |scope: &mut Scope<'_>, path: String, recursive: bool| {
                    start(scope, &pending, async move {
                        let target = PathBuf::from(&path);
                        if let Some(error) = crate::vfs::deny_write(&target) {
                            return Err(describe_path(&error, "rmdir", &path));
                        }
                        let outcome = if recursive {
                            tokio::fs::remove_dir_all(&target).await
                        } else {
                            tokio::fs::remove_dir(&target).await
                        };
                        outcome
                            .map(|()| Payload::Bytes(Vec::new()))
                            .map_err(|error| describe_path(&error, "rmdir", &path))
                    })
                },
            )
            .map_err(|error| format!("__fs_rmdir: {error}"))?;
    }

    {
        let pending = pending.clone();
        driver
            .context()
            .define_function(
                &global,
                "__fs_rename",
                2,
                move |scope: &mut Scope<'_>, from: String, to: String| {
                    start(scope, &pending, async move {
                        if let Some(error) =
                            crate::vfs::deny_write(&from).or_else(|| crate::vfs::deny_write(&to))
                        {
                            return Err(describe_path(&error, "rename", &from));
                        }
                        tokio::fs::rename(&from, &to)
                            .await
                            .map(|()| Payload::Bytes(Vec::new()))
                            .map_err(|error| describe_path(&error, "rename", &from))
                    })
                },
            )
            .map_err(|error| format!("__fs_rename: {error}"))?;
    }

    {
        let pending = pending.clone();
        driver
            .context()
            .define_function(
                &global,
                "__fs_copy",
                2,
                move |scope: &mut Scope<'_>, from: String, to: String| {
                    start(scope, &pending, async move {
                        if let Some(error) = crate::vfs::deny_write(&to) {
                            return Err(describe_path(&error, "copyfile", &to));
                        }
                        // Out of the embedded file system is a copy like any other.
                        if let Some(read) = crate::vfs::read(&from) {
                            let bytes =
                                read.map_err(|error| describe_path(&error, "copyfile", &from))?;
                            tokio::fs::write(&to, bytes)
                                .await
                                .map_err(|error| describe_path(&error, "copyfile", &to))?;
                            return Ok(Payload::Bytes(Vec::new()));
                        }
                        let mut source = tokio::fs::File::open(&from)
                            .await
                            .map_err(|error| describe_path(&error, "copyfile", &from))?;
                        let mut bytes = Vec::new();
                        source
                            .read_to_end(&mut bytes)
                            .await
                            .map_err(|error| describe_path(&error, "copyfile", &from))?;
                        tokio::fs::write(&to, bytes)
                            .await
                            .map_err(|error| describe_path(&error, "copyfile", &to))?;
                        Ok(Payload::Bytes(Vec::new()))
                    })
                },
            )
            .map_err(|error| format!("__fs_copy: {error}"))?;
    }

    {
        let pending = pending.clone();
        driver
            .context()
            .define_function(
                &global,
                "__fs_realpath",
                1,
                move |scope: &mut Scope<'_>, path: String| {
                    start(scope, &pending, async move {
                        let real = crate::paths::canonicalize_async(&path)
                            .await
                            .map_err(|error| describe_path(&error, "realpath", &path))?;
                        Ok(Payload::Text(real.to_string_lossy().into_owned()))
                    })
                },
            )
            .map_err(|error| format!("__fs_realpath: {error}"))?;
    }

    {
        let pending = pending.clone();
        driver
            .context()
            .define_function(
                &global,
                "__fs_readdir",
                1,
                move |scope: &mut Scope<'_>, path: String| {
                    start(scope, &pending, async move {
                        if let Some(entries) = crate::vfs::read_dir(&path) {
                            return entries
                                .map(|entries| Payload::Text(vfs_dirents(&entries)))
                                .map_err(|error| describe_path(&error, "scandir", &path));
                        }
                        let mut dir = tokio::fs::read_dir(&path)
                            .await
                            .map_err(|error| describe_path(&error, "scandir", &path))?;
                        let mut out = String::from("[");
                        let mut first = true;
                        while let Some(entry) = dir
                            .next_entry()
                            .await
                            .map_err(|error| describe_path(&error, "scandir", &path))?
                        {
                            let name = entry.file_name().to_string_lossy().into_owned();
                            let kind = entry.file_type().await.ok();
                            let is_dir = kind.map(|kind| kind.is_dir()).unwrap_or(false);
                            let is_link = kind.map(|kind| kind.is_symlink()).unwrap_or(false);
                            if !first {
                                out.push(',');
                            }
                            first = false;
                            out.push_str(&format!(
                                "{{\"name\":{},\"dir\":{},\"link\":{}}}",
                                quote(&name),
                                is_dir,
                                is_link
                            ));
                        }
                        out.push(']');
                        Ok(Payload::Text(out))
                    })
                },
            )
            .map_err(|error| format!("__fs_readdir: {error}"))?;
    }

    {
        let pending = pending.clone();
        driver
            .context()
            .define_function(
                &global,
                "__fs_stat",
                1,
                move |scope: &mut Scope<'_>, path: String| {
                    start(scope, &pending, async move {
                        if let Some(meta) = crate::vfs::metadata(&path) {
                            return meta
                                .map(|meta| Payload::Text(vfs_stat_json(&meta)))
                                .map_err(|error| describe_path(&error, "stat", &path));
                        }
                        let meta = tokio::fs::metadata(&path)
                            .await
                            .map_err(|error| describe_path(&error, "stat", &path))?;
                        #[cfg(windows)]
                        let id = crate::host::unblock(move || windows_path_id(&path, true)).await;
                        #[cfg(not(windows))]
                        let id = None;
                        Ok(Payload::Text(stat_json_with_id(&meta, id)))
                    })
                },
            )
            .map_err(|error| format!("__fs_stat: {error}"))?;
    }

    {
        let pending = pending.clone();
        driver
            .context()
            .define_function(
                &global,
                "__fs_lstat",
                1,
                move |scope: &mut Scope<'_>, path: String| {
                    start(scope, &pending, async move {
                        if let Some(meta) = crate::vfs::metadata(&path) {
                            return meta
                                .map(|meta| Payload::Text(vfs_stat_json(&meta)))
                                .map_err(|error| describe_path(&error, "lstat", &path));
                        }
                        let meta = tokio::fs::symlink_metadata(&path)
                            .await
                            .map_err(|error| describe_path(&error, "lstat", &path))?;
                        #[cfg(windows)]
                        let id = crate::host::unblock(move || windows_path_id(&path, false)).await;
                        #[cfg(not(windows))]
                        let id = None;
                        Ok(Payload::Text(stat_json_with_id(&meta, id)))
                    })
                },
            )
            .map_err(|error| format!("__fs_lstat: {error}"))?;
    }

    {
        let pending = pending.clone();
        driver
            .context()
            .define_function(
                &global,
                "__fs_access",
                2,
                move |scope: &mut Scope<'_>, path: String, mode: u32| {
                    start(scope, &pending, async move {
                        crate::host::unblock(move || access_check(&path, mode))
                            .await
                            .map(|()| Payload::Bytes(Vec::new()))
                    })
                },
            )
            .map_err(|error| format!("__fs_access: {error}"))?;
    }

    // ---------- the synchronous half ----------
    //
    // Node's *Sync calls, and what zx's helpers are built on (glob.sync, tmpfile). They block the
    // realm thread, which is the whole point of them: a script that wants a file now should not have
    // to become a state machine to get one.

    // access, and the four that change a name or a time. eta's boot path asks for access and unlink
    // while it is still reading its own configuration, so they cannot wait for a turn of the loop.
    {
        driver
            .context()
            .define_function(
                &global,
                "__fs_access_sync",
                2,
                move |scope: &mut Scope<'_>,
                      path: String,
                      mode: u32|
                      -> Result<Value, RuntimeError> {
                    match access_check(&path, mode) {
                        Ok(()) => Ok(Value::Bool(true)),
                        Err(message) => Err(throw(scope, &message)),
                    }
                },
            )
            .map_err(|error| format!("__fs_access_sync: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__fs_unlink_sync",
                1,
                move |scope: &mut Scope<'_>, path: String| -> Result<Value, RuntimeError> {
                    if let Some(error) = crate::vfs::deny_write(&path) {
                        return Err(throw(scope, &describe_path(&error, "unlink", &path)));
                    }
                    match std::fs::remove_file(&path) {
                        Ok(()) => Ok(Value::Undefined),
                        Err(error) => Err(throw(scope, &describe_path(&error, "unlink", &path))),
                    }
                },
            )
            .map_err(|error| format!("__fs_unlink_sync: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__fs_rmdir_sync",
                2,
                move |scope: &mut Scope<'_>,
                      path: String,
                      recursive: bool|
                      -> Result<Value, RuntimeError> {
                    if let Some(error) = crate::vfs::deny_write(&path) {
                        return Err(throw(scope, &describe_path(&error, "rmdir", &path)));
                    }
                    let answer = if recursive {
                        std::fs::remove_dir_all(&path)
                    } else {
                        std::fs::remove_dir(&path)
                    };
                    match answer {
                        Ok(()) => Ok(Value::Undefined),
                        Err(error) => Err(throw(scope, &describe_path(&error, "rmdir", &path))),
                    }
                },
            )
            .map_err(|error| format!("__fs_rmdir_sync: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__fs_copy_sync",
                2,
                move |scope: &mut Scope<'_>,
                      from: String,
                      to: String|
                      -> Result<Value, RuntimeError> {
                    if let Some(error) = crate::vfs::deny_write(&to) {
                        return Err(throw(scope, &describe_path(&error, "copyfile", &to)));
                    }
                    if let Some(read) = crate::vfs::read(&from) {
                        return match read
                            .and_then(|bytes| std::fs::write(&to, &bytes).map(|()| bytes.len()))
                        {
                            Ok(bytes) => Ok(text_value(&bytes.to_string())),
                            Err(error) => {
                                Err(throw(scope, &describe_path(&error, "copyfile", &from)))
                            }
                        };
                    }
                    match std::fs::copy(&from, &to) {
                        Ok(bytes) => Ok(text_value(&bytes.to_string())),
                        Err(error) => Err(throw(scope, &describe_path(&error, "copyfile", &from))),
                    }
                },
            )
            .map_err(|error| format!("__fs_copy_sync: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__fs_truncate_sync",
                2,
                move |scope: &mut Scope<'_>,
                      path: String,
                      length: f64|
                      -> Result<Value, RuntimeError> {
                    if let Some(error) = crate::vfs::deny_write(&path) {
                        return Err(throw(scope, &describe_path(&error, "truncate", &path)));
                    }
                    let open = std::fs::OpenOptions::new().write(true).open(&path);
                    match open.and_then(|file| file.set_len(length.max(0.0) as u64)) {
                        Ok(()) => Ok(Value::Undefined),
                        Err(error) => Err(throw(scope, &describe_path(&error, "truncate", &path))),
                    }
                },
            )
            .map_err(|error| format!("__fs_truncate_sync: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__fs_utimes_sync",
                3,
                move |scope: &mut Scope<'_>,
                      path: String,
                      atime: f64,
                      mtime: f64|
                      -> Result<Value, RuntimeError> {
                    // Milliseconds since the epoch, which is what the prelude hands over after it
                    // has turned whatever the caller passed (seconds, Date, string) into one unit.
                    let time = |ms: f64| -> std::time::SystemTime {
                        if ms.is_finite() && ms >= 0.0 {
                            UNIX_EPOCH + std::time::Duration::from_millis(ms as u64)
                        } else {
                            std::time::SystemTime::now()
                        }
                    };
                    if let Some(error) = crate::vfs::deny_write(&path) {
                        return Err(throw(scope, &describe_path(&error, "utimes", &path)));
                    }
                    #[cfg(windows)]
                    let file = {
                        use std::os::windows::fs::OpenOptionsExt;
                        // Windows requires FILE_WRITE_ATTRIBUTES (0x0100) for SetFileTime and
                        // FILE_FLAG_BACKUP_SEMANTICS (0x0200_0000) to open directories.
                        const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
                        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
                        std::fs::OpenOptions::new()
                            .access_mode(FILE_WRITE_ATTRIBUTES)
                            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
                            .open(&path)
                    };
                    #[cfg(not(windows))]
                    // A read-only file can still have its times set: futimens needs a descriptor,
                    // not write permission. Fall back to write access only if opening for read fails.
                    let file = std::fs::OpenOptions::new()
                        .read(true)
                        .open(&path)
                        .or_else(|_| std::fs::OpenOptions::new().write(true).open(&path));
                    let file = match file {
                        Ok(file) => file,
                        Err(error) => {
                            return Err(throw(scope, &describe_path(&error, "utimes", &path)));
                        }
                    };
                    let times = std::fs::FileTimes::new()
                        .set_accessed(time(atime))
                        .set_modified(time(mtime));
                    match file.set_times(times) {
                        Ok(()) => Ok(Value::Undefined),
                        Err(error) => Err(throw(scope, &describe_path(&error, "utimes", &path))),
                    }
                },
            )
            .map_err(|error| format!("__fs_utimes_sync: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__fs_readdir_sync",
                1,
                move |scope: &mut Scope<'_>, path: String| -> Result<Value, RuntimeError> {
                    if let Some(entries) = crate::vfs::read_dir(&path) {
                        return match entries {
                            Ok(entries) => Ok(text_value(&vfs_dirents(&entries))),
                            Err(error) => {
                                Err(throw(scope, &describe_path(&error, "scandir", &path)))
                            }
                        };
                    }
                    let entries = match std::fs::read_dir(&path) {
                        Ok(entries) => entries,
                        Err(error) => {
                            return Err(throw(scope, &describe_path(&error, "scandir", &path)));
                        }
                    };
                    let mut out = String::from("[");
                    let mut first = true;
                    for entry in entries {
                        let entry = match entry {
                            Ok(entry) => entry,
                            Err(error) => {
                                return Err(throw(scope, &describe_path(&error, "scandir", &path)));
                            }
                        };
                        let name = entry.file_name().to_string_lossy().into_owned();
                        let kind = entry.file_type().ok();
                        let is_dir = kind.map(|kind| kind.is_dir()).unwrap_or(false);
                        let is_link = kind.map(|kind| kind.is_symlink()).unwrap_or(false);
                        if !first {
                            out.push(',');
                        }
                        first = false;
                        out.push_str(&format!(
                            "{{\"name\":{},\"dir\":{},\"link\":{}}}",
                            quote(&name),
                            is_dir,
                            is_link
                        ));
                    }
                    out.push(']');
                    Ok(text_value(&out))
                },
            )
            .map_err(|error| format!("__fs_readdir_sync: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__fs_stat_sync",
                2,
                move |scope: &mut Scope<'_>,
                      path: String,
                      follow: bool|
                      -> Result<Value, RuntimeError> {
                    if let Some(meta) = crate::vfs::metadata(&path) {
                        return match meta {
                            Ok(meta) => Ok(text_value(&vfs_stat_json(&meta))),
                            Err(error) => Err(throw(
                                scope,
                                &describe_path(
                                    &error,
                                    if follow { "stat" } else { "lstat" },
                                    &path,
                                ),
                            )),
                        };
                    }
                    let meta = if follow {
                        std::fs::metadata(&path)
                    } else {
                        std::fs::symlink_metadata(&path)
                    };
                    match meta {
                        Ok(meta) => Ok(text_value(&stat_json_with_id(
                            &meta,
                            windows_path_id(&path, follow),
                        ))),
                        Err(error) => Err(throw(
                            scope,
                            &describe_path(&error, if follow { "stat" } else { "lstat" }, &path),
                        )),
                    }
                },
            )
            .map_err(|error| format!("__fs_stat_sync: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__fs_fstat_sync",
                1,
                move |scope: &mut Scope<'_>, fd: f64| -> Result<Value, RuntimeError> {
                    if let Some(meta) = crate::vfs::fstat(fd as i32) {
                        return match meta {
                            Ok(meta) => Ok(text_value(&vfs_stat_json(&meta))),
                            Err(error) => Err(throw(scope, &describe(&error))),
                        };
                    }
                    match with_fd(fd as i32, |file| {
                        Ok((file.metadata()?, windows_file_id(file)))
                    }) {
                        Ok((meta, id)) => Ok(text_value(&stat_json_with_id(&meta, id))),
                        Err(error) => Err(throw(scope, &describe(&error))),
                    }
                },
            )
            .map_err(|error| format!("__fs_fstat_sync: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__fs_realpath_sync",
                1,
                move |scope: &mut Scope<'_>, path: String| -> Result<Value, RuntimeError> {
                    match crate::paths::canonicalize(&path) {
                        Ok(real) => Ok(text_value(&real.to_string_lossy())),
                        Err(error) => Err(throw(scope, &describe_path(&error, "realpath", &path))),
                    }
                },
            )
            .map_err(|error| format!("__fs_realpath_sync: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__fs_open_sync",
                3,
                move |scope: &mut Scope<'_>,
                      path: String,
                      flags: String,
                      mode: f64|
                      -> Result<Value, RuntimeError> {
                    let bits = match flag_bits(&flags) {
                        Ok(bits) => bits,
                        Err(error) => {
                            return Err(throw(scope, &describe_path(&error, "open", &path)));
                        }
                    };
                    if let Some(opened) = crate::vfs::open(&path, !is_read_only(bits)) {
                        return match opened {
                            Ok(fd) => Ok(text_value(&fd.to_string())),
                            Err(error) => Err(throw(scope, &describe_path(&error, "open", &path))),
                        };
                    }
                    match open_fd(&path, bits, mode as u32) {
                        Ok(fd) => Ok(text_value(&fd.to_string())),
                        Err(error) => Err(throw(scope, &describe_path(&error, "open", &path))),
                    }
                },
            )
            .map_err(|error| format!("__fs_open_sync: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__fs_fsync_sync",
                2,
                move |scope: &mut Scope<'_>,
                      fd: f64,
                      data_only: f64|
                      -> Result<Value, RuntimeError> {
                    if crate::vfs::fstat(fd as i32).is_some() {
                        return Ok(Value::Undefined);
                    }
                    match sync_fd(fd as i32, data_only != 0.0) {
                        Ok(()) => Ok(Value::Undefined),
                        Err(error) => Err(throw(scope, &describe(&error))),
                    }
                },
            )
            .map_err(|error| format!("__fs_fsync_sync: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__fs_ftruncate_sync",
                2,
                move |scope: &mut Scope<'_>, fd: f64, length: f64| -> Result<Value, RuntimeError> {
                    if let Some(error) = crate::vfs::deny_fd(fd as i32) {
                        return Err(throw(scope, &describe(&error)));
                    }
                    match truncate_fd(fd as i32, length as u64) {
                        Ok(()) => Ok(Value::Undefined),
                        Err(error) => Err(throw(scope, &describe(&error))),
                    }
                },
            )
            .map_err(|error| format!("__fs_ftruncate_sync: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__fs_close_sync",
                1,
                move |scope: &mut Scope<'_>, fd: f64| -> Result<Value, RuntimeError> {
                    if let Some(closed) = crate::vfs::close(fd as i32) {
                        return closed
                            .map(|()| Value::Undefined)
                            .map_err(|error| throw(scope, &describe(&error)));
                    }
                    match close_fd(fd as i32) {
                        Ok(()) => Ok(Value::Undefined),
                        Err(error) => Err(throw(scope, &describe(&error))),
                    }
                },
            )
            .map_err(|error| format!("__fs_close_sync: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__fs_read_sync",
                3,
                move |scope: &mut Scope<'_>,
                      fd: f64,
                      length: f64,
                      position: f64|
                      -> Result<Value, RuntimeError> {
                    if let Some(read) = crate::vfs::read_fd(fd as i32, length as usize, position) {
                        return match read {
                            Ok(bytes) => bytes::give(scope, &bytes),
                            Err(error) => Err(throw(scope, &describe(&error))),
                        };
                    }
                    match read_fd(fd as i32, length as usize, position) {
                        Ok(bytes) => bytes::give(scope, &bytes),
                        Err(error) => Err(throw(scope, &describe(&error))),
                    }
                },
            )
            .map_err(|error| format!("__fs_read_sync: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__fs_write_fd_sync",
                3,
                move |scope: &mut Scope<'_>,
                      fd: f64,
                      data: Value,
                      position: f64|
                      -> Result<Value, RuntimeError> {
                    let bytes = bytes::take(scope, &data)?;
                    if let Some(error) = crate::vfs::deny_fd(fd as i32) {
                        return Err(throw(scope, &describe(&error)));
                    }
                    match write_fd(fd as i32, &bytes, position) {
                        Ok(count) => Ok(text_value(&count.to_string())),
                        Err(error) => Err(throw(scope, &describe(&error))),
                    }
                },
            )
            .map_err(|error| format!("__fs_write_fd_sync: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__fs_read_file_sync",
                1,
                move |scope: &mut Scope<'_>, path: String| -> Result<Value, RuntimeError> {
                    match crate::vfs::fs_read_to_string(&path) {
                        Ok(text) => Ok(text_value(&text)),
                        Err(error) => Err(throw(scope, &describe_path(&error, "open", &path))),
                    }
                },
            )
            .map_err(|error| format!("__fs_read_file_sync: {error}"))?;
    }

    {
        // The same read as a byte array. A text read is a convenience on top of this one: a file
        // that is not UTF-8 has no other way through, and a compressed or executable file is
        // exactly that.
        driver
            .context()
            .define_function(
                &global,
                "__fs_read_bytes_sync",
                1,
                move |scope: &mut Scope<'_>, path: String| -> Result<Value, RuntimeError> {
                    match crate::vfs::fs_read(&path) {
                        Ok(bytes) => bytes::give(scope, &bytes),
                        Err(error) => Err(throw(scope, &describe_path(&error, "open", &path))),
                    }
                },
            )
            .map_err(|error| format!("__fs_read_bytes_sync: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__fs_mkdir_sync",
                3,
                move |scope: &mut Scope<'_>,
                      path: String,
                      recursive: bool,
                      mode: f64|
                      -> Result<Value, RuntimeError> {
                    match mkdir_checked(&path, recursive, mode) {
                        Ok(()) => Ok(Value::Undefined),
                        Err(error) => Err(throw(scope, &describe_path(&error, "mkdir", &path))),
                    }
                },
            )
            .map_err(|error| format!("__fs_mkdir_sync: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__fs_write_file_sync",
                3,
                move |scope: &mut Scope<'_>,
                      path: String,
                      data: Value,
                      append: bool|
                      -> Result<Value, RuntimeError> {
                    let bytes = bytes::take(scope, &data)?;
                    if let Some(error) = crate::vfs::deny_write(&path) {
                        return Err(throw(scope, &describe_path(&error, "open", &path)));
                    }
                    let outcome = if append {
                        std::fs::OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open(&path)
                            .and_then(|mut file| file.write_all(&bytes))
                    } else {
                        std::fs::write(&path, &bytes)
                    };
                    match outcome {
                        Ok(()) => Ok(Value::Undefined),
                        Err(error) => Err(throw(scope, &describe_path(&error, "open", &path))),
                    }
                },
            )
            .map_err(|error| format!("__fs_write_file_sync: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__fs_chmod_sync",
                2,
                move |scope: &mut Scope<'_>,
                      path: String,
                      mode: String|
                      -> Result<Value, RuntimeError> {
                    let bits =
                        u32::from_str_radix(&mode, 8).map_err(|_| throw(scope, "invalid mode"))?;
                    if let Some(error) = crate::vfs::deny_write(&path) {
                        return Err(throw(scope, &describe_path(&error, "chmod", &path)));
                    }
                    #[cfg(unix)]
                    let outcome = {
                        use std::os::unix::fs::PermissionsExt;
                        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(bits))
                    };
                    // Windows has only a read-only attribute, toggled via owner write bit (0o200).
                    #[cfg(not(unix))]
                    let outcome = std::fs::metadata(&path).and_then(|meta| {
                        let mut perms = meta.permissions();
                        perms.set_readonly((bits & 0o200) == 0);
                        std::fs::set_permissions(&path, perms)
                    });
                    match outcome {
                        Ok(()) => Ok(Value::Undefined),
                        Err(error) => Err(throw(scope, &describe_path(&error, "chmod", &path))),
                    }
                },
            )
            .map_err(|error| format!("__fs_chmod_sync: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__fs_rm_sync",
                2,
                move |scope: &mut Scope<'_>,
                      path: String,
                      flags: String|
                      -> Result<Value, RuntimeError> {
                    if let Some(error) = crate::vfs::deny_write(&path) {
                        return Err(throw(scope, &describe_path(&error, "rm", &path)));
                    }
                    let outcome: std::io::Result<Value> = (|| {
                        let meta = std::fs::symlink_metadata(&path);
                        match meta {
                            Ok(m) if m.is_dir() => {
                                if flags.contains('r') {
                                    std::fs::remove_dir_all(&path)?
                                } else {
                                    std::fs::remove_dir(&path)?
                                }
                            }
                            Ok(_) => std::fs::remove_file(&path)?,
                            Err(e)
                                if e.kind() == std::io::ErrorKind::NotFound
                                    && flags.contains('f') => {}
                            Err(e) => return Err(e),
                        }
                        Ok(Value::Undefined)
                    })();
                    match outcome {
                        Ok(value) => Ok(value),
                        Err(error) => Err(throw(scope, &describe_path(&error, "rm", &path))),
                    }
                },
            )
            .map_err(|error| format!("__fs_rm_sync: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__fs_rename_sync",
                2,
                move |scope: &mut Scope<'_>,
                      from: String,
                      to: String|
                      -> Result<Value, RuntimeError> {
                    if let Some(error) =
                        crate::vfs::deny_write(&from).or_else(|| crate::vfs::deny_write(&to))
                    {
                        return Err(throw(scope, &describe_path(&error, "rename", &from)));
                    }
                    let outcome: std::io::Result<Value> = (|| {
                        std::fs::rename(&from, &to)?;
                        Ok(Value::Undefined)
                    })();
                    match outcome {
                        Ok(value) => Ok(value),
                        Err(error) => Err(throw(scope, &describe_path(&error, "rename", &from))),
                    }
                },
            )
            .map_err(|error| format!("__fs_rename_sync: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__fs_link_sync",
                2,
                move |scope: &mut Scope<'_>,
                      from: String,
                      to: String|
                      -> Result<Value, RuntimeError> {
                    if let Some(error) = crate::vfs::deny_write(&to) {
                        return Err(throw(scope, &describe_path(&error, "link", &to)));
                    }
                    let outcome: std::io::Result<Value> = (|| {
                        std::fs::hard_link(&from, &to)?;
                        Ok(Value::Undefined)
                    })();
                    match outcome {
                        Ok(value) => Ok(value),
                        Err(error) => Err(throw(scope, &describe_path(&error, "link", &from))),
                    }
                },
            )
            .map_err(|error| format!("__fs_link_sync: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__fs_symlink_sync",
                2,
                move |scope: &mut Scope<'_>,
                      target: String,
                      path: String|
                      -> Result<Value, RuntimeError> {
                    if let Some(error) = crate::vfs::deny_write(&path) {
                        return Err(throw(scope, &describe_path(&error, "symlink", &path)));
                    }
                    #[cfg(unix)]
                    let outcome = std::os::unix::fs::symlink(&target, &path);
                    #[cfg(windows)]
                    let outcome = if std::path::Path::new(&target).is_dir() {
                        std::os::windows::fs::symlink_dir(&target, &path)
                    } else {
                        std::os::windows::fs::symlink_file(&target, &path)
                    };
                    match outcome {
                        Ok(()) => Ok(Value::Undefined),
                        Err(error) => Err(throw(scope, &describe_path(&error, "symlink", &path))),
                    }
                },
            )
            .map_err(|error| format!("__fs_symlink_sync: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__fs_readlink_sync",
                1,
                move |scope: &mut Scope<'_>, path: String| -> Result<Value, RuntimeError> {
                    if let Some(meta) = crate::vfs::metadata(&path) {
                        // Nothing under the root is a link.
                        let error = meta.err().unwrap_or_else(|| {
                            std::io::Error::from(std::io::ErrorKind::InvalidInput)
                        });
                        return Err(throw(scope, &describe_path(&error, "readlink", &path)));
                    }
                    match std::fs::read_link(&path) {
                        Ok(target) => Ok(text_value(&target.to_string_lossy())),
                        Err(error) => Err(throw(scope, &describe_path(&error, "readlink", &path))),
                    }
                },
            )
            .map_err(|error| format!("__fs_readlink_sync: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__fs_constants",
                0,
                |_: &mut Scope<'_>| -> Result<Value, RuntimeError> {
                    Ok(text_value(&constants_json()))
                },
            )
            .map_err(|error| format!("__fs_constants: {error}"))?;
    }

    driver
        .eval(PRELUDE)
        .map_err(|error| format!("fs prelude: {error}"))?;
    let module = driver
        .eval("globalThis.__fs_module")
        .map_err(|error| format!("fs module: {error}"))?;
    let promises = driver
        .eval("globalThis.__fs_promises")
        .map_err(|error| format!("fs.promises: {error}"))?;
    let mut names = vec!["promises", "default"];
    names.extend([
        "readFile",
        "writeFile",
        "appendFile",
        "mkdir",
        "rm",
        "unlink",
        "rmdir",
        "rename",
        "copyFile",
        "realpath",
        "readdir",
        "stat",
        "exists",
        "mkdtemp",
        "chmod",
        "access",
        "lstat",
        "open",
        "constants",
    ]);
    let mut promise_names = names[2..].to_vec();
    // The synchronous family, which node's `fs` has next to the callback and promise ones.
    names.extend([
        "readdirSync",
        "statSync",
        "existsSync",
        "mkdirSync",
        "writeFileSync",
        "appendFileSync",
        "readFileSync",
        "chmodSync",
        "openSync",
        "writeSync",
        "symlinkSync",
        "readlinkSync",
        "closeSync",
        "readSync",
        "fstatSync",
        "lstatSync",
        "mkdtempSync",
        "accessSync",
        "unlinkSync",
        "rmdirSync",
        "copyFileSync",
        "truncateSync",
        "utimesSync",
        "realpathSync",
        "renameSync",
        "rmSync",
        "linkSync",
        "constants",
        "Stats",
        "Dirent",
        "createWriteStream",
        "createReadStream",
        // watch is a polling watcher; promises gained link, cp and opendir.
        "watch",
    ]);
    names.extend(["readlink", "symlink", "link", "cp", "opendir", "Dir"]);
    // The promise names were taken before that line, so the ones promises shares have to be added
    // again here: readlink, symlink, link, cp and opendir live on both objects.
    promise_names.extend(["readlink", "symlink", "link", "cp", "opendir"]);
    let exports = super::collect(driver, &module, &names)?;
    super::define_with_alias(driver, "fs", exports)?;
    let mut promise_exports = super::collect(driver, &promises, &promise_names)?;
    promise_exports.push(("default".to_string(), promises.clone()));
    super::define_with_alias(driver, "fs/promises", promise_exports)
}

/// Create a promise, park the settlement, throw the work out, and return this promise.
fn start<F>(scope: &mut Scope<'_>, pending: &Pending, job: F) -> Result<Value, RuntimeError>
where
    F: Future<Output = Reply> + Send + 'static,
{
    let capability = scope.new_promise()?;
    let promise = capability.promise.clone();
    let parked = park(pending, capability);
    crate::host::io_runtime().spawn(async move { parked.finish(job.await) });
    Ok(Value::Object(promise))
}

fn park(pending: &Pending, capability: PromiseCapability) -> Job {
    pending.park(Box::new(move |context: &mut Context, reply: Reply| {
        settle(context, capability, reply);
    }))
}

fn settle(context: &mut Context, capability: PromiseCapability, reply: Reply) {
    match reply {
        Ok(payload) => {
            let value = match payload {
                Payload::Bytes(bytes) => bytes::give(context, &bytes).unwrap_or(Value::Undefined),
                Payload::Text(text) => match JsString::try_from_utf8(&text) {
                    Ok(text) => Value::String(text),
                    Err(_) => Value::Undefined,
                },
            };
            let _ = capability.resolve(context, value);
        }
        Err(message) => {
            let (code, _) = split_code(&message);
            let value = match context.new_native_error(NativeErrorKind::Internal, &message) {
                Ok(Value::Object(object)) => label(context, object, code),
                Ok(other) => other,
                Err(_) => Value::Undefined,
            };
            let _ = capability.reject(context, value);
        }
    }
}

/// Add name and code to the error object, sticking as close as possible to Node's fs errors.
fn label(context: &mut Context, error: ObjectRef, code: &str) -> Value {
    use tachyon::engine::api::core::{JsString, PropertyKey};
    /// Attach a field to the error object; if the name or value can't be converted to a JS string, skip it.
    fn put(context: &mut Context, object: &ObjectRef, key: &str, value: Value) {
        if let Ok(name) = JsString::try_from_utf8(key) {
            let _ = context.set_property(object, &PropertyKey::from_js_string(name), value);
        }
    }
    put(
        context,
        &error,
        "name",
        Value::String(JsString::from_static("Error")),
    );
    if let Ok(code) = JsString::try_from_utf8(code) {
        put(context, &error, "code", Value::String(code));
    }
    Value::Object(error)
}

fn split_code(message: &str) -> (&str, String) {
    match message.split_once(": ") {
        Some((code, text)) if code.len() <= 16 && code.chars().all(|c| c.is_ascii_uppercase()) => {
            (code, text.to_string())
        }
        _ => ("EIO", message.to_string()),
    }
}

/// A host function's answer as a JS string: a report, or the JSON the prelude reads.
fn text_value(value: &str) -> Value {
    match JsString::try_from_utf8(value) {
        Ok(value) => Value::String(value),
        Err(_) => Value::Undefined,
    }
}

// Node's constants are the access(2) bits: 4 read, 2 write, 1 execute, 0 exists.
// Asking the kernel is the only answer that accounts for ownership, groups and root, so on unix
// this uses access(2); elsewhere it checks metadata and maps W_OK onto readonly().
fn access_check(path: &str, mode: u32) -> Result<(), String> {
    if let Some(meta) = crate::vfs::metadata(path) {
        return match meta {
            Err(error) => Err(describe_path(&error, "access", path)),
            Ok(_) if mode & 2 != 0 => Err(describe_path(&crate::vfs::read_only(), "access", path)),
            Ok(meta) if mode & 1 != 0 && !meta.exec => {
                Err(format!("EACCES: permission denied, access '{path}'"))
            }
            Ok(_) => Ok(()),
        };
    }
    #[cfg(all(unix, feature = "libc"))]
    {
        let probe = std::ffi::CString::new(path)
            .map_err(|_| format!("EINVAL: path contains a NUL byte, access '{path}'"))?;
        if unsafe { libc::access(probe.as_ptr(), mode as libc::c_int) } == 0 {
            Ok(())
        } else {
            let error = std::io::Error::last_os_error();
            Err(describe_path(&error, "access", path))
        }
    }
    #[cfg(not(all(unix, feature = "libc")))]
    {
        match std::fs::metadata(path) {
            Ok(meta) => {
                if (mode & 2) != 0 && meta.permissions().readonly() {
                    Err(format!("EACCES: permission denied, access '{path}'"))
                } else {
                    Ok(())
                }
            }
            Err(error) => Err(describe_path(&error, "access", path)),
        }
    }
}

fn describe_parts(error: &std::io::Error) -> (&'static str, String) {
    match error.kind() {
        std::io::ErrorKind::NotFound => ("ENOENT", format!("no such file or directory, {error}")),
        std::io::ErrorKind::PermissionDenied => ("EACCES", format!("permission denied, {error}")),
        std::io::ErrorKind::AlreadyExists => ("EEXIST", format!("file already exists, {error}")),
        std::io::ErrorKind::InvalidInput => ("EINVAL", format!("invalid argument, {error}")),
        std::io::ErrorKind::UnexpectedEof => ("EOF", format!("unexpected end of file, {error}")),
        std::io::ErrorKind::DirectoryNotEmpty => {
            ("ENOTEMPTY", format!("directory not empty, {error}"))
        }
        std::io::ErrorKind::IsADirectory => (
            "EISDIR",
            format!("illegal operation on a directory, {error}"),
        ),
        std::io::ErrorKind::NotADirectory => ("ENOTDIR", format!("not a directory, {error}")),
        std::io::ErrorKind::ReadOnlyFilesystem => {
            ("EROFS", format!("read-only file system, {error}"))
        }
        _ => {
            let code = os_error_code(error.raw_os_error());
            (code, error.to_string())
        }
    }
}

fn describe(error: &std::io::Error) -> String {
    let (code, detail) = describe_parts(error);
    format!("{code}: {detail}")
}

fn describe_path(error: &std::io::Error, op: &str, path: &str) -> String {
    let (code, detail) = describe_parts(error);
    format!("{code}: {detail}, {op} '{path}'")
}

fn os_error_code(raw: Option<i32>) -> &'static str {
    let Some(errno) = raw else {
        return "EIO";
    };
    #[cfg(all(unix, feature = "libc"))]
    {
        match errno {
            libc::ENOENT => "ENOENT",
            libc::EEXIST => "EEXIST",
            libc::EACCES => "EACCES",
            libc::EPERM => "EPERM",
            libc::ENOTEMPTY => "ENOTEMPTY",
            libc::EISDIR => "EISDIR",
            libc::ENOTDIR => "ENOTDIR",
            libc::EINVAL => "EINVAL",
            libc::EBUSY => "EBUSY",
            libc::EXDEV => "EXDEV",
            libc::ELOOP => "ELOOP",
            libc::ENAMETOOLONG => "ENAMETOOLONG",
            libc::ENOSPC => "ENOSPC",
            libc::EROFS => "EROFS",
            libc::EMFILE => "EMFILE",
            _ => "EIO",
        }
    }
    #[cfg(windows)]
    {
        match errno {
            2 | 3 => "ENOENT",
            5 => "EACCES",
            17 => "EXDEV",
            32 | 33 => "EBUSY",
            80 | 183 => "EEXIST",
            112 => "ENOSPC",
            145 => "ENOTEMPTY",
            161 => "EINVAL",
            206 => "ENAMETOOLONG",
            267 => "ENOTDIR",
            _ => "EIO",
        }
    }
    #[cfg(not(any(all(unix, feature = "libc"), windows)))]
    {
        let _ = errno;
        "EIO"
    }
}

/// mkdir, which under the embedded root is a write -- unless it is `recursive` and the directory is
/// there already, which node answers with nothing.
fn mkdir_checked(path: &str, recursive: bool, mode: f64) -> std::io::Result<()> {
    if let Some(meta) = crate::vfs::metadata(path) {
        return match meta {
            Ok(meta) if meta.is_dir && recursive => Ok(()),
            Ok(_) => Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists)),
            Err(_) => Err(crate::vfs::read_only()),
        };
    }
    mkdir_with_mode(path, recursive, mode)
}

/// A directory of the embedded file system as the JSON the prelude reads.
fn vfs_dirents(entries: &[(String, bool)]) -> String {
    let items: Vec<String> = entries
        .iter()
        .map(|(name, dir)| format!("{{\"name\":{},\"dir\":{dir},\"link\":false}}", quote(name)))
        .collect();
    format!("[{}]", items.join(","))
}

/// Stats for a path of the embedded file system: read-only, owned by nobody in particular, as old
/// as the epoch.
fn vfs_stat_json(meta: &crate::vfs::Meta) -> String {
    let mode = if meta.is_dir {
        0o040555
    } else if meta.exec {
        0o100555
    } else {
        0o100444
    };
    let blocks = meta.size.div_ceil(512);
    format!(
        "{{\"dev\":0,\"ino\":0,\"mode\":{mode},\"nlink\":1,\"uid\":0,\"gid\":0,\"rdev\":0,\"size\":{},\"blksize\":4096,\"blocks\":{blocks},\"atimeMs\":0,\"mtimeMs\":0,\"ctimeMs\":0,\"birthtimeMs\":0}}",
        meta.size
    )
}

/// Whether open(2) bits ask only to read.
fn is_read_only(bits: i32) -> bool {
    #[cfg(all(unix, feature = "libc"))]
    {
        bits & (libc::O_WRONLY | libc::O_RDWR | libc::O_CREAT | libc::O_TRUNC | libc::O_APPEND) == 0
    }
    #[cfg(not(all(unix, feature = "libc")))]
    {
        use descriptors::*;
        bits & (O_WRONLY | O_RDWR | O_CREAT | O_TRUNC | O_APPEND) == 0
    }
}

fn mkdir_with_mode(path: &str, recursive: bool, mode: f64) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(recursive);
    #[cfg(unix)]
    if mode.is_finite() && mode >= 0.0 {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(mode as u32);
    }
    #[cfg(not(unix))]
    let _ = mode;
    builder.create(path)
}

#[cfg(windows)]
fn windows_file_id(file: &std::fs::File) -> Option<(u64, u64, u64)> {
    use std::os::windows::io::AsRawHandle;
    #[repr(C)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    #[repr(C)]
    struct ByHandleFileInformation {
        file_attributes: u32,
        creation_time: FileTime,
        last_access_time: FileTime,
        last_write_time: FileTime,
        volume_serial_number: u32,
        file_size_high: u32,
        file_size_low: u32,
        number_of_links: u32,
        file_index_high: u32,
        file_index_low: u32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandle(
            handle: *mut std::ffi::c_void,
            info: *mut ByHandleFileInformation,
        ) -> i32;
    }
    let mut info = std::mem::MaybeUninit::<ByHandleFileInformation>::zeroed();
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) };
    if ok == 0 {
        return None;
    }
    let info = unsafe { info.assume_init() };
    let ino = (u64::from(info.file_index_high) << 32) | u64::from(info.file_index_low);
    Some((
        u64::from(info.volume_serial_number),
        ino,
        u64::from(info.number_of_links),
    ))
}

#[cfg(windows)]
fn windows_path_id(path: &str, follow: bool) -> Option<(u64, u64, u64)> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    let flags = FILE_FLAG_BACKUP_SEMANTICS
        | if follow {
            0
        } else {
            FILE_FLAG_OPEN_REPARSE_POINT
        };
    let file = std::fs::OpenOptions::new()
        .access_mode(0)
        .custom_flags(flags)
        .open(path)
        .ok()?;
    windows_file_id(&file)
}

#[cfg(not(windows))]
fn windows_file_id(_file: &std::fs::File) -> Option<(u64, u64, u64)> {
    None
}

#[cfg(not(windows))]
fn windows_path_id(_path: &str, _follow: bool) -> Option<(u64, u64, u64)> {
    None
}

/// Everything Node's Stats carries, as the JSON the prelude turns into a Stats object.
fn stat_json_with_id(meta: &std::fs::Metadata, id: Option<(u64, u64, u64)>) -> String {
    let ms = |time: std::io::Result<std::time::SystemTime>| -> f64 {
        time.ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|since| since.as_secs_f64() * 1000.0)
            .unwrap_or(0.0)
    };
    #[cfg(unix)]
    let (dev, ino, mode, nlink, uid, gid, rdev, blksize, blocks, atime, ctime) = {
        let _ = id;
        use std::os::unix::fs::MetadataExt;
        (
            meta.dev(),
            meta.ino(),
            meta.mode(),
            meta.nlink(),
            meta.uid(),
            meta.gid(),
            meta.rdev(),
            meta.blksize(),
            meta.blocks(),
            meta.atime() as f64 * 1000.0 + (meta.atime_nsec() as f64) / 1e6,
            meta.ctime() as f64 * 1000.0 + (meta.ctime_nsec() as f64) / 1e6,
        )
    };
    #[cfg(not(unix))]
    let (dev, ino, mode, nlink, uid, gid, rdev, blksize, blocks, atime, ctime) = {
        let (dev, ino, nlink) = id.unwrap_or((0, 0, 1));
        (
            dev,
            ino,
            // What lstat sees: a link is a link, which is what isSymbolicLink() reads.
            if meta.file_type().is_symlink() {
                0o120000u32
            } else if meta.is_dir() {
                0o040000u32
            } else {
                0o100000u32
            },
            nlink,
            0u32,
            0u32,
            0u64,
            4096u64,
            0u64,
            ms(meta.accessed()),
            ms(meta.modified()),
        )
    };
    format!(
        "{{\"dev\":{dev},\"ino\":{ino},\"mode\":{mode},\"nlink\":{nlink},\"uid\":{uid},\"gid\":{gid},\"rdev\":{rdev},\"size\":{},\"blksize\":{blksize},\"blocks\":{blocks},\"atimeMs\":{atime},\"mtimeMs\":{},\"ctimeMs\":{ctime},\"birthtimeMs\":{}}}",
        meta.len(),
        ms(meta.modified()),
        ms(meta.created()),
    )
}

#[cfg(all(unix, feature = "libc"))]
fn last_error() -> std::io::Error {
    std::io::Error::last_os_error()
}

#[cfg(all(unix, feature = "libc"))]
fn open_fd(path: &str, flags: i32, mode: u32) -> std::io::Result<i32> {
    let c_path = std::ffi::CString::new(path)
        .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
    let fd = unsafe {
        libc::open(
            c_path.as_ptr(),
            flags | libc::O_CLOEXEC,
            mode as libc::c_uint,
        )
    };
    if fd < 0 { Err(last_error()) } else { Ok(fd) }
}

#[cfg(all(unix, feature = "libc"))]
fn close_fd(fd: i32) -> std::io::Result<()> {
    if unsafe { libc::close(fd) } < 0 {
        Err(last_error())
    } else {
        Ok(())
    }
}

#[cfg(all(unix, feature = "libc"))]
fn sync_fd(fd: i32, data_only: bool) -> std::io::Result<()> {
    let result = if data_only {
        datasync(fd)
    } else {
        unsafe { libc::fsync(fd) }
    };
    if result < 0 {
        Err(last_error())
    } else {
        Ok(())
    }
}

#[cfg(all(unix, feature = "libc", not(target_vendor = "apple")))]
fn datasync(fd: i32) -> i32 {
    unsafe { libc::fdatasync(fd) }
}

/// Apple has no fdatasync. F_FULLFSYNC is what std's `sync_data` and libuv use there; a filesystem
/// that does not support it gets a plain fsync, as libuv does.
#[cfg(all(target_vendor = "apple", feature = "libc"))]
fn datasync(fd: i32) -> i32 {
    unsafe {
        if libc::fcntl(fd, libc::F_FULLFSYNC) == 0 {
            0
        } else {
            libc::fsync(fd)
        }
    }
}

#[cfg(all(unix, feature = "libc"))]
fn truncate_fd(fd: i32, length: u64) -> std::io::Result<()> {
    if unsafe { libc::ftruncate(fd, length as libc::off_t) } < 0 {
        Err(last_error())
    } else {
        Ok(())
    }
}

#[cfg(all(unix, feature = "libc"))]
fn with_fd<T>(
    fd: i32,
    job: impl FnOnce(&std::fs::File) -> std::io::Result<T>,
) -> std::io::Result<T> {
    use std::os::unix::io::FromRawFd;
    let file = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(fd) });
    job(&file)
}

#[cfg(all(unix, feature = "libc"))]
fn read_fd(fd: i32, length: usize, position: f64) -> std::io::Result<Vec<u8>> {
    let mut buffer = vec![0u8; length];
    let count = unsafe {
        if position >= 0.0 {
            libc::pread(
                fd,
                buffer.as_mut_ptr() as *mut libc::c_void,
                length,
                position as libc::off_t,
            )
        } else {
            libc::read(fd, buffer.as_mut_ptr() as *mut libc::c_void, length)
        }
    };
    if count < 0 {
        return Err(last_error());
    }
    buffer.truncate(count as usize);
    Ok(buffer)
}

#[cfg(all(unix, feature = "libc"))]
fn write_fd(fd: i32, data: &[u8], position: f64) -> std::io::Result<usize> {
    let count = unsafe {
        if position >= 0.0 {
            libc::pwrite(
                fd,
                data.as_ptr() as *const libc::c_void,
                data.len(),
                position as libc::off_t,
            )
        } else {
            libc::write(fd, data.as_ptr() as *const libc::c_void, data.len())
        }
    };
    if count < 0 {
        Err(last_error())
    } else {
        Ok(count as usize)
    }
}

/// Windows has no small-integer descriptors to hand JS, so this process keeps its own table: an
/// open file under a number from 3 up, as libuv numbers them there. 0, 1 and 2 are the standard
/// streams.
#[cfg(not(all(unix, feature = "libc")))]
mod descriptors {
    use std::collections::HashMap;
    use std::fs::File;
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::sync::{Arc, Mutex, OnceLock};

    // Node's own values on windows (fs.constants there).
    pub const O_RDONLY: i32 = 0;
    pub const O_WRONLY: i32 = 1;
    pub const O_RDWR: i32 = 2;
    pub const O_APPEND: i32 = 8;
    pub const O_CREAT: i32 = 256;
    pub const O_TRUNC: i32 = 512;
    pub const O_EXCL: i32 = 1024;

    struct Table {
        next: i32,
        open: HashMap<i32, Arc<File>>,
    }

    fn table() -> &'static Mutex<Table> {
        static TABLE: OnceLock<Mutex<Table>> = OnceLock::new();
        TABLE.get_or_init(|| {
            Mutex::new(Table {
                next: 3,
                open: HashMap::new(),
            })
        })
    }

    fn bad() -> std::io::Error {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "bad file descriptor")
    }

    fn file(fd: i32) -> std::io::Result<Arc<File>> {
        let table = table().lock().map_err(|_| bad())?;
        table.open.get(&fd).cloned().ok_or_else(bad)
    }

    pub fn open(path: &str, flags: i32, _mode: u32) -> std::io::Result<i32> {
        let mut options = std::fs::OpenOptions::new();
        match flags & 3 {
            O_WRONLY => options.write(true),
            O_RDWR => options.read(true).write(true),
            _ => options.read(true),
        };
        if flags & O_APPEND != 0 {
            options.append(true);
        }
        if flags & O_TRUNC != 0 {
            options.truncate(true);
        }
        if flags & O_CREAT != 0 {
            if flags & O_EXCL != 0 {
                options.create_new(true);
            } else {
                options.create(true);
            }
        }
        #[cfg(windows)]
        if (flags & 3) == O_RDONLY && (flags & (O_CREAT | O_TRUNC | O_APPEND)) == 0 {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
            options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
        }
        let opened = options.open(path)?;
        let mut table = table().lock().map_err(|_| bad())?;
        let fd = table.next;
        table.next += 1;
        table.open.insert(fd, Arc::new(opened));
        Ok(fd)
    }

    pub fn close(fd: i32) -> std::io::Result<()> {
        let mut table = table().lock().map_err(|_| bad())?;
        table.open.remove(&fd).map(|_| ()).ok_or_else(bad)
    }

    pub fn with<T>(fd: i32, job: impl FnOnce(&File) -> std::io::Result<T>) -> std::io::Result<T> {
        job(&*file(fd)?)
    }

    /// At `position` when it is one, leaving the file's own offset where it was (as libuv does);
    /// at that offset, moving it, when it is not.
    pub fn read(fd: i32, length: usize, position: f64) -> std::io::Result<Vec<u8>> {
        let mut buffer = vec![0u8; length];
        if fd == 0 {
            let count = std::io::stdin().read(&mut buffer)?;
            buffer.truncate(count);
            return Ok(buffer);
        }
        let file = file(fd)?;
        let mut handle = &*file;
        let count = if position >= 0.0 {
            let was = handle.stream_position()?;
            handle.seek(SeekFrom::Start(position as u64))?;
            let count = handle.read(&mut buffer);
            handle.seek(SeekFrom::Start(was))?;
            count?
        } else {
            handle.read(&mut buffer)?
        };
        buffer.truncate(count);
        Ok(buffer)
    }

    pub fn write(fd: i32, data: &[u8], position: f64) -> std::io::Result<usize> {
        match fd {
            1 => {
                let mut out = std::io::stdout().lock();
                out.write_all(data)?;
                out.flush()?;
                return Ok(data.len());
            }
            2 => {
                let mut out = std::io::stderr().lock();
                out.write_all(data)?;
                out.flush()?;
                return Ok(data.len());
            }
            _ => {}
        }
        let file = file(fd)?;
        let mut handle = &*file;
        if position >= 0.0 {
            let was = handle.stream_position()?;
            handle.seek(SeekFrom::Start(position as u64))?;
            let written = handle.write(data);
            handle.seek(SeekFrom::Start(was))?;
            written
        } else {
            handle.write(data)
        }
    }

    pub fn sync(fd: i32, data_only: bool) -> std::io::Result<()> {
        let file = file(fd)?;
        if data_only {
            file.sync_data()
        } else {
            file.sync_all()
        }
    }

    pub fn truncate(fd: i32, length: u64) -> std::io::Result<()> {
        file(fd)?.set_len(length)
    }
}

#[cfg(not(all(unix, feature = "libc")))]
fn open_fd(path: &str, flags: i32, mode: u32) -> std::io::Result<i32> {
    descriptors::open(path, flags, mode)
}
#[cfg(not(all(unix, feature = "libc")))]
fn close_fd(fd: i32) -> std::io::Result<()> {
    descriptors::close(fd)
}
#[cfg(not(all(unix, feature = "libc")))]
fn with_fd<T>(
    fd: i32,
    job: impl FnOnce(&std::fs::File) -> std::io::Result<T>,
) -> std::io::Result<T> {
    descriptors::with(fd, job)
}
#[cfg(not(all(unix, feature = "libc")))]
fn read_fd(fd: i32, length: usize, position: f64) -> std::io::Result<Vec<u8>> {
    descriptors::read(fd, length, position)
}
#[cfg(not(all(unix, feature = "libc")))]
fn write_fd(fd: i32, data: &[u8], position: f64) -> std::io::Result<usize> {
    descriptors::write(fd, data, position)
}
#[cfg(not(all(unix, feature = "libc")))]
fn sync_fd(fd: i32, data_only: bool) -> std::io::Result<()> {
    descriptors::sync(fd, data_only)
}
#[cfg(not(all(unix, feature = "libc")))]
fn truncate_fd(fd: i32, length: u64) -> std::io::Result<()> {
    descriptors::truncate(fd, length)
}

/// Node's flag strings ('r', 'w+', 'ax', ...) or a number, as the platform's open(2) bits.
#[cfg(all(unix, feature = "libc"))]
fn flag_bits(flags: &str) -> std::io::Result<i32> {
    if let Ok(number) = flags.parse::<i32>() {
        return Ok(number);
    }
    let bits = match flags {
        "r" | "rs" | "sr" => libc::O_RDONLY,
        "r+" | "rs+" | "sr+" => libc::O_RDWR,
        "w" => libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC,
        "wx" | "xw" => libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC | libc::O_EXCL,
        "w+" => libc::O_RDWR | libc::O_CREAT | libc::O_TRUNC,
        "wx+" | "xw+" => libc::O_RDWR | libc::O_CREAT | libc::O_TRUNC | libc::O_EXCL,
        "a" | "as" | "sa" => libc::O_WRONLY | libc::O_CREAT | libc::O_APPEND,
        "ax" | "xa" => libc::O_WRONLY | libc::O_CREAT | libc::O_APPEND | libc::O_EXCL,
        "a+" | "as+" | "sa+" => libc::O_RDWR | libc::O_CREAT | libc::O_APPEND,
        "ax+" | "xa+" => libc::O_RDWR | libc::O_CREAT | libc::O_APPEND | libc::O_EXCL,
        _ => return Err(std::io::Error::from(std::io::ErrorKind::InvalidInput)),
    };
    Ok(bits)
}
#[cfg(not(all(unix, feature = "libc")))]
fn flag_bits(flags: &str) -> std::io::Result<i32> {
    use descriptors::*;
    if let Ok(number) = flags.parse::<i32>() {
        return Ok(number);
    }
    let bits = match flags {
        "r" | "rs" | "sr" => O_RDONLY,
        "r+" | "rs+" | "sr+" => O_RDWR,
        "w" => O_WRONLY | O_CREAT | O_TRUNC,
        "wx" | "xw" => O_WRONLY | O_CREAT | O_TRUNC | O_EXCL,
        "w+" => O_RDWR | O_CREAT | O_TRUNC,
        "wx+" | "xw+" => O_RDWR | O_CREAT | O_TRUNC | O_EXCL,
        "a" | "as" | "sa" => O_WRONLY | O_CREAT | O_APPEND,
        "ax" | "xa" => O_WRONLY | O_CREAT | O_APPEND | O_EXCL,
        "a+" | "as+" | "sa+" => O_RDWR | O_CREAT | O_APPEND,
        "ax+" | "xa+" => O_RDWR | O_CREAT | O_APPEND | O_EXCL,
        _ => return Err(std::io::Error::from(std::io::ErrorKind::InvalidInput)),
    };
    Ok(bits)
}

/// The platform's own values for fs.constants, as JSON.
#[cfg(all(unix, feature = "libc"))]
fn constants_json() -> String {
    format!(
        "{{\"F_OK\":{},\"R_OK\":{},\"W_OK\":{},\"X_OK\":{},\"O_RDONLY\":{},\"O_WRONLY\":{},\"O_RDWR\":{},\"O_CREAT\":{},\"O_EXCL\":{},\"O_TRUNC\":{},\"O_APPEND\":{},\"O_NOFOLLOW\":{},\"O_DIRECTORY\":{},\"S_IFMT\":{},\"S_IFREG\":{},\"S_IFDIR\":{},\"S_IFLNK\":{},\"COPYFILE_EXCL\":1}}",
        libc::F_OK,
        libc::R_OK,
        libc::W_OK,
        libc::X_OK,
        libc::O_RDONLY,
        libc::O_WRONLY,
        libc::O_RDWR,
        libc::O_CREAT,
        libc::O_EXCL,
        libc::O_TRUNC,
        libc::O_APPEND,
        libc::O_NOFOLLOW,
        libc::O_DIRECTORY,
        libc::S_IFMT,
        libc::S_IFREG,
        libc::S_IFDIR,
        libc::S_IFLNK
    )
}
#[cfg(not(all(unix, feature = "libc")))]
fn constants_json() -> String {
    "{\"F_OK\":0,\"R_OK\":4,\"W_OK\":2,\"X_OK\":1,\"O_RDONLY\":0,\"O_WRONLY\":1,\"O_RDWR\":2,\"O_APPEND\":8,\"O_CREAT\":256,\"O_TRUNC\":512,\"O_EXCL\":1024,\"S_IFMT\":61440,\"S_IFREG\":32768,\"S_IFDIR\":16384,\"S_IFLNK\":40960,\"COPYFILE_EXCL\":1}".to_string()
}
