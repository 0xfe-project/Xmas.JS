//! xmas:sqlite: a synchronous SQLite interface on rusqlite (SQLite's own C amalgamation, compiled in with the `bundled` feature, no system library).
//!
//! rusqlite's API is synchronous, so each call is a host call that runs on the realm's thread. Rust keeps the connections in a table by id;
//! JS (js/sqlite.js) keeps Database and Statement, and talks to the table with JSON:
//!
//! - parameters go in as a JSON array (positional) or object (named). A blob is {"$b": base64},
//!   an integer beyond 2^53 is {"$i": "digits"}.
//! - a statement's answer comes back as {columns, rows, changes, lastInsertRowid}, rows as arrays,
//!   with the same two tags for blobs and large integers.
//!
//! A statement is prepared through the connection's statement cache (`prepare_cached`), so a
//! repeated SQL text is compiled once. The Statement borrows its connection, and a table of ids
//! cannot hold a borrow, so the cache is the connection's own.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use rusqlite::{
    Connection, OpenFlags, params_from_iter,
    types::{Value as Sql, ValueRef},
};
use tachyon::engine::api::core::{JsString, RuntimeError, Scope, Value};
use serde_json::{Map, Number, Value as Json};

use crate::driver::Driver;

const PRELUDE: &str = include_str!("../../js/sqlite.js");
/// Integers up to this are exact as a JS number.
const SAFE: i64 = 9_007_199_254_740_991;

type Table = Rc<RefCell<(u32, HashMap<u32, Connection>)>>;

fn text(body: &str) -> Result<Value, RuntimeError> {
    let body =
        JsString::try_from_utf8(body).map_err(|error| RuntimeError::Internal(error.to_string()))?;
    Ok(Value::String(body))
}

fn bind_value(value: &Json) -> Result<Sql, String> {
    Ok(match value {
        Json::Null => Sql::Null,
        Json::Bool(flag) => Sql::Integer(i64::from(*flag)),
        Json::Number(number) => match number.as_i64() {
            Some(whole) => Sql::Integer(whole),
            None => Sql::Real(number.as_f64().unwrap_or(f64::NAN)),
        },
        Json::String(string) => Sql::Text(string.clone()),
        Json::Object(object) => {
            if let Some(Json::String(digits)) = object.get("$i") {
                Sql::Integer(
                    digits
                        .parse::<i64>()
                        .map_err(|_| format!("not a 64-bit integer: {digits}"))?,
                )
            } else if let Some(Json::String(data)) = object.get("$b") {
                Sql::Blob(STANDARD.decode(data).map_err(|error| error.to_string())?)
            } else {
                return Err("a parameter must be a number, string, bigint, boolean, null or bytes".into());
            }
        }
        Json::Array(_) => return Err("a parameter cannot be an array".into()),
    })
}

fn out_value(value: ValueRef<'_>, all_bigints: bool) -> Json {
    match value {
        ValueRef::Null => Json::Null,
        ValueRef::Integer(whole) if !all_bigints && whole.abs() <= SAFE => {
            Json::Number(whole.into())
        }
        ValueRef::Integer(whole) => {
            let mut tag = Map::new();
            tag.insert("$i".into(), Json::String(whole.to_string()));
            Json::Object(tag)
        }
        ValueRef::Real(real) => Number::from_f64(real).map_or(Json::Null, Json::Number),
        ValueRef::Text(bytes) => Json::String(String::from_utf8_lossy(bytes).into_owned()),
        ValueRef::Blob(bytes) => {
            let mut tag = Map::new();
            tag.insert("$b".into(), Json::String(STANDARD.encode(bytes)));
            Json::Object(tag)
        }
    }
}

struct NodeRunOptions {
    read_bigints: bool,
    allow_bare: bool,
    allow_unknown: bool,
}

