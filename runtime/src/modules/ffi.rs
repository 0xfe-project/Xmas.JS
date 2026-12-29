#![allow(unsafe_code)]

//! xmas:ffi: thin runtime dynamic library loader (dlopen/dlsym via libloading),
//! raw memory helpers, and JSCallback bridge.
//!
//! Underlying C function pointer invocation and C struct layouts delegate directly
//! to Tachyon's built-in `"tachyon:unsafe"` (`tachyonUnsafe.bind` / `//@tachyon-struct`),
//! eliminating `libffi` and `libffi-sys` from the dependency tree.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::rc::Rc;

use tachyon::engine::api::core::{
    CallableRef, FunctionOptions, Js, JsBigInt, JsString, ObjectRef, PropertyKey,
    RuntimeError, Scope, Value,
};

use crate::driver::Driver;

const PRELUDE: &str = include_str!("../../js/ffi.js");

const EXPORTS: &[&str] = &[
    "dlopen",
    "linkSymbols",
    "CFunction",
    "FFIType",
    "JSCallback",
    "CString",
    "ptr",
    "toArrayBuffer",
    "toBuffer",
    "read",
    "suffix",
    "default",
];

struct LibraryEntry {
    _lib: Option<libloading::Library>,
    open: Rc<Cell<bool>>,
}

#[derive(Default)]
struct State {
    next_id: u32,
    libraries: HashMap<u32, LibraryEntry>,
    callbacks: HashMap<u32, CallableRef>,
}

impl State {
    fn next_id(&mut self) -> u32 {
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.next_id
    }
}

type Shared = Rc<RefCell<State>>;

fn this_process() -> Result<libloading::Library, libloading::Error> {
    #[cfg(unix)]
    {
        Ok(libloading::os::unix::Library::this().into())
    }
    #[cfg(windows)]
    {
        libloading::os::windows::Library::this().map(Into::into)
    }
}

