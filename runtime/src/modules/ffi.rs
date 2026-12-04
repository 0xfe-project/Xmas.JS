//! xmas:ffi: a foreign function interface in the shape of bun:ffi (see docs/ffi.md).
//!
//! Only in builds with the `ffi` feature (which the `libc` feature, the released "libc" variant,
//! turns on). libloading opens a shared library and finds its symbols; libffi makes the calls and
//! the closures that let C call a JS function.
//!
//! JS (js/ffi.js) owns the API's shape: FFIType, the parsing of declarations and type names,
//! CString, `read`, `toBuffer`. This file owns everything that touches memory or a function
//! pointer, as `__ffi_*` host functions:
//!
//! - `__ffi_open(path)` / `__ffi_link()`: a library id (a string is an error message);
//!   `__ffi_symbol(id, name)` its address; `__ffi_close(id)` closes it.
//! - `__ffi_bind(id, address, name, args, returns)`: a JS function that calls `address` with the
//!   signature. It checks every argument before anything is called, and refuses to run once its
//!   library is closed: those are TypeErrors, not crashes.
//! - `__ffi_callback(fn, args, returns)` / `__ffi_callback_close(id)`: a libffi closure over a JS
//!   function, as `[id, address]`.
//! - `__ffi_ptr`, `__ffi_to_array_buffer`, `__ffi_read`, `__ffi_cstring`, `__ffi_strlen`.
//!
//! Pointers are JS numbers (every address a 64-bit OS hands out fits in 53 bits), as in Bun.
//!
//! # Callbacks and threads
//!
//! A JS function can only run on the realm's thread, and only while the engine is willing to be
//! entered, which for a C callback means: inside an FFI call made from JS. Each call made through
//! `__ffi_bind` pushes its `Scope` on a thread-local stack for the duration of the C call, and a
//! closure calls its JS function through the top of that stack. A closure invoked on another thread,
//! or on the JS thread when no FFI call is running, prints why to stderr and aborts the process:
//! there is no engine to run the function in and no value it could return, and returning garbage to
//! C is worse than stopping. A JS exception thrown by a callback cannot unwind through C either: the
//! callback returns zero, later calls of any callback within the same FFI call return zero without
//! running, and the FFI call rethrows the exception when C returns.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{CString, c_void};
use std::rc::Rc;
use std::thread::ThreadId;

use libffi::low::{CodePtr, ffi_cif};
use libffi::middle::{Arg, Cif, Closure, Type};
use quickjs_oxide::engine::api::core::{
    CallableRef, Context, FunctionOptions, JsBigInt, JsString, ObjectRef, PropertyKey, RuntimeError,
    Scope, Value,
};

use crate::driver::Driver;
use crate::host::{Console, Deliver, Letter, Level, Mailbox, Pending};

const PRELUDE: &str = include_str!("../../js/ffi.js");

/// Bun's FFIType numbering, which js/ffi.js exports as `FFIType`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ty {
    Char,
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
    F64,
    F32,
    Bool,
    Ptr,
    Void,
    CString,
    I64Fast,
    U64Fast,
    Function,
    Buffer,
}

impl Ty {
    fn from_code(code: f64) -> Option<Ty> {
        Some(match code as i64 {
            0 => Ty::Char,
            1 => Ty::I8,
            2 => Ty::U8,
            3 => Ty::I16,
            4 => Ty::U16,
            5 => Ty::I32,
            6 => Ty::U32,
            7 => Ty::I64,
            8 => Ty::U64,
            9 => Ty::F64,
            10 => Ty::F32,
            11 => Ty::Bool,
            12 => Ty::Ptr,
            13 => Ty::Void,
            14 => Ty::CString,
            15 => Ty::I64Fast,
            16 => Ty::U64Fast,
            17 => Ty::Function,
            20 => Ty::Buffer,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Ty::Char => "char",
            Ty::I8 => "i8",
            Ty::U8 => "u8",
            Ty::I16 => "i16",
            Ty::U16 => "u16",
            Ty::I32 => "i32",
            Ty::U32 => "u32",
            Ty::I64 => "i64",
            Ty::U64 => "u64",
            Ty::F64 => "f64",
            Ty::F32 => "f32",
            Ty::Bool => "bool",
            Ty::Ptr => "ptr",
            Ty::Void => "void",
            Ty::CString => "cstring",
            Ty::I64Fast => "i64_fast",
            Ty::U64Fast => "u64_fast",
            Ty::Function => "function",
            Ty::Buffer => "buffer",
        }
    }

    fn ffi(self) -> Type {
        match self {
            Ty::Char | Ty::I8 => Type::i8(),
            Ty::U8 | Ty::Bool => Type::u8(),
            Ty::I16 => Type::i16(),
            Ty::U16 => Type::u16(),
            Ty::I32 => Type::i32(),
            Ty::U32 => Type::u32(),
            Ty::I64 | Ty::I64Fast => Type::i64(),
            Ty::U64 | Ty::U64Fast => Type::u64(),
            Ty::F64 => Type::f64(),
            Ty::F32 => Type::f32(),
            Ty::Ptr | Ty::CString | Ty::Function | Ty::Buffer => Type::pointer(),
            Ty::Void => Type::void(),
        }
    }
}

/// One argument or result, in the bytes libffi reads or writes. Every field starts at the same
/// address, and every target this is built for is little-endian, so a small integer written as
/// `u` reads back from its own field.
#[repr(C)]
#[derive(Clone, Copy)]
union Slot {
    u: u64,
    i: i64,
    f: f32,
    d: f64,
    p: *mut c_void,
}

impl Slot {
    const ZERO: Slot = Slot { u: 0 };
}

/// A signature, checked once when it is bound.
struct Signature {
    args: Vec<Ty>,
    returns: Ty,
    cif: Cif,
}

fn signature(scope: &mut Scope<'_>, args: &[f64], returns: f64) -> Result<Signature, RuntimeError> {
    let mut types = Vec::with_capacity(args.len());
    for (index, code) in args.iter().enumerate() {
        match Ty::from_code(*code) {
            Some(Ty::Void) => {
                return Err(super::throw(scope, &format!("argument {index} cannot be void")));
            }
            Some(ty) => types.push(ty),
            None => {
                return Err(super::throw(scope, &format!("argument {index}: unknown FFI type {code}")));
            }
        }
    }
    let Some(result) = Ty::from_code(returns) else {
        return Err(super::throw(scope, &format!("unknown FFI return type {returns}")));
    };
    if result == Ty::Buffer {
        return Err(super::throw(scope, "buffer is an argument type, not a return type"));
    }
    let cif = Cif::new(types.iter().map(|ty| ty.ffi()), result.ffi());
    Ok(Signature { args: types, returns: result, cif })
}

// ---- the thread the engine lives on --------------------------------------------------------------

/// An FFI call in progress on this thread: the scope a callback runs JS in, and the exception a
/// callback threw, to be rethrown when C returns.
struct Frame {
    scope: *mut (),
    thrown: Option<RuntimeError>,
}

thread_local! {
    static FRAMES: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
}

/// Pops the frame its call pushed, whichever way the call ends.
struct FrameGuard;

impl FrameGuard {
    fn push(scope: &mut Scope<'_>) -> FrameGuard {
        let scope = scope as *mut Scope<'_> as *mut ();
        FRAMES.with(|frames| frames.borrow_mut().push(Frame { scope, thrown: None }));
        FrameGuard
    }