fn run_node(
    conn: &Connection,
    sql: &str,
    named: Option<&Map<String, Json>>,
    positional: &[Json],
    opts: NodeRunOptions,
) -> Result<Json, String> {
    let mut stmt = conn.prepare(sql).map_err(|error| sqlite_message(&error))?;
    let param_count = stmt.parameter_count();
    let mut exact_names: HashMap<String, usize> = HashMap::new();
    let mut bare_names: HashMap<String, usize> = HashMap::new();
    let mut bare_collisions: HashSet<String> = HashSet::new();
    let mut positional_slots: Vec<usize> = Vec::new();
    for index in 1..=param_count {
        match stmt.parameter_name(index) {
            Some(name) if name.starts_with([':', '$', '@']) => {
                let name_owned = name.to_string();
                exact_names.insert(name_owned.clone(), index);
                if opts.allow_bare {
                    let bare = &name_owned[1..];
                    if bare_collisions.contains(bare) {
                        continue;
                    }
                    if let Some(&prev_idx) = bare_names.get(bare) {
                        if prev_idx != index {
                            bare_names.remove(bare);
                            bare_collisions.insert(bare.to_string());
                        }
                    } else {
                        bare_names.insert(bare.to_string(), index);
                    }
                }
            }
            _ => positional_slots.push(index),
        }
    }
    let mut bound = vec![Sql::Null; param_count];
    if let Some(named) = named {
        for (key, val) in named {
            if let Some(&idx) = exact_names.get(key.as_str()) {
                bound[idx - 1] = bind_value(val)?;
            } else if opts.allow_bare && !key.starts_with([':', '$', '@']) {
                if bare_collisions.contains(key.as_str()) {
                    return Err(format!(
                        "ERR_INVALID_STATE: Cannot create bare named parameter '{key}' because of conflicting names"
                    ));
                } else if let Some(&idx) = bare_names.get(key.as_str()) {
                    bound[idx - 1] = bind_value(val)?;
                } else if !opts.allow_unknown {
                    return Err(format!("ERR_INVALID_STATE: Unknown named parameter '{key}'"));
                }
            } else if !opts.allow_unknown {
                return Err(format!("ERR_INVALID_STATE: Unknown named parameter '{key}'"));
            }
        }
    }
    for (slot, val) in positional_slots.iter().zip(positional.iter()) {
        bound[*slot - 1] = bind_value(val)?;
    }
    let columns: Vec<String> = stmt.column_names().into_iter().map(str::to_string).collect();
    let mut rows = Vec::new();
    if columns.is_empty() {
        stmt.execute(params_from_iter(bound))
            .map_err(|error| sqlite_message(&error))?;
    } else {
        let mut cursor = stmt
            .query(params_from_iter(bound))
            .map_err(|error| sqlite_message(&error))?;
        while let Some(row) = cursor.next().map_err(|error| sqlite_message(&error))? {
            let mut cells = Vec::with_capacity(columns.len());
            for index in 0..columns.len() {
                cells.push(out_value(
                    row.get_ref(index).map_err(|error| sqlite_message(&error))?,
                    opts.read_bigints,
                ));
            }
            rows.push(Json::Array(cells));
        }
    }
    drop(stmt);
    let mut answer = Map::new();
    answer.insert("columns".into(), columns.into());
    answer.insert("rows".into(), Json::Array(rows));
    let changes = if opts.read_bigints {
        let mut tag = Map::new();
        tag.insert("$i".into(), Json::String(conn.changes().to_string()));
        Json::Object(tag)
    } else {
        Json::Number(conn.changes().into())
    };
    answer.insert("changes".into(), changes);
    answer.insert(
        "lastInsertRowid".into(),
        out_value(ValueRef::Integer(conn.last_insert_rowid()), opts.read_bigints),
    );
    Ok(Json::Object(answer))
}

fn run(conn: &Connection, sql: &str, params: &Json) -> Result<Json, String> {
    let mut stmt = conn.prepare(sql).map_err(|error| sqlite_message(&error))?;
    let bound: Vec<Sql> = match params {
        Json::Array(items) => items.iter().map(bind_value).collect::<Result<_, _>>()?,
        Json::Object(named) => {
            let mut out = Vec::new();
            for index in 1..=stmt.parameter_count() {
                let Some(name) = stmt.parameter_name(index) else {
                    out.push(Sql::Null);
                    continue;
                };
                let bare = name.trim_start_matches([':', '$', '@']);
                let found = named
                    .get(name)
                    .or_else(|| named.get(bare))
                    .ok_or_else(|| format!("missing parameter {name}"))?;
                out.push(bind_value(found)?);
            }
            out
        }
        _ => Vec::new(),
    };
    let columns: Vec<String> = stmt.column_names().into_iter().map(str::to_string).collect();
    let mut rows = Vec::new();
    if columns.is_empty() {
        stmt.execute(params_from_iter(bound))
            .map_err(|error| sqlite_message(&error))?;
    } else {
        let mut cursor = stmt
            .query(params_from_iter(bound))
            .map_err(|error| sqlite_message(&error))?;
        while let Some(row) = cursor.next().map_err(|error| sqlite_message(&error))? {
            let mut cells = Vec::with_capacity(columns.len());
            for index in 0..columns.len() {
                cells.push(out_value(
                    row.get_ref(index).map_err(|error| sqlite_message(&error))?,
                    false,
                ));
            }
            rows.push(Json::Array(cells));
        }
    }
    drop(stmt);
    let mut answer = Map::new();
    answer.insert("columns".into(), columns.into());
    answer.insert("rows".into(), Json::Array(rows));
    answer.insert("changes".into(), Json::Number(conn.changes().into()));
    answer.insert(
        "lastInsertRowid".into(),
        out_value(ValueRef::Integer(conn.last_insert_rowid()), false),
    );
    Ok(Json::Object(answer))
}