fn define(
    driver: &mut Driver,
    global: &ObjectRef,
    name: &str,
    length: u32,
    f: impl Fn(&mut Scope<'_>) -> Result<Value, RuntimeError> + 'static,
) -> Result<(), String> {
    let func = driver
        .context()
        .new_function(FunctionOptions::new(name).length(length), f)
        .map_err(|e| format!("{name}: {e}"))?;
    let key = PropertyKey::from_js_string(JsString::try_from_utf8(name).expect("ffi key"));
    driver
        .context()
        .set_property(global, &key, Value::Object(func.into_object()))
        .map(|_| ())
        .map_err(|e| format!("{name}: {e}"))
}

fn number_arg(scope: &mut Scope<'_>, index: usize) -> f64 {
    match scope.arg(index) {
        Value::Int(n) => f64::from(n),
        Value::Float(n) => n,
        _ => f64::NAN,
    }
}

fn pointer_arg(scope: &mut Scope<'_>, index: usize, what: &str) -> Result<usize, RuntimeError> {
    let n = number_arg(scope, index);
    if !n.is_finite() || n < 0.0 {
        return Err(super::throw(scope, &format!("{what}: invalid pointer")));
    }
    Ok(n as usize)
}

fn buffer_ptr(scope: &mut Scope<'_>, value: &Value) -> Result<Option<usize>, RuntimeError> {
    let Value::Object(obj) = value else {
        return Ok(None);
    };
    if let Ok(Some(view)) = scope.typed_array_view(obj) {
        let ptr = scope.with_array_buffer_bytes(&view.buffer, |bytes| bytes.as_ptr() as usize + view.byte_offset)?;
        return Ok(Some(ptr));
    }
    if let Ok(ptr) = scope.with_array_buffer_bytes(obj, |bytes| bytes.as_ptr() as usize) {
        return Ok(Some(ptr));
    }
    Ok(None)
}

pub fn install(driver: &mut Driver) -> Result<(), String> {
    let global = driver
        .context()
        .global_object()
        .map_err(|error| format!("global: {error}"))?;
    let state: Shared = Rc::new(RefCell::new(State::default()));

    {
        let state = state.clone();
        define(driver, &global, "__ffi_open", 1, move |scope: &mut Scope<'_>| {
            let path = scope.arg(0);
            let opened = match &path {
                Value::Null | Value::Undefined => this_process(),
                Value::String(text) => {
                    let name = text.to_utf8_lossy();
                    let name = match crate::vfs::contains(&name) {
                        true => match crate::vfs::real_path(&name) {
                            Ok(real) => real.to_string_lossy().into_owned(),
                            Err(error) => {
                                return Ok(Value::String(JsString::try_from_utf8(&format!(
                                    "dlopen failed: {name}: {error}"
                                ))?));
                            }
                        },
                        false => name,
                    };
                    unsafe { libloading::Library::new(name) }
                }
                _ => return Err(super::throw(scope, "dlopen: path must be a string")),
            };
            match opened {
                Ok(lib) => {
                    let mut st = state.borrow_mut();
                    let id = st.next_id();
                    st.libraries.insert(
                        id,
                        LibraryEntry {
                            _lib: Some(lib),
                            open: Rc::new(Cell::new(true)),
                        },
                    );
                    Ok(Value::Int(id as i32))
                }
                Err(err) => Ok(Value::String(JsString::try_from_utf8(&format!(
                    "dlopen failed: {err}"
                ))?)),
            }
        })?;
    }

    {
        let state = state.clone();
        define(driver, &global, "__ffi_link", 0, move |_: &mut Scope<'_>| {
            let mut st = state.borrow_mut();
            let id = st.next_id();
            st.libraries.insert(
                id,
                LibraryEntry {
                    _lib: None,
                    open: Rc::new(Cell::new(true)),
                },
            );
            Ok(Value::Int(id as i32))
        })?;
    }

    {
        let state = state.clone();
        define(driver, &global, "__ffi_symbol", 2, move |scope: &mut Scope<'_>| {
            let id = number_arg(scope, 0) as u32;
            let Value::String(sym_name) = scope.arg(1) else {
                return Err(super::throw(scope, "dlsym: symbol name must be a string"));
            };
            let sym_str = sym_name.to_utf8_lossy();
            let st = state.borrow();
            let Some(entry) = st.libraries.get(&id) else {
                return Err(super::throw(scope, "dlsym: unknown or closed library"));
            };
            let Some(lib) = &entry._lib else {
                return Err(super::throw(scope, "dlsym: virtual library has no symbols"));
            };
            let mut bytes = sym_str.into_bytes();
            bytes.push(0);
            let addr = unsafe {
                lib.get::<*const c_void>(bytes.as_slice())
                    .map(|s| *s as usize)
                    .map_err(|e| format!("symbol not found: {e}"))
            };
            match addr {
                Ok(ptr) => Ok(Value::Float(ptr as f64)),
                Err(msg) => Err(super::throw(scope, &msg)),
            }
        })?;
    }

    {
        let state = state.clone();
        define(driver, &global, "__ffi_is_open", 1, move |scope: &mut Scope<'_>| {
            let id = number_arg(scope, 0) as u32;
            let st = state.borrow();
            let open = st.libraries.get(&id).is_some_and(|e| e.open.get());
            Ok(Value::Bool(open))
        })?;
    }

    {
        let state = state.clone();
        define(driver, &global, "__ffi_close", 1, move |scope: &mut Scope<'_>| {
            let id = number_arg(scope, 0) as u32;
            let mut st = state.borrow_mut();
            if let Some(entry) = st.libraries.remove(&id) {
                entry.open.set(false);
            }
            Ok(Value::Undefined)
        })?;
    }

    {
        let state = state.clone();
        define(driver, &global, "__ffi_callback", 4, move |scope: &mut Scope<'_>| {
            let Value::Object(obj) = scope.arg(0) else {
                return Err(super::throw(scope, "JSCallback needs a function"));
            };
            let Some(callable) = scope.as_callable(&obj)? else {
                return Err(super::throw(scope, "JSCallback needs a function"));
            };
            let mut st = state.borrow_mut();
            let id = st.next_id();
            st.callbacks.insert(id, callable);
            let arr = scope.new_array()?;
            let k0 = PropertyKey::from_js_string(JsString::try_from_utf8("0").expect("0"));
            let k1 = PropertyKey::from_js_string(JsString::try_from_utf8("1").expect("1"));
            scope.set_property(&arr, &k0, Value::Int(id as i32))?;
            scope.set_property(&arr, &k1, Value::Float(0.0))?;
            Ok(Value::Object(arr))
        })?;
    }

    {
        let state = state.clone();
        define(driver, &global, "__ffi_callback_close", 1, move |scope: &mut Scope<'_>| {
            let id = number_arg(scope, 0) as u32;
            state.borrow_mut().callbacks.remove(&id);
            Ok(Value::Undefined)
        })?;
    }

    define(driver, &global, "__ffi_ptr", 1, |scope: &mut Scope<'_>| {
        let val = scope.arg(0);
        if let Some(p) = buffer_ptr(scope, &val)? {
            return Ok(Value::Float(p as f64));
        }
        Err(super::throw(scope, "ptr: expected TypedArray or ArrayBuffer"))
    })?;

    define(driver, &global, "__ffi_to_array_buffer", 5, |scope: &mut Scope<'_>| {
        let ptr = pointer_arg(scope, 0, "toArrayBuffer")?;
        let offset = number_arg(scope, 1);
        let offset = if offset.is_finite() && offset >= 0.0 { offset as usize } else { 0 };
        let len = number_arg(scope, 2);
        if !len.is_finite() || len < 0.0 {
            return Err(super::throw(scope, "toArrayBuffer: invalid byteLength"));
        }
        let len = len as usize;
        let mut copy = vec![0u8; len];
        if len > 0 && ptr != 0 {
            unsafe {
                std::ptr::copy_nonoverlapping((ptr + offset) as *const u8, copy.as_mut_ptr(), len);
            }
        }
        let buf = scope.new_array_buffer(&copy)?;
        Ok(Value::Object(buf))
    })?;

    define(driver, &global, "__ffi_read", 3, |scope: &mut Scope<'_>| {
        let code = number_arg(scope, 0) as i32;
        let ptr = pointer_arg(scope, 1, "read")?;
        let off = number_arg(scope, 2);
        let off = if off.is_finite() && off >= 0.0 { off as usize } else { 0 };
        if ptr == 0 {
            return Err(super::throw(scope, "read: null pointer"));
        }
        let p = (ptr + off) as *const u8;
        unsafe {
            Ok(match code {
                1 => Value::Int(std::ptr::read_unaligned(p.cast::<i8>()) as i32),
                2 => Value::Int(std::ptr::read_unaligned(p) as i32),
                3 => Value::Int(std::ptr::read_unaligned(p.cast::<i16>()) as i32),
                4 => Value::Int(std::ptr::read_unaligned(p.cast::<u16>()) as i32),
                5 => Value::Int(std::ptr::read_unaligned(p.cast::<i32>())),
                6 => Value::Float(std::ptr::read_unaligned(p.cast::<u32>()) as f64),
                7 => Value::BigInt(JsBigInt::from(std::ptr::read_unaligned(p.cast::<i64>()))),
                8 => Value::BigInt(JsBigInt::from(std::ptr::read_unaligned(p.cast::<u64>()))),
                9 => Value::Float(std::ptr::read_unaligned(p.cast::<f64>())),
                10 => Value::Float(std::ptr::read_unaligned(p.cast::<f32>()) as f64),
                12 | 15 => Value::Float(std::ptr::read_unaligned(p.cast::<usize>()) as f64),
                _ => return Err(super::throw(scope, "read: unsupported type code")),
            })
        }
    })?;

    define(driver, &global, "__ffi_strlen", 2, |scope: &mut Scope<'_>| {
        let ptr = pointer_arg(scope, 0, "CString")?;
        let off = number_arg(scope, 1);
        let off = if off.is_finite() && off >= 0.0 { off as usize } else { 0 };
        if ptr == 0 {
            return Ok(Value::Int(0));
        }
        let mut len = 0usize;
        unsafe {
            let base = (ptr + off) as *const u8;
            while *base.add(len) != 0 {
                len += 1;
            }
        }
        Ok(Value::Float(len as f64))
    })?;

    define(driver, &global, "__ffi_cstring", 3, |scope: &mut Scope<'_>| {
        let ptr = pointer_arg(scope, 0, "CString")?;
        let off = number_arg(scope, 1);
        let off = if off.is_finite() && off >= 0.0 { off as usize } else { 0 };
        let len = number_arg(scope, 2);
        let len = if len.is_finite() && len >= 0.0 { len as usize } else { 0 };
        if ptr == 0 || len == 0 {
            return Ok(Value::String(JsString::try_from_utf8("")?));
        }
        let slice = unsafe { std::slice::from_raw_parts((ptr + off) as *const u8, len) };
        let text = String::from_utf8_lossy(slice);
        Ok(Value::String(JsString::try_from_utf8(&text)?))
    })?;

    driver
        .eval(&format!(
            "globalThis.__ffi_platform = {};",
            super::quote(super::node_platform())
        ))
        .map_err(|error| format!("__ffi_platform: {error}"))?;
    driver
        .eval(PRELUDE)
        .map_err(|error| format!("ffi.js: {error}"))?;
    let module = driver
        .eval("globalThis.__ffi_module")
        .map_err(|error| format!("__ffi_module: {error}"))?;
    let exports = super::collect(driver, &module, EXPORTS)?;
    super::define_name(driver, "xmas:ffi", exports.clone())?;
    super::define_name(driver, "bun:ffi", exports)
}