    fn take_thrown(&self) -> Option<RuntimeError> {
        FRAMES.with(|frames| frames.borrow_mut().last_mut().and_then(|frame| frame.thrown.take()))
    }
}

impl Drop for FrameGuard {
    fn drop(&mut self) {
        FRAMES.with(|frames| {
            frames.borrow_mut().pop();
        });
    }
}

// ---- values in and out -----------------------------------------------------------------------------

/// The largest integer a double holds exactly.
const SAFE: f64 = 9_007_199_254_740_991.0;

fn bigint_value(big: &JsBigInt) -> Option<i128> {
    big.to_string_radix(10).ok()?.parse::<i128>().ok()
}

/// An integer argument: a number is truncated, a BigInt taken as is; both wrap to the C type's
/// width the way a typed array's element does.
fn integer(scope: &mut Scope<'_>, value: &Value, ty: Ty, index: usize) -> Result<i128, RuntimeError> {
    let wide = matches!(ty, Ty::I64 | Ty::U64 | Ty::I64Fast | Ty::U64Fast);
    match value {
        Value::Int(number) => Ok(i128::from(*number)),
        Value::Float(number) if number.is_finite() => Ok(number.trunc() as i128),
        Value::Float(_) => Ok(0),
        Value::Bool(flag) => Ok(i128::from(*flag)),
        Value::BigInt(big) if wide => bigint_value(big).ok_or_else(|| {
            super::throw(scope, &format!("argument {index}: BigInt out of range for {}", ty.name()))
        }),
        other => Err(mismatch(scope, other, ty, index)),
    }
}

fn describe(value: &Value) -> &'static str {
    match value {
        Value::Undefined => "undefined",
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Int(_) | Value::Float(_) => "a number",
        Value::BigInt(_) => "a BigInt",
        Value::String(_) => "a string",
        Value::Symbol(_) => "a symbol",
        Value::Object(_) => "an object",
    }
}

fn mismatch(scope: &mut Scope<'_>, value: &Value, ty: Ty, index: usize) -> RuntimeError {
    let expected = match ty {
        Ty::I64 | Ty::U64 | Ty::I64Fast | Ty::U64Fast => "a number or a BigInt",
        Ty::F32 | Ty::F64 | Ty::Char | Ty::I8 | Ty::U8 | Ty::I16 | Ty::U16 | Ty::I32 | Ty::U32 => {
            "a number"
        }
        Ty::Bool => "a boolean",
        Ty::Ptr => "a pointer (a number, a BigInt, null, a TypedArray, an ArrayBuffer or a DataView)",
        Ty::CString => "a string or a pointer",
        Ty::Function => "a JSCallback, a function pointer or null",
        Ty::Buffer => "a TypedArray or a DataView",
        Ty::Void => "nothing",
    };
    super::throw(
        scope,
        &format!("argument {index} ({}) must be {expected}, got {}", ty.name(), describe(value)),
    )
}

fn key(name: &'static str) -> PropertyKey {
    PropertyKey::from_js_string(JsString::from_static(name))
}

/// The first byte of an ArrayBuffer's storage. The engine keeps an ArrayBuffer's bytes where they
/// were allocated until the buffer is resized, detached or collected.
fn buffer_base(scope: &mut Scope<'_>, buffer: &ObjectRef) -> Result<Option<usize>, RuntimeError> {
    if scope.array_buffer_len(buffer)?.is_none() {
        return Ok(None);
    }
    let base = scope.with_array_buffer_bytes(buffer, |bytes| bytes.as_ptr() as usize)?;
    Ok(Some(base))
}