/// Format a rusqlite error as "SQLITE_CODE: message" so the JS SQLiteError
/// constructor can extract the code via regex.
fn sqlite_message(error: &rusqlite::Error) -> String {
    use rusqlite::{ErrorCode, ffi};
    if let rusqlite::Error::SqliteFailure(e, ref msg) = *error {
        let extended = match e.extended_code {
            ffi::SQLITE_BUSY_RECOVERY => Some("SQLITE_BUSY_RECOVERY"),
            ffi::SQLITE_BUSY_SNAPSHOT => Some("SQLITE_BUSY_SNAPSHOT"),
            ffi::SQLITE_BUSY_TIMEOUT => Some("SQLITE_BUSY_TIMEOUT"),
            ffi::SQLITE_CANTOPEN_NOTEMPDIR => Some("SQLITE_CANTOPEN_NOTEMPDIR"),
            ffi::SQLITE_CANTOPEN_ISDIR => Some("SQLITE_CANTOPEN_ISDIR"),
            ffi::SQLITE_CANTOPEN_FULLPATH => Some("SQLITE_CANTOPEN_FULLPATH"),
            ffi::SQLITE_CANTOPEN_CONVPATH => Some("SQLITE_CANTOPEN_CONVPATH"),
            ffi::SQLITE_CANTOPEN_SYMLINK => Some("SQLITE_CANTOPEN_SYMLINK"),
            ffi::SQLITE_CONSTRAINT_CHECK => Some("SQLITE_CONSTRAINT_CHECK"),
            ffi::SQLITE_CONSTRAINT_COMMITHOOK => Some("SQLITE_CONSTRAINT_COMMITHOOK"),
            ffi::SQLITE_CONSTRAINT_FOREIGNKEY => Some("SQLITE_CONSTRAINT_FOREIGNKEY"),
            ffi::SQLITE_CONSTRAINT_FUNCTION => Some("SQLITE_CONSTRAINT_FUNCTION"),
            ffi::SQLITE_CONSTRAINT_NOTNULL => Some("SQLITE_CONSTRAINT_NOTNULL"),
            ffi::SQLITE_CONSTRAINT_PRIMARYKEY => Some("SQLITE_CONSTRAINT_PRIMARYKEY"),
            ffi::SQLITE_CONSTRAINT_TRIGGER => Some("SQLITE_CONSTRAINT_TRIGGER"),
            ffi::SQLITE_CONSTRAINT_UNIQUE => Some("SQLITE_CONSTRAINT_UNIQUE"),
            ffi::SQLITE_CONSTRAINT_VTAB => Some("SQLITE_CONSTRAINT_VTAB"),
            ffi::SQLITE_CONSTRAINT_ROWID => Some("SQLITE_CONSTRAINT_ROWID"),
            ffi::SQLITE_CONSTRAINT_PINNED => Some("SQLITE_CONSTRAINT_PINNED"),
            ffi::SQLITE_CONSTRAINT_DATATYPE => Some("SQLITE_CONSTRAINT_DATATYPE"),
            ffi::SQLITE_CORRUPT_VTAB => Some("SQLITE_CORRUPT_VTAB"),
            ffi::SQLITE_CORRUPT_SEQUENCE => Some("SQLITE_CORRUPT_SEQUENCE"),
            ffi::SQLITE_CORRUPT_INDEX => Some("SQLITE_CORRUPT_INDEX"),
            ffi::SQLITE_IOERR_READ => Some("SQLITE_IOERR_READ"),
            ffi::SQLITE_IOERR_SHORT_READ => Some("SQLITE_IOERR_SHORT_READ"),
            ffi::SQLITE_IOERR_WRITE => Some("SQLITE_IOERR_WRITE"),
            ffi::SQLITE_IOERR_FSYNC => Some("SQLITE_IOERR_FSYNC"),
            ffi::SQLITE_IOERR_DIR_FSYNC => Some("SQLITE_IOERR_DIR_FSYNC"),
            ffi::SQLITE_IOERR_TRUNCATE => Some("SQLITE_IOERR_TRUNCATE"),
            ffi::SQLITE_IOERR_FSTAT => Some("SQLITE_IOERR_FSTAT"),
            ffi::SQLITE_IOERR_UNLOCK => Some("SQLITE_IOERR_UNLOCK"),
            ffi::SQLITE_IOERR_RDLOCK => Some("SQLITE_IOERR_RDLOCK"),
            ffi::SQLITE_IOERR_DELETE => Some("SQLITE_IOERR_DELETE"),
            ffi::SQLITE_IOERR_BLOCKED => Some("SQLITE_IOERR_BLOCKED"),
            ffi::SQLITE_IOERR_NOMEM => Some("SQLITE_IOERR_NOMEM"),
            ffi::SQLITE_IOERR_ACCESS => Some("SQLITE_IOERR_ACCESS"),
            ffi::SQLITE_IOERR_CHECKRESERVEDLOCK => Some("SQLITE_IOERR_CHECKRESERVEDLOCK"),
            ffi::SQLITE_IOERR_LOCK => Some("SQLITE_IOERR_LOCK"),
            ffi::SQLITE_IOERR_CLOSE => Some("SQLITE_IOERR_CLOSE"),
            ffi::SQLITE_IOERR_DIR_CLOSE => Some("SQLITE_IOERR_DIR_CLOSE"),
            ffi::SQLITE_IOERR_SHMOPEN => Some("SQLITE_IOERR_SHMOPEN"),
            ffi::SQLITE_IOERR_SHMSIZE => Some("SQLITE_IOERR_SHMSIZE"),
            ffi::SQLITE_IOERR_SHMLOCK => Some("SQLITE_IOERR_SHMLOCK"),
            ffi::SQLITE_IOERR_SHMMAP => Some("SQLITE_IOERR_SHMMAP"),
            ffi::SQLITE_IOERR_SEEK => Some("SQLITE_IOERR_SEEK"),
            ffi::SQLITE_IOERR_DELETE_NOENT => Some("SQLITE_IOERR_DELETE_NOENT"),
            ffi::SQLITE_IOERR_MMAP => Some("SQLITE_IOERR_MMAP"),
            ffi::SQLITE_IOERR_GETTEMPPATH => Some("SQLITE_IOERR_GETTEMPPATH"),
            ffi::SQLITE_IOERR_CONVPATH => Some("SQLITE_IOERR_CONVPATH"),
            ffi::SQLITE_READONLY_RECOVERY => Some("SQLITE_READONLY_RECOVERY"),
            ffi::SQLITE_READONLY_CANTLOCK => Some("SQLITE_READONLY_CANTLOCK"),
            ffi::SQLITE_READONLY_ROLLBACK => Some("SQLITE_READONLY_ROLLBACK"),
            ffi::SQLITE_READONLY_DBMOVED => Some("SQLITE_READONLY_DBMOVED"),
            ffi::SQLITE_READONLY_CANTINIT => Some("SQLITE_READONLY_CANTINIT"),
            ffi::SQLITE_READONLY_DIRECTORY => Some("SQLITE_READONLY_DIRECTORY"),
            ffi::SQLITE_LOCKED_SHAREDCACHE => Some("SQLITE_LOCKED_SHAREDCACHE"),
            ffi::SQLITE_LOCKED_VTAB => Some("SQLITE_LOCKED_VTAB"),
            ffi::SQLITE_NOTICE_RECOVER_WAL => Some("SQLITE_NOTICE_RECOVER_WAL"),
            ffi::SQLITE_NOTICE_RECOVER_ROLLBACK => Some("SQLITE_NOTICE_RECOVER_ROLLBACK"),
            ffi::SQLITE_WARNING_AUTOINDEX => Some("SQLITE_WARNING_AUTOINDEX"),
            _ => None,
        };
        let code = extended.unwrap_or(match e.code {
            ErrorCode::InternalMalfunction               => "SQLITE_INTERNAL",
            ErrorCode::PermissionDenied                  => "SQLITE_PERM",
            ErrorCode::OperationAborted                  => "SQLITE_ABORT",
            ErrorCode::DatabaseBusy                      => "SQLITE_BUSY",
            ErrorCode::DatabaseLocked                    => "SQLITE_LOCKED",
            ErrorCode::OutOfMemory                       => "SQLITE_NOMEM",
            ErrorCode::ReadOnly                          => "SQLITE_READONLY",
            ErrorCode::OperationInterrupted              => "SQLITE_INTERRUPT",
            ErrorCode::SystemIoFailure                   => "SQLITE_IOERR",
            ErrorCode::DatabaseCorrupt                   => "SQLITE_CORRUPT",
            ErrorCode::NotFound                          => "SQLITE_NOTFOUND",
            ErrorCode::DiskFull                          => "SQLITE_FULL",
            ErrorCode::CannotOpen                        => "SQLITE_CANTOPEN",
            ErrorCode::FileLockingProtocolFailed         => "SQLITE_PROTOCOL",
            ErrorCode::SchemaChanged                     => "SQLITE_SCHEMA",
            ErrorCode::TooBig                            => "SQLITE_TOOBIG",
            ErrorCode::ConstraintViolation               => "SQLITE_CONSTRAINT",
            ErrorCode::TypeMismatch                      => "SQLITE_MISMATCH",
            ErrorCode::ApiMisuse                         => "SQLITE_MISUSE",
            ErrorCode::NoLargeFileSupport                => "SQLITE_NOLFS",
            ErrorCode::AuthorizationForStatementDenied   => "SQLITE_AUTH",
            ErrorCode::ParameterOutOfRange               => "SQLITE_RANGE",
            ErrorCode::NotADatabase                      => "SQLITE_NOTADB",
            _                                            => "SQLITE_ERROR",
        });
        let detail = msg.as_deref().unwrap_or("unknown error");
        format!("{code}: {detail}")
    } else {
        // Surface the variant name so we can see which branch is taken in tests
        format!("SQLITE_ERROR: {}", error)
    }
}