/// The address a view (TypedArray or DataView) or an ArrayBuffer starts at.
fn view_address(scope: &mut Scope<'_>, object: &ObjectRef) -> Result<Option<usize>, RuntimeError> {
    if let Some(view) = scope.typed_array_view(object)? {
        if view.length.is_none() {
            return Ok(None);
        }
        return Ok(buffer_base(scope, &view.buffer)?.map(|base| base + view.byte_offset));
    }
    if let Some(base) = buffer_base(scope, object)? {
        return Ok(Some(base));
    }
    // A DataView: the engine's view API covers typed arrays, so its buffer and offset are read.
    if let Value::Object(buffer) = scope.get_property(object, &key("buffer"))?
        && let Some(base) = buffer_base(scope, &buffer)?
    {
        let offset = match scope.get_property(object, &key("byteOffset"))? {
            Value::Int(number) if number >= 0 => number as usize,
            Value::Float(number) if number >= 0.0 => number as usize,
            _ => 0,
        };
        return Ok(Some(base + offset));
    }
    Ok(None)
}

/// A pointer from JS: a number, a BigInt, null, a view or buffer, or an object with a `ptr`
/// (a JSCallback, a CString). `None` is "not a pointer".
fn address(scope: &mut Scope<'_>, value: &Value, depth: u8) -> Result<Option<usize>, RuntimeError> {
    Ok(match value {
        Value::Null => Some(0),
        Value::Int(number) if *number >= 0 => Some(*number as usize),
        Value::Float(number) if *number >= 0.0 && number.fract() == 0.0 && *number <= SAFE => {
            Some(*number as usize)
        }
        Value::BigInt(big) => bigint_value(big)
            .filter(|wide| *wide >= 0 && *wide <= i128::from(u64::MAX))
            .map(|wide| wide as usize),
        Value::Object(object) => {
            if let Some(found) = view_address(scope, object)? {
                return Ok(Some(found));
            }
            if depth > 0 {
                return Ok(None);
            }
            let inner = scope.get_property(object, &key("ptr"))?;
            match inner {
                Value::Undefined => None,
                // A closed JSCallback: refusing beats handing C a null function pointer.
                Value::Null => return Err(super::throw(scope, "this JSCallback is closed")),
                inner => address(scope, &inner, depth + 1)?,
            }
        }
        _ => None,
    })
}

/// Converts one JS argument into the bytes C reads. A string passed as a cstring is copied into
/// `keep`, which lives until the call returns.
fn to_slot(
    scope: &mut Scope<'_>,
    value: &Value,
    ty: Ty,
    index: usize,
    keep: &mut Vec<CString>,
) -> Result<Slot, RuntimeError> {
    Ok(match ty {
        Ty::Char | Ty::I8 | Ty::U8 | Ty::I16 | Ty::U16 | Ty::I32 | Ty::U32 => {
            // A wider write than the type: libffi reads only the type's width, from the start.
            Slot { u: integer(scope, value, ty, index)? as u64 }
        }
        Ty::I64 | Ty::U64 | Ty::I64Fast | Ty::U64Fast => {
            Slot { u: integer(scope, value, ty, index)? as u64 }
        }
        Ty::F32 | Ty::F64 => {
            let number = match value {
                Value::Int(number) => f64::from(*number),
                Value::Float(number) => *number,
                other => return Err(mismatch(scope, other, ty, index)),
            };
            if ty == Ty::F32 { Slot { f: number as f32 } } else { Slot { d: number } }
        }
        Ty::Bool => match value {
            Value::Bool(flag) => Slot { u: u64::from(*flag) },
            Value::Int(number) => Slot { u: u64::from(*number != 0) },
            Value::Float(number) => Slot { u: u64::from(*number != 0.0) },
            other => return Err(mismatch(scope, other, ty, index)),
        },
        Ty::CString => {
            if let Value::String(text) = value {
                let text = text.to_utf8_lossy();
                let Ok(owned) = CString::new(text) else {
                    return Err(super::throw(
                        scope,
                        &format!("argument {index} (cstring) contains a NUL byte"),
                    ));
                };
                let pointer = owned.as_ptr() as *mut c_void;
                keep.push(owned);
                Slot { p: pointer }
            } else {
                match address(scope, value, 0)? {
                    Some(found) => Slot { p: found as *mut c_void },
                    None => return Err(mismatch(scope, value, ty, index)),
                }
            }
        }
        Ty::Buffer => match value {
            Value::Object(object) => match view_address(scope, object)? {
                Some(found) => Slot { p: found as *mut c_void },
                None => return Err(mismatch(scope, value, ty, index)),
            },
            other => return Err(mismatch(scope, other, ty, index)),
        },
        Ty::Ptr | Ty::Function => match address(scope, value, 0)? {
            Some(found) => Slot { p: found as *mut c_void },
            None => return Err(mismatch(scope, value, ty, index)),
        },
        Ty::Void => Slot::ZERO,
    })
}

fn bigint(number: impl Into<JsBigInt>) -> Value {
    Value::BigInt(number.into())
}

/// A 64-bit integer the `_fast` way: a number when it is exact as one, a BigInt otherwise.
fn fast(wide: i128) -> Value {
    if (wide as f64).abs() <= SAFE {
        Value::Float(wide as f64)
    } else {
        Value::BigInt(JsBigInt::from(wide))
    }
}

fn pointer_value(pointer: usize) -> Value {
    if pointer == 0 { Value::Null } else { Value::Float(pointer as f64) }
}

/// A NUL-terminated string at `pointer`, decoded as UTF-8 (invalid bytes replaced).
///
/// # Safety
///
/// `pointer` is the caller's: nothing can check it.
unsafe fn c_string(pointer: *const u8, length: Option<usize>) -> String {
    let bytes = match length {
        Some(length) => unsafe { std::slice::from_raw_parts(pointer, length) },
        None => unsafe { std::ffi::CStr::from_ptr(pointer.cast()) }.to_bytes(),
    };
    String::from_utf8_lossy(bytes).into_owned()
}

/// The JS value of a result (or of a callback's argument) C left in `slot`.
fn from_slot(slot: Slot, ty: Ty) -> Result<Value, RuntimeError> {
    // SAFETY: every field is plain old data, and the one read is the one `ty` says was written.
    unsafe {
        Ok(match ty {
            Ty::Void => Value::Undefined,
            Ty::Char | Ty::I8 => Value::Int(i32::from(slot.u as u8 as i8)),
            Ty::U8 => Value::Int(i32::from(slot.u as u8)),
            Ty::I16 => Value::Int(i32::from(slot.u as u16 as i16)),
            Ty::U16 => Value::Int(i32::from(slot.u as u16)),
            Ty::I32 => Value::Int(slot.u as u32 as i32),
            Ty::U32 => Value::Float(f64::from(slot.u as u32)),
            Ty::Bool => Value::Bool(slot.u as u8 != 0),
            Ty::I64 => bigint(slot.i),
            Ty::U64 => bigint(slot.u),
            Ty::I64Fast => fast(i128::from(slot.i)),
            Ty::U64Fast => fast(i128::from(slot.u)),
            Ty::F32 => Value::Float(f64::from(slot.f)),
            Ty::F64 => Value::Float(slot.d),
            Ty::Ptr | Ty::Function | Ty::Buffer => pointer_value(slot.p as usize),
            Ty::CString => {
                if slot.p.is_null() {
                    Value::Null
                } else {
                    let text = c_string(slot.p as *const u8, None);
                    Value::String(
                        JsString::try_from_utf8(&text)
                            .map_err(|error| RuntimeError::Internal(error.to_string()))?,
                    )
                }
            }
        })
    }
}

/// `new Error(message)`: what a failure that is not the caller's type mistake throws.
fn error(scope: &mut Scope<'_>, message: &str) -> RuntimeError {
    let build = |scope: &mut Scope<'_>| -> Result<RuntimeError, RuntimeError> {
        let global = scope.global_object()?;
        let constructor = scope.get_property(&global, &key("Error"))?;
        let Value::Object(constructor) = constructor else {
            return Ok(super::throw(scope, message));
        };
        let Some(constructor) = scope.as_callable(&constructor)? else {
            return Ok(super::throw(scope, message));
        };
        let message = Value::String(JsString::try_from_utf8(message)?);
        Ok(RuntimeError::Exception(scope.construct(&constructor, &[message])?))
    };
    match build(scope) {
        Ok(error) | Err(error) => error,
    }
}

// ---- libraries and calls ---------------------------------------------------------------------------

/// A library opened by `dlopen`, or the handle-less set `linkSymbols` makes. `open` is shared with
/// every function bound to it, so a call after `close()` is refused instead of jumping into an
/// unmapped library.
struct Library {
    handle: Option<Handle>,
    open: Rc<Cell<bool>>,
}

/// Where a library's symbols are looked up.
enum Handle {
    Loaded(libloading::Library),
    /// Code `cc()` compiled; freed when the library is closed.
    #[cfg(xmas_tcc)]
    Compiled(cc::Compiled),
}

impl Handle {
    fn symbol(&self, name: &str) -> Result<usize, String> {
        match self {
            // SAFETY: the address is only ever called through a signature the user declared.
            Handle::Loaded(library) => unsafe { library.get::<*const c_void>(name.as_bytes()) }
                .map(|symbol| *symbol as usize)
                .map_err(|failure| failure.to_string()),
            #[cfg(xmas_tcc)]
            Handle::Compiled(compiled) => compiled
                .symbol(name)
                .ok_or_else(|| "it is not defined by the compiled source".to_string()),
        }
    }
}

#[cfg(xmas_tcc)]
#[path = "ffi_cc.rs"]
mod cc;

struct Callback {
    // Declared first, so the closure goes before the data it points at.
    _closure: Closure<'static>,
    data: *mut CallbackData,
    /// A threadsafe callback's mailbox and its listener on the realm's loop.
    posted: Option<(Mailbox, u64, Pending)>,
}

impl Drop for Callback {
    fn drop(&mut self) {
        if let Some((mailbox, listener, pending)) = self.posted.take() {
            mailbox.close();
            pending.detach(listener);
        }
        // SAFETY: `data` came from Box::into_raw in __ffi_callback and only this drop frees it.
        drop(unsafe { Box::from_raw(self.data) });
    }
}

/// What a closure's trampoline is handed: the JS function and its signature.
struct CallbackData {
    function: CallableRef,
    args: Vec<Ty>,
    returns: Ty,
    thread: ThreadId,
    /// Set for a threadsafe callback: where a call that cannot run JS where it is goes instead.
    mailbox: Option<Mailbox>,
}

// SAFETY: another thread touches only `args`, `returns`, `thread` and `mailbox` (all Send + Sync,
// the mailbox behind its own lock). `function` is read only on the JS thread, after the trampoline
// has checked that it is on it.
unsafe impl Sync for CallbackData {}

/// One argument of a call posted to the JS thread: what C passed, copied out before it returns.
enum Owned {
    Slot(u64),
    /// A cstring argument: the text, read while the pointer is still the caller's.
    Text(Option<String>),
}

/// A threadsafe callback's call, on its way to the JS thread.
struct Posted(Vec<Owned>);