pub fn install(driver: &mut Driver) -> Result<(), String> {
    let global = driver
        .context()
        .global_object()
        .map_err(|error| format!("global: {error}"))?;
    let table: Table = Rc::new(RefCell::new((0, HashMap::new())));

    {
        let table = table.clone();
        driver
            .context()
            .define_function(
                &global,
                "__sqlite_open",
                2,
                move |scope: &mut Scope<'_>, path: String, mode: String| {
                    let flags = match mode.as_str() {
                        "readonly" => {
                            OpenFlags::SQLITE_OPEN_READ_ONLY
                                | OpenFlags::SQLITE_OPEN_URI
                                | OpenFlags::SQLITE_OPEN_NO_MUTEX
                        }
                        "readwrite" => {
                            OpenFlags::SQLITE_OPEN_READ_WRITE
                                | OpenFlags::SQLITE_OPEN_URI
                                | OpenFlags::SQLITE_OPEN_NO_MUTEX
                        }
                        _ => {
                            OpenFlags::default()
                                | OpenFlags::SQLITE_OPEN_URI
                                | OpenFlags::SQLITE_OPEN_NO_MUTEX
                        }
                    };
                    let opened = if path == ":memory:" || path.is_empty() {
                        Connection::open_in_memory_with_flags(flags).and_then(|conn| {
                            if mode == "readonly" {
                                conn.execute_batch("PRAGMA query_only = ON;")?;
                            }
                            Ok(conn)
                        })
                    } else {
                        Connection::open_with_flags(&path, flags)
                    };
                    match opened {
                        Ok(conn) => {
                            let mut table = table.borrow_mut();
                            table.0 += 1;
                            let id = table.0;
                            table.1.insert(id, conn);
                            Ok(Value::Float(f64::from(id)))
                        }
                        Err(error) => Err(super::throw(scope, &sqlite_message(&error))),
                    }
                },
            )
            .map_err(|error| format!("__sqlite_open: {error}"))?;
    }

    {
        let table = table.clone();
        driver
            .context()
            .define_function(
                &global,
                "__sqlite_close",
                1,
                move |_: &mut Scope<'_>, id: f64| {
                    table.borrow_mut().1.remove(&(id as u32));
                    Ok::<Value, RuntimeError>(Value::Undefined)
                },
            )
            .map_err(|error| format!("__sqlite_close: {error}"))?;
    }

    {
        let table = table.clone();
        driver
            .context()
            .define_function(
                &global,
                "__sqlite_run",
                3,
                move |scope: &mut Scope<'_>, id: f64, sql: String, params: String| {
                    let table = table.borrow();
                    let Some(conn) = table.1.get(&(id as u32)) else {
                        return Err(super::throw(scope, "Cannot use a closed database"));
                    };
                    let params: Json = serde_json::from_str(&params).unwrap_or(Json::Null);
                    match run(conn, &sql, &params) {
                        Ok(answer) => text(&answer.to_string()),
                        Err(message) => Err(super::throw(scope, &message)),
                    }
                },
            )
            .map_err(|error| format!("__sqlite_run: {error}"))?;
    }

    {
        let table = table.clone();
        driver
            .context()
            .define_function(
                &global,
                "__sqlite_exec",
                2,
                move |scope: &mut Scope<'_>, id: f64, sql: String| {
                    let table = table.borrow();
                    let Some(conn) = table.1.get(&(id as u32)) else {
                        return Err(super::throw(scope, "Cannot use a closed database"));
                    };
                    match conn.execute_batch(&sql) {
                        Ok(()) => Ok(Value::Undefined),
                        Err(error) => Err(super::throw(scope, &sqlite_message(&error))),
                    }
                },
            )
            .map_err(|error| format!("__sqlite_exec: {error}"))?;
    }

    {
        let table = table.clone();
        driver
            .context()
            .define_function(
                &global,
                "__sqlite_columns",
                2,
                move |scope: &mut Scope<'_>, id: f64, sql: String| {
                    let table = table.borrow();
                    let Some(conn) = table.1.get(&(id as u32)) else {
                        return Err(super::throw(scope, "Cannot use a closed database"));
                    };
                    match conn.prepare(&sql) {
                        Ok(stmt) => {
                            let names: Vec<String> =
                                stmt.column_names().into_iter().map(str::to_string).collect();
                            text(&Json::from(names).to_string())
                        }
                        Err(error) => Err(super::throw(scope, &sqlite_message(&error))),
                    }
                },
            )
            .map_err(|error| format!("__sqlite_columns: {error}"))?;
    }

    {
        let table = table.clone();
        driver
            .context()
            .define_function(
                &global,
                "__sqlite_run_node",
                5,
                move |scope: &mut Scope<'_>,
                      id: f64,
                      sql: String,
                      named_json: String,
                      positional_json: String,
                      flags: f64| {
                    let table = table.borrow();
                    let Some(conn) = table.1.get(&(id as u32)) else {
                        return Err(super::throw(scope, "ERR_INVALID_STATE: database is not open"));
                    };
                    let named_val: Json = if named_json.is_empty() {
                        Json::Null
                    } else {
                        serde_json::from_str(&named_json).unwrap_or(Json::Null)
                    };
                    let positional_val: Json = if positional_json.is_empty() {
                        Json::Array(Vec::new())
                    } else {
                        serde_json::from_str(&positional_json)
                            .unwrap_or_else(|_| Json::Array(Vec::new()))
                    };
                    let positional = positional_val.as_array().map(Vec::as_slice).unwrap_or(&[]);
                    let flag_bits = flags as u32;
                    let opts = NodeRunOptions {
                        read_bigints: (flag_bits & 1) != 0,
                        allow_bare: (flag_bits & 2) != 0,
                        allow_unknown: (flag_bits & 4) != 0,
                    };
                    match run_node(conn, &sql, named_val.as_object(), positional, opts) {
                        Ok(answer) => text(&answer.to_string()),
                        Err(message) => Err(super::throw(scope, &message)),
                    }
                },
            )
            .map_err(|error| format!("__sqlite_run_node: {error}"))?;
    }

    driver
        .context()
        .eval(PRELUDE)
        .map_err(|error| format!("sqlite prelude: {error}"))?;
    let module = driver
        .context()
        .eval("globalThis.__sqlite_module")
        .map_err(|error| format!("__sqlite_module: {error}"))?;
    let names = ["Database", "Statement", "SQLiteError", "constants", "default"];
    let exports = super::collect(driver, &module, &names)?;
    super::define_name(driver, "xmas:sqlite", exports)?;

    let node_module = driver
        .context()
        .eval("globalThis.__node_sqlite_module")
        .map_err(|error| format!("__node_sqlite_module: {error}"))?;
    let node_names = ["DatabaseSync", "StatementSync", "constants"];
    let mut node_exports = super::collect(driver, &node_module, &node_names)?;
    node_exports.push(("default".to_string(), node_module));
    // node:sqlite is prefix-only (matching Node 24); never register bare "sqlite" or "bun:sqlite".
    super::define_name(driver, "node:sqlite", node_exports)
}