/// The value of argument `ty` at `pointer`, as libffi hands a closure its arguments.
///
/// # Safety
///
/// `pointer` points at a value of type `ty`.
unsafe fn read_arg(pointer: *const c_void, ty: Ty) -> Slot {
    unsafe {
        match ty {
            Ty::Char | Ty::I8 | Ty::U8 | Ty::Bool => Slot { u: u64::from(*(pointer as *const u8)) },
            Ty::I16 | Ty::U16 => Slot { u: u64::from((pointer as *const u16).read_unaligned()) },
            Ty::I32 | Ty::U32 => Slot { u: u64::from((pointer as *const u32).read_unaligned()) },
            Ty::F32 => Slot { f: (pointer as *const f32).read_unaligned() },
            Ty::F64 => Slot { d: (pointer as *const f64).read_unaligned() },
            Ty::Void => Slot::ZERO,
            _ => Slot { u: (pointer as *const u64).read_unaligned() },
        }
    }
}

/// A threadsafe callback called where it cannot run: its arguments go to the JS thread, and C gets
/// zero back at once.
///
/// # Safety
///
/// `args` is libffi's argument array for `data`'s signature.
unsafe fn post(mailbox: &Mailbox, data: &CallbackData, args: *const *const c_void) {
    let mut owned = Vec::with_capacity(data.args.len());
    for (index, ty) in data.args.iter().enumerate() {
        let slot = unsafe { read_arg(*args.add(index), *ty) };
        owned.push(match ty {
            Ty::CString => {
                // SAFETY: a cstring argument is a NUL-terminated string or NULL, the caller's until
                // this returns.
                let pointer = unsafe { slot.p };
                Owned::Text((!pointer.is_null()).then(|| unsafe { c_string(pointer as *const u8, None) }))
            }
            // SAFETY: every Slot field is plain data; `u` reads all of it.
            _ => Owned::Slot(unsafe { slot.u }),
        });
    }
    mailbox.post(Box::new(Posted(owned)));
}

#[derive(Default)]
struct State {
    next: u32,
    libraries: HashMap<u32, Library>,
    callbacks: HashMap<u32, Callback>,
}

impl State {
    fn id(&mut self) -> u32 {
        self.next += 1;
        self.next
    }
}

type Shared = Rc<RefCell<State>>;

fn fail(message: &str) -> ! {
    eprintln!("xmas:ffi: {message}; aborting");
    std::process::abort()
}

/// The C side of every JSCallback.
unsafe extern "C" fn trampoline(
    _cif: &ffi_cif,
    result: &mut u64,
    args: *const *const c_void,
    data: &CallbackData,
) {
    // The answer C reads if the function cannot give one.
    *result = 0;
    let on_js_thread = std::thread::current().id() == data.thread;
    if !on_js_thread {
        match &data.mailbox {
            // SAFETY: libffi's arguments for this closure's cif.
            Some(mailbox) => return unsafe { post(mailbox, data, args) },
            None => fail(
                "a JSCallback was called from a thread other than the JS thread. A JSCallback \
                 made without threadsafe: true runs only on the JS thread, during an FFI call",
            ),
        }
    }
    let frame = FRAMES.with(|frames| {
        frames
            .borrow()
            .last()
            .map(|frame| (frame.scope, frame.thrown.is_some()))
    });
    let Some((scope, already_thrown)) = frame else {
        match &data.mailbox {
            // SAFETY: as above.
            Some(mailbox) => return unsafe { post(mailbox, data, args) },
            None => fail(
                "a JSCallback was called on the JS thread while no FFI call was running. A \
                 JSCallback made without threadsafe: true can run only while C code called \
                 through xmas:ffi is on the stack",
            ),
        }
    };
    if already_thrown {
        return;
    }
    // SAFETY: the frame's scope is the one its FFI call holds, borrowed by nothing while C runs,
    // and the frame is popped before that call returns.
    let scope = unsafe { &mut *(scope as *mut Scope<'static>) };
    let outcome = (|| -> Result<(), RuntimeError> {
        let mut values = Vec::with_capacity(data.args.len());
        for (index, ty) in data.args.iter().enumerate() {
            // SAFETY: libffi hands one pointer per argument of the closure's cif, each to a value
            // of that argument's type.
            let slot = unsafe { read_arg(*args.add(index), *ty) };
            values.push(from_slot(slot, *ty)?);
        }
        let returned = scope.call(&data.function, Value::Undefined, &values)?;
        let mut keep = Vec::new();
        let slot = match data.returns {
            Ty::Void => return Ok(()),
            // A string would be freed when this returns, so a cstring result must be a pointer.
            Ty::CString if matches!(returned, Value::String(_)) => {
                return Err(super::throw(
                    scope,
                    "a JSCallback returning cstring must return a pointer, not a string",
                ));
            }
            ty => to_slot(scope, &returned, ty, 0, &mut keep)?,
        };
        // SAFETY: libffi gives a result buffer of at least ffi_arg (8 bytes here) for any return
        // type; small integers are returned widened to it.
        unsafe {
            match data.returns {
                Ty::F32 => *(result as *mut u64 as *mut f32) = slot.f,
                Ty::F64 => *(result as *mut u64 as *mut f64) = slot.d,
                Ty::Char | Ty::I8 => *result = i64::from(slot.u as u8 as i8) as u64,
                Ty::I16 => *result = i64::from(slot.u as u16 as i16) as u64,
                Ty::I32 => *result = i64::from(slot.u as u32 as i32) as u64,
                Ty::U8 | Ty::Bool => *result = u64::from(slot.u as u8),
                Ty::U16 => *result = u64::from(slot.u as u16),
                Ty::U32 => *result = u64::from(slot.u as u32),
                _ => *result = slot.u,
            }
        }
        Ok(())
    })();
    if let Err(thrown) = outcome {
        FRAMES.with(|frames| {
            if let Some(frame) = frames.borrow_mut().last_mut() {
                frame.thrown = Some(thrown);
            }
        });
    }
}

/// Runs a threadsafe callback's posted calls on the JS thread. What it returns has nowhere to go;
/// what it throws is reported, as a timer's is.
fn deliver(function: CallableRef, args: Vec<Ty>, console: Console) -> Deliver {
    Box::new(move |context: &mut Context, letter: Letter| {
        let Ok(posted) = letter.downcast::<Posted>() else { return };
        let outcome = (|| -> Result<(), RuntimeError> {
            let mut values = Vec::with_capacity(args.len());
            for (owned, ty) in posted.0.into_iter().zip(args.iter()) {
                values.push(match owned {
                    Owned::Slot(bits) => from_slot(Slot { u: bits }, *ty)?,
                    Owned::Text(None) => Value::Null,
                    Owned::Text(Some(text)) => Value::String(JsString::try_from_utf8(&text)?),
                });
            }
            context.call(&function, Value::Undefined, &values)?;
            Ok(())
        })();
        if let Err(error) = outcome {
            console.line(Level::Error, &format!("threadsafe JSCallback threw: {error}"));
        }
    })
}

fn number_arg(scope: &mut Scope<'_>, index: usize) -> f64 {
    match scope.arg(index) {
        Value::Int(number) => f64::from(number),
        Value::Float(number) => number,
        _ => f64::NAN,
    }
}

fn pointer_arg(scope: &mut Scope<'_>, index: usize, what: &str) -> Result<usize, RuntimeError> {
    let value = scope.arg(index);
    match address(scope, &value, 0)? {
        Some(0) | None => Err(super::throw(scope, &format!("{what} must be a non-null pointer"))),
        Some(found) => Ok(found),
    }
}

fn offset_arg(scope: &mut Scope<'_>, index: usize) -> Result<usize, RuntimeError> {
    let number = number_arg(scope, index);
    if matches!(scope.arg(index), Value::Undefined) {
        return Ok(0);
    }
    if !(0.0..=SAFE).contains(&number) || number.fract() != 0.0 {
        return Err(super::throw(scope, "byteOffset must be a non-negative integer"));
    }
    Ok(number as usize)
}

/// A length argument: `None` when undefined (or negative, which the prelude passes for "none").
fn length_arg(scope: &mut Scope<'_>, index: usize) -> Result<Option<usize>, RuntimeError> {
    if matches!(scope.arg(index), Value::Undefined | Value::Null) {
        return Ok(None);
    }
    let number = number_arg(scope, index);
    if number.is_nan() || number.fract() != 0.0 || number > SAFE {
        return Err(super::throw(scope, "byteLength must be a non-negative integer"));
    }
    Ok((number >= 0.0).then_some(number as usize))
}

/// Calls a C function C-side: the deallocator `toArrayBuffer` was given.
struct Deallocator {
    base: usize,
    function: usize,
    context: usize,
}

impl Drop for Deallocator {
    fn drop(&mut self) {
        if self.function != 0 {
            // SAFETY: the caller of toArrayBuffer named this as a
            // `void (*)(void *bytes, void *context)`.
            let function: unsafe extern "C" fn(*mut c_void, *mut c_void) =
                unsafe { std::mem::transmute(self.function) };
            unsafe { function(self.base as *mut c_void, self.context as *mut c_void) };
        }
    }
}

fn define(
    driver: &mut Driver,
    global: &ObjectRef,
    name: &str,
    length: u32,
    function: impl quickjs_oxide::engine::api::core::HostFunction<quickjs_oxide::engine::api::core::Raw>,
) -> Result<(), String> {
    driver
        .context()
        .define_function(global, name, length, function)
        .map(|_| ())
        .map_err(|error| format!("{name}: {error}"))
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
            // SAFETY: loading a library runs its initialisers; that is what dlopen is asked for.
            let opened = match &path {
                Value::Null | Value::Undefined => this_process(),
                Value::String(text) => unsafe { libloading::Library::new(text.to_utf8_lossy()) },
                _ => return Err(super::throw(scope, "dlopen: path must be a string")),
            };
            match opened {
                Ok(handle) => {
                    let mut state = state.borrow_mut();
                    let id = state.id();
                    state.libraries.insert(
                        id,
                        Library { handle: Some(Handle::Loaded(handle)), open: Rc::new(Cell::new(true)) },
                    );
                    Ok(Value::Float(f64::from(id)))
                }
                Err(failure) => Ok(Value::String(JsString::try_from_utf8(&format!(
                    "dlopen failed: {failure}"
                ))?)),
            }
        })?;
    }

    #[cfg(xmas_tcc)]
    {
        let state = state.clone();
        define(driver, &global, "__ffi_cc", 4, move |scope: &mut Scope<'_>| {
            let strings = |scope: &mut Scope<'_>, index: usize| -> Result<Vec<String>, RuntimeError> {
                let value = scope.arg(index);
                quickjs_oxide::engine::api::core::FromJs::from_js(scope, value)
            };
            let sources = strings(scope, 0)?;
            let includes = strings(scope, 1)?;
            let pairs = strings(scope, 2)?;
            let flags = strings(scope, 3)?;
            let defines = pairs.chunks(2).map(|pair| (pair[0].clone(), pair.get(1).cloned().unwrap_or_default())).collect();
            let request = cc::Request { sources, includes, defines, flags };
            match cc::compile(&request) {
                Ok(compiled) => {
                    let mut state = state.borrow_mut();
                    let id = state.id();
                    state.libraries.insert(
                        id,
                        Library { handle: Some(Handle::Compiled(compiled)), open: Rc::new(Cell::new(true)) },
                    );
                    Ok(Value::Float(f64::from(id)))
                }
                Err(message) => Ok(Value::String(JsString::try_from_utf8(&message)?)),
            }
        })?;
    }

    {
        let state = state.clone();
        define(driver, &global, "__ffi_link", 0, move |_: &mut Scope<'_>| {
            let mut state = state.borrow_mut();
            let id = state.id();
            state
                .libraries
                .insert(id, Library { handle: None, open: Rc::new(Cell::new(true)) });
            Ok::<Value, RuntimeError>(Value::Float(f64::from(id)))
        })?;
    }

    {
        let state = state.clone();
        define(driver, &global, "__ffi_symbol", 2, move |scope: &mut Scope<'_>| {
            let id = number_arg(scope, 0) as u32;
            let name = scope.arg(1);
            let Value::String(name) = name else {
                return Err(super::throw(scope, "a symbol name must be a string"));
            };
            let name = name.to_utf8_lossy();
            let state = state.borrow();
            let Some(handle) = state.libraries.get(&id).and_then(|library| library.handle.as_ref())
            else {
                return Err(error(scope, "this library is closed"));
            };
            match handle.symbol(&name) {
                Ok(symbol) => Ok(Value::Float(symbol as f64)),
                Err(failure) => {
                    drop(state);
                    Err(error(scope, &format!("symbol \"{name}\" not found: {failure}")))
                }
            }
        })?;
    }

    {
        let state = state.clone();
        define(driver, &global, "__ffi_close", 1, move |scope: &mut Scope<'_>| {
            let id = number_arg(scope, 0) as u32;
            let removed = state.borrow_mut().libraries.remove(&id);
            if let Some(library) = removed {
                library.open.set(false);
                drop(library.handle);
            }
            Ok::<Value, RuntimeError>(Value::Undefined)
        })?;
    }

    {
        let state = state.clone();
        define(driver, &global, "__ffi_bind", 5, move |scope: &mut Scope<'_>| {
            let id = number_arg(scope, 0) as u32;
            let target = pointer_arg(scope, 1, "a symbol's ptr")?;
            let name = match scope.arg(2) {
                Value::String(text) => text.to_utf8_lossy(),
                _ => String::new(),
            };
            let list = scope.arg(3);
            let args: Vec<f64> = quickjs_oxide::engine::api::core::FromJs::from_js(scope, list)?;
            let returns = number_arg(scope, 4);
            let signature = Rc::new(signature(scope, &args, returns)?);
            let Some(open) = state.borrow().libraries.get(&id).map(|library| library.open.clone())
            else {
                return Err(error(scope, "this library is closed"));
            };
            let label = name.clone();
            let function = scope.new_function(
                FunctionOptions::new(&name).length(args.len() as u32),
                move |scope: &mut Scope<'_>| call(scope, &label, target, &signature, &open),
            )?;
            Ok(Value::from(function))
        })?;
    }

    {
        let state = state.clone();
        let pending = driver.host.pending.clone();
        let console = driver.host.console.clone();
        define(driver, &global, "__ffi_callback", 4, move |scope: &mut Scope<'_>| {
            let function = scope.arg(0);
            let function: CallableRef = quickjs_oxide::engine::api::core::FromJs::from_js(scope, function)
                .map_err(|_| super::throw(scope, "JSCallback needs a function"))?;
            let list = scope.arg(1);
            let args: Vec<f64> = quickjs_oxide::engine::api::core::FromJs::from_js(scope, list)?;
            let returns = number_arg(scope, 2);
            let threadsafe = matches!(scope.arg(3), Value::Bool(true));
            let Signature { args, returns, cif } = signature(scope, &args, returns)?;
            if args.contains(&Ty::Buffer) {
                return Err(super::throw(scope, "a JSCallback cannot take a buffer argument; use ptr"));
            }
            let posted = threadsafe.then(|| {
                let mailbox = Mailbox::new();
                let listener = pending.attach(
                    &mailbox,
                    false,
                    deliver(function.clone(), args.clone(), console.clone()),
                );
                (mailbox, listener, pending.clone())
            });
            let data = Box::into_raw(Box::new(CallbackData {
                function,
                args,
                returns,
                thread: std::thread::current().id(),
                mailbox: posted.as_ref().map(|(mailbox, _, _)| mailbox.clone()),
            }));
            // SAFETY: `data` lives until the Callback holding this closure drops, after the closure.
            let closure = Closure::new(cif, trampoline, unsafe { &*data });
            let pointer = *closure.code_ptr() as usize;
            let mut state = state.borrow_mut();
            let id = state.id();
            state.callbacks.insert(id, Callback { _closure: closure, data, posted });
            drop(state);
            let pair = scope.new_array_from_values(vec![
                Value::Float(f64::from(id)),
                Value::Float(pointer as f64),
            ])?;
            Ok(Value::Object(pair))
        })?;
    }

    {
        let state = state.clone();
        define(driver, &global, "__ffi_callback_close", 1, move |scope: &mut Scope<'_>| {
            let id = number_arg(scope, 0) as u32;
            let removed = state.borrow_mut().callbacks.remove(&id);
            drop(removed);
            Ok::<Value, RuntimeError>(Value::Undefined)
        })?;
    }

    define(driver, &global, "__ffi_ptr", 1, |scope: &mut Scope<'_>| {
        let value = scope.arg(0);
        let found = match &value {
            Value::Object(object) => view_address(scope, object)?,
            _ => None,
        };
        match found {
            Some(found) => Ok(Value::Float(found as f64)),
            None => Err(super::throw(scope, "ptr() needs a TypedArray, an ArrayBuffer or a DataView")),
        }
    })?;

    define(driver, &global, "__ffi_to_array_buffer", 5, |scope: &mut Scope<'_>| {
        let base = pointer_arg(scope, 0, "toArrayBuffer's ptr")?;
        let offset = offset_arg(scope, 1)?;
        let start = base + offset;
        let length = match length_arg(scope, 2)? {
            Some(length) => length,
            // SAFETY: no length means a NUL-terminated pointer, as Bun reads it.
            None => unsafe { std::ffi::CStr::from_ptr(start as *const std::ffi::c_char) }.to_bytes().len(),
        };
        let context = {
            let value = scope.arg(3);
            address(scope, &value, 0)?.unwrap_or(0)
        };
        let function = {
            let value = scope.arg(4);
            match value {
                Value::Undefined | Value::Null => 0,
                value => match address(scope, &value, 0)? {
                    Some(found) => found,
                    None => return Err(super::throw(scope, "the deallocator must be a function pointer")),
                },
            }
        };
        let owner = Box::new(Deallocator { base: start, function, context });
        // SAFETY: the memory is the caller's, as in Bun: toArrayBuffer trusts the pointer and the
        // length it is given, and the owner frees nothing unless a deallocator was named.
        let buffer =
            unsafe { scope.new_array_buffer_over(start as *mut u8, length, length, 0, owner) }?;
        Ok(Value::Object(buffer))
    })?;

    define(driver, &global, "__ffi_read", 3, |scope: &mut Scope<'_>| {
        let code = number_arg(scope, 0);
        let base = pointer_arg(scope, 1, "read's ptr")?;
        let offset = offset_arg(scope, 2)?;
        let at = (base + offset) as *const u8;
        let Some(ty) = Ty::from_code(code) else {
            return Err(super::throw(scope, "unknown read type"));
        };
        // SAFETY: the pointer is the caller's, as in Bun.
        let slot = unsafe {
            match ty {
                Ty::I8 | Ty::U8 => Slot { u: u64::from(*at) },
                Ty::I16 | Ty::U16 => Slot { u: u64::from((at as *const u16).read_unaligned()) },
                Ty::I32 | Ty::U32 => Slot { u: u64::from((at as *const u32).read_unaligned()) },
                Ty::F32 => Slot { f: (at as *const f32).read_unaligned() },
                Ty::F64 => Slot { d: (at as *const f64).read_unaligned() },
                _ => Slot { u: (at as *const u64).read_unaligned() },
            }
        };
        match ty {
            // read.ptr and read.intptr: a number, 0 included.
            Ty::Ptr => Ok(Value::Float(unsafe { slot.u } as usize as f64)),
            Ty::I64Fast => Ok(Value::Float(unsafe { slot.i } as f64)),
            ty => from_slot(slot, ty),
        }
    })?;

    define(driver, &global, "__ffi_strlen", 2, |scope: &mut Scope<'_>| {
        let base = pointer_arg(scope, 0, "CString's ptr")?;
        let offset = offset_arg(scope, 1)?;
        // SAFETY: the pointer is the caller's.
        let length = unsafe { std::ffi::CStr::from_ptr((base + offset) as *const std::ffi::c_char) }
            .to_bytes()
            .len();
        Ok::<Value, RuntimeError>(Value::Float(length as f64))
    })?;

    define(driver, &global, "__ffi_cstring", 3, |scope: &mut Scope<'_>| {
        let base = pointer_arg(scope, 0, "CString's ptr")?;
        let offset = offset_arg(scope, 1)?;
        let length = length_arg(scope, 2)?;
        // SAFETY: the pointer is the caller's.
        let text = unsafe { c_string((base + offset) as *const u8, length) };
        Ok::<Value, RuntimeError>(Value::String(JsString::try_from_utf8(&text)?))
    })?;

    driver
        .context()
        .eval(&format!("globalThis.__ffi_platform = {};", super::quote(super::node_platform())))
        .map_err(|error| format!("ffi platform: {error}"))?;
    driver
        .context()
        .eval(PRELUDE)
        .map_err(|error| format!("ffi prelude: {error}"))?;
    let module = driver
        .context()
        .eval("globalThis.__ffi_module")
        .map_err(|error| format!("__ffi_module: {error}"))?;
    let names = [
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
        "cc",
        "default",
    ];
    let exports = super::collect(driver, &module, &names)?;
    super::define_name(driver, "xmas:ffi", exports)
}

/// `dlopen(null)`: the running program and what it already linked (libc among it).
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

/// A call through a bound symbol: check, convert, call, convert back.
fn call(
    scope: &mut Scope<'_>,
    name: &str,
    target: usize,
    signature: &Signature,
    open: &Cell<bool>,
) -> Result<Value, RuntimeError> {
    if !open.get() {
        return Err(error(scope, &format!("{name}: the library this symbol came from is closed")));
    }
    let count = scope.argc();
    if count != signature.args.len() {
        return Err(super::throw(
            scope,
            &format!("{name} expects {} argument(s), got {count}", signature.args.len()),
        ));
    }
    let mut keep = Vec::new();
    let mut slots = Vec::with_capacity(count);
    for (index, ty) in signature.args.iter().enumerate() {
        let value = scope.arg(index);
        slots.push(to_slot(scope, &value, *ty, index, &mut keep)?);
    }
    let args: Vec<Arg> = slots.iter().map(Arg::new).collect();
    let mut result = Slot::ZERO;
    let guard = FrameGuard::push(scope);
    // SAFETY: this is the FFI: the signature is the user's declaration of what lives at `target`.
    unsafe {
        let code = CodePtr::from_ptr(target as *const c_void);
        signature
            .cif
            .call_return_into(code, &args, libffi::middle::Ret::new(&mut result));
    }
    let thrown = guard.take_thrown();
    drop(guard);
    drop(keep);
    if let Some(thrown) = thrown {
        return Err(thrown);
    }
    from_slot(result, signature.returns)
}
