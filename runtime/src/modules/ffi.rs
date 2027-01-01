#![allow(unsafe_code)]

//! xmas:ffi: thin runtime dynamic library loader (dlopen/dlsym via libloading),
//! raw memory helpers, and zero-libffi C-to-JS JSCallback trampoline.
//!
//! Underlying C function pointer invocation delegates to Tachyon's built-in
//! "tachyon:unsafe" (tachyonUnsafe.bind), eliminating libffi / libffi-sys.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{CString, c_void};
use std::rc::Rc;
use std::sync::Mutex;
use std::thread::ThreadId;

use tachyon::engine::api::core::{
    CallableRef, Context, FromJs, FunctionOptions, Js, JsBigInt, JsString, ObjectRef, PropertyKey,
    RuntimeError, Scope, Value,
};

use crate::driver::Driver;
use crate::host::console::{Console, Level};
use crate::host::pending::{Deliver, Letter, Mailbox, Pending};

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

const SAFE: f64 = 9_007_199_254_740_991.0;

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
        if !code.is_finite() || code.fract() != 0.0 {
            return None;
        }
        Some(match code as i32 {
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

    fn is_float(self) -> bool {
        matches!(self, Ty::F32 | Ty::F64)
    }
}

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

// ---- active FFI call frame stack (for re-entering JS from C callbacks) ----

struct Frame {
    scope: *mut (),
    thrown: Option<RuntimeError>,
}

thread_local! {
    static FRAMES: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
}

struct FrameGuard;

impl FrameGuard {
    fn push(scope: &mut Scope<'_>) -> FrameGuard {
        let scope = scope as *mut Scope<'_> as *mut ();
        FRAMES.with(|frames| {
            frames.borrow_mut().push(Frame {
                scope,
                thrown: None,
            })
        });
        FrameGuard
    }

    fn take_thrown(&self) -> Option<RuntimeError> {
        FRAMES.with(|frames| frames.borrow_mut().last_mut().and_then(|f| f.thrown.take()))
    }
}

impl Drop for FrameGuard {
    fn drop(&mut self) {
        FRAMES.with(|frames| {
            frames.borrow_mut().pop();
        });
    }
}

// ---- value conversions ----

fn bigint_value(big: &JsBigInt) -> Option<i128> {
    big.to_string_radix(10).ok()?.parse::<i128>().ok()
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
        Ty::Ptr => {
            "a pointer (a number, a BigInt, null, a TypedArray, an ArrayBuffer or a DataView)"
        }
        Ty::CString => "a string or a pointer",
        Ty::Function => "a JSCallback, a function pointer or null",
        Ty::Buffer => "a TypedArray or a DataView",
        Ty::Void => "nothing",
    };
    super::throw(
        scope,
        &format!(
            "argument {index} ({}) must be {expected}, got {}",
            ty.name(),
            describe(value)
        ),
    )
}

fn integer(
    scope: &mut Scope<'_>,
    value: &Value,
    ty: Ty,
    index: usize,
) -> Result<i128, RuntimeError> {
    let wide = matches!(ty, Ty::I64 | Ty::U64 | Ty::I64Fast | Ty::U64Fast);
    match value {
        Value::Int(n) => Ok(i128::from(*n)),
        Value::Float(n) if n.is_finite() => Ok(n.trunc() as i128),
        Value::Float(_) => Ok(0),
        Value::Bool(flag) => Ok(i128::from(*flag)),
        Value::BigInt(big) if wide => bigint_value(big).ok_or_else(|| {
            super::throw(
                scope,
                &format!("argument {index}: BigInt out of range for {}", ty.name()),
            )
        }),
        other => Err(mismatch(scope, other, ty, index)),
    }
}

fn key(name: &'static str) -> PropertyKey {
    PropertyKey::from_js_string(JsString::from_static(name))
}

fn buffer_base(scope: &mut Scope<'_>, buffer: &ObjectRef) -> Result<Option<usize>, RuntimeError> {
    if scope.array_buffer_len(buffer)?.is_none() {
        return Ok(None);
    }
    let base = scope.with_array_buffer_bytes(buffer, |bytes| bytes.as_ptr() as usize)?;
    Ok(Some(base))
}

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
    if let Value::Object(buffer) = scope.get_property(object, &key("buffer"))?
        && let Some(base) = buffer_base(scope, &buffer)?
    {
        let offset = match scope.get_property(object, &key("byteOffset"))? {
            Value::Int(n) if n >= 0 => n as usize,
            Value::Float(n) if n >= 0.0 => n as usize,
            _ => 0,
        };
        return Ok(Some(base + offset));
    }
    Ok(None)
}

fn address(scope: &mut Scope<'_>, value: &Value, depth: u8) -> Result<Option<usize>, RuntimeError> {
    Ok(match value {
        Value::Null => Some(0),
        Value::Int(n) if *n >= 0 => Some(*n as usize),
        Value::Float(n) if *n >= 0.0 && n.fract() == 0.0 && *n <= SAFE => Some(*n as usize),
        Value::BigInt(big) => bigint_value(big)
            .filter(|w| *w >= 0 && *w <= i128::from(u64::MAX))
            .map(|w| w as usize),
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
                Value::Null => return Err(super::throw(scope, "this JSCallback is closed")),
                inner => address(scope, &inner, depth + 1)?,
            }
        }
        _ => None,
    })
}

fn to_slot(
    scope: &mut Scope<'_>,
    value: &Value,
    ty: Ty,
    index: usize,
    keep: &mut Vec<CString>,
) -> Result<Slot, RuntimeError> {
    Ok(match ty {
        Ty::Char | Ty::I8 | Ty::U8 | Ty::I16 | Ty::U16 | Ty::I32 | Ty::U32 => Slot {
            u: integer(scope, value, ty, index)? as u64,
        },
        Ty::I64 | Ty::U64 | Ty::I64Fast | Ty::U64Fast => Slot {
            u: integer(scope, value, ty, index)? as u64,
        },
        Ty::F32 | Ty::F64 => {
            let number = match value {
                Value::Int(n) => f64::from(*n),
                Value::Float(n) => *n,
                other => return Err(mismatch(scope, other, ty, index)),
            };
            if ty == Ty::F32 {
                Slot { f: number as f32 }
            } else {
                Slot { d: number }
            }
        }
        Ty::Bool => match value {
            Value::Bool(flag) => Slot {
                u: u64::from(*flag),
            },
            Value::Int(n) => Slot {
                u: u64::from(*n != 0),
            },
            Value::Float(n) => Slot {
                u: u64::from(*n != 0.0),
            },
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
                    Some(found) => Slot {
                        p: found as *mut c_void,
                    },
                    None => return Err(mismatch(scope, value, ty, index)),
                }
            }
        }
        Ty::Buffer => match value {
            Value::Object(object) => match view_address(scope, object)? {
                Some(found) => Slot {
                    p: found as *mut c_void,
                },
                None => return Err(mismatch(scope, value, ty, index)),
            },
            other => return Err(mismatch(scope, other, ty, index)),
        },
        Ty::Ptr | Ty::Function => match address(scope, value, 0)? {
            Some(found) => Slot {
                p: found as *mut c_void,
            },
            None => return Err(mismatch(scope, value, ty, index)),
        },
        Ty::Void => Slot::ZERO,
    })
}

fn bigint(number: impl Into<JsBigInt>) -> Value {
    Value::BigInt(number.into())
}

fn fast(wide: i128) -> Value {
    if (wide as f64).abs() <= SAFE {
        Value::Float(wide as f64)
    } else {
        Value::BigInt(JsBigInt::from(wide))
    }
}

fn pointer_value(pointer: usize) -> Value {
    if pointer == 0 {
        Value::Null
    } else {
        Value::Float(pointer as f64)
    }
}

unsafe fn c_string(pointer: *const u8, length: Option<usize>) -> String {
    let bytes = match length {
        Some(length) => unsafe { std::slice::from_raw_parts(pointer, length) },
        None => unsafe { std::ffi::CStr::from_ptr(pointer.cast()) }.to_bytes(),
    };
    String::from_utf8_lossy(bytes).into_owned()
}

fn from_slot(slot: Slot, ty: Ty) -> Result<Value, RuntimeError> {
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
                            .map_err(|e| RuntimeError::Internal(e.to_string()))?,
                    )
                }
            }
        })
    }
}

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
        Ok(RuntimeError::Exception(
            scope.construct(&constructor, &[message])?,
        ))
    };
    match build(scope) {
        Ok(err) | Err(err) => err,
    }
}

// ---- zero-libffi static x86_64 SysV C-to-JS callback trampoline pool ----

const MAX_CALLBACKS: usize = 64;

#[repr(C)]
struct CallbackRegs {
    gprs: [u64; 6],
    xmms: [u64; 8],
    stack_args: *const u64,
    ret_rax: u64,
    ret_xmm0: u64,
}

#[cfg(all(target_arch = "x86_64", unix))]
core::arch::global_asm!(
    ".text",
    ".globl xmas_ffi_tramp_common",
    "xmas_ffi_tramp_common:",
    "    push rbp",
    "    mov rbp, rsp",
    "    sub rsp, 144",
    "    mov qword ptr [rsp + 0], rdi",
    "    mov qword ptr [rsp + 8], rsi",
    "    mov qword ptr [rsp + 16], rdx",
    "    mov qword ptr [rsp + 24], rcx",
    "    mov qword ptr [rsp + 32], r8",
    "    mov qword ptr [rsp + 40], r9",
    "    movq qword ptr [rsp + 48], xmm0",
    "    movq qword ptr [rsp + 56], xmm1",
    "    movq qword ptr [rsp + 64], xmm2",
    "    movq qword ptr [rsp + 72], xmm3",
    "    movq qword ptr [rsp + 80], xmm4",
    "    movq qword ptr [rsp + 88], xmm5",
    "    movq qword ptr [rsp + 96], xmm6",
    "    movq qword ptr [rsp + 104], xmm7",
    "    lea rax, [rbp + 16]",
    "    mov qword ptr [rsp + 112], rax",
    "    xor eax, eax",
    "    mov qword ptr [rsp + 120], rax",
    "    mov qword ptr [rsp + 128], rax",
    "    mov edi, r10d",
    "    mov rsi, rsp",
    "    call {dispatch}",
    "    mov rax, qword ptr [rsp + 120]",
    "    movq xmm0, qword ptr [rsp + 128]",
    "    leave",
    "    ret",
    ".globl xmas_ffi_tramp_0\nxmas_ffi_tramp_0:\n    mov r10d, 0\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_1\nxmas_ffi_tramp_1:\n    mov r10d, 1\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_2\nxmas_ffi_tramp_2:\n    mov r10d, 2\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_3\nxmas_ffi_tramp_3:\n    mov r10d, 3\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_4\nxmas_ffi_tramp_4:\n    mov r10d, 4\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_5\nxmas_ffi_tramp_5:\n    mov r10d, 5\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_6\nxmas_ffi_tramp_6:\n    mov r10d, 6\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_7\nxmas_ffi_tramp_7:\n    mov r10d, 7\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_8\nxmas_ffi_tramp_8:\n    mov r10d, 8\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_9\nxmas_ffi_tramp_9:\n    mov r10d, 9\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_10\nxmas_ffi_tramp_10:\n    mov r10d, 10\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_11\nxmas_ffi_tramp_11:\n    mov r10d, 11\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_12\nxmas_ffi_tramp_12:\n    mov r10d, 12\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_13\nxmas_ffi_tramp_13:\n    mov r10d, 13\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_14\nxmas_ffi_tramp_14:\n    mov r10d, 14\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_15\nxmas_ffi_tramp_15:\n    mov r10d, 15\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_16\nxmas_ffi_tramp_16:\n    mov r10d, 16\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_17\nxmas_ffi_tramp_17:\n    mov r10d, 17\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_18\nxmas_ffi_tramp_18:\n    mov r10d, 18\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_19\nxmas_ffi_tramp_19:\n    mov r10d, 19\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_20\nxmas_ffi_tramp_20:\n    mov r10d, 20\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_21\nxmas_ffi_tramp_21:\n    mov r10d, 21\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_22\nxmas_ffi_tramp_22:\n    mov r10d, 22\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_23\nxmas_ffi_tramp_23:\n    mov r10d, 23\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_24\nxmas_ffi_tramp_24:\n    mov r10d, 24\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_25\nxmas_ffi_tramp_25:\n    mov r10d, 25\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_26\nxmas_ffi_tramp_26:\n    mov r10d, 26\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_27\nxmas_ffi_tramp_27:\n    mov r10d, 27\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_28\nxmas_ffi_tramp_28:\n    mov r10d, 28\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_29\nxmas_ffi_tramp_29:\n    mov r10d, 29\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_30\nxmas_ffi_tramp_30:\n    mov r10d, 30\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_31\nxmas_ffi_tramp_31:\n    mov r10d, 31\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_32\nxmas_ffi_tramp_32:\n    mov r10d, 32\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_33\nxmas_ffi_tramp_33:\n    mov r10d, 33\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_34\nxmas_ffi_tramp_34:\n    mov r10d, 34\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_35\nxmas_ffi_tramp_35:\n    mov r10d, 35\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_36\nxmas_ffi_tramp_36:\n    mov r10d, 36\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_37\nxmas_ffi_tramp_37:\n    mov r10d, 37\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_38\nxmas_ffi_tramp_38:\n    mov r10d, 38\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_39\nxmas_ffi_tramp_39:\n    mov r10d, 39\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_40\nxmas_ffi_tramp_40:\n    mov r10d, 40\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_41\nxmas_ffi_tramp_41:\n    mov r10d, 41\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_42\nxmas_ffi_tramp_42:\n    mov r10d, 42\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_43\nxmas_ffi_tramp_43:\n    mov r10d, 43\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_44\nxmas_ffi_tramp_44:\n    mov r10d, 44\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_45\nxmas_ffi_tramp_45:\n    mov r10d, 45\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_46\nxmas_ffi_tramp_46:\n    mov r10d, 46\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_47\nxmas_ffi_tramp_47:\n    mov r10d, 47\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_48\nxmas_ffi_tramp_48:\n    mov r10d, 48\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_49\nxmas_ffi_tramp_49:\n    mov r10d, 49\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_50\nxmas_ffi_tramp_50:\n    mov r10d, 50\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_51\nxmas_ffi_tramp_51:\n    mov r10d, 51\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_52\nxmas_ffi_tramp_52:\n    mov r10d, 52\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_53\nxmas_ffi_tramp_53:\n    mov r10d, 53\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_54\nxmas_ffi_tramp_54:\n    mov r10d, 54\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_55\nxmas_ffi_tramp_55:\n    mov r10d, 55\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_56\nxmas_ffi_tramp_56:\n    mov r10d, 56\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_57\nxmas_ffi_tramp_57:\n    mov r10d, 57\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_58\nxmas_ffi_tramp_58:\n    mov r10d, 58\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_59\nxmas_ffi_tramp_59:\n    mov r10d, 59\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_60\nxmas_ffi_tramp_60:\n    mov r10d, 60\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_61\nxmas_ffi_tramp_61:\n    mov r10d, 61\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_62\nxmas_ffi_tramp_62:\n    mov r10d, 62\n    jmp xmas_ffi_tramp_common",
    ".globl xmas_ffi_tramp_63\nxmas_ffi_tramp_63:\n    mov r10d, 63\n    jmp xmas_ffi_tramp_common",
    dispatch = sym xmas_ffi_callback_dispatch,
);

#[cfg(all(target_arch = "x86_64", unix))]
unsafe extern "C" {
    fn xmas_ffi_tramp_0();
    fn xmas_ffi_tramp_1();
    fn xmas_ffi_tramp_2();
    fn xmas_ffi_tramp_3();
    fn xmas_ffi_tramp_4();
    fn xmas_ffi_tramp_5();
    fn xmas_ffi_tramp_6();
    fn xmas_ffi_tramp_7();
    fn xmas_ffi_tramp_8();
    fn xmas_ffi_tramp_9();
    fn xmas_ffi_tramp_10();
    fn xmas_ffi_tramp_11();
    fn xmas_ffi_tramp_12();
    fn xmas_ffi_tramp_13();
    fn xmas_ffi_tramp_14();
    fn xmas_ffi_tramp_15();
    fn xmas_ffi_tramp_16();
    fn xmas_ffi_tramp_17();
    fn xmas_ffi_tramp_18();
    fn xmas_ffi_tramp_19();
    fn xmas_ffi_tramp_20();
    fn xmas_ffi_tramp_21();
    fn xmas_ffi_tramp_22();
    fn xmas_ffi_tramp_23();
    fn xmas_ffi_tramp_24();
    fn xmas_ffi_tramp_25();
    fn xmas_ffi_tramp_26();
    fn xmas_ffi_tramp_27();
    fn xmas_ffi_tramp_28();
    fn xmas_ffi_tramp_29();
    fn xmas_ffi_tramp_30();
    fn xmas_ffi_tramp_31();
    fn xmas_ffi_tramp_32();
    fn xmas_ffi_tramp_33();
    fn xmas_ffi_tramp_34();
    fn xmas_ffi_tramp_35();
    fn xmas_ffi_tramp_36();
    fn xmas_ffi_tramp_37();
    fn xmas_ffi_tramp_38();
    fn xmas_ffi_tramp_39();
    fn xmas_ffi_tramp_40();
    fn xmas_ffi_tramp_41();
    fn xmas_ffi_tramp_42();
    fn xmas_ffi_tramp_43();
    fn xmas_ffi_tramp_44();
    fn xmas_ffi_tramp_45();
    fn xmas_ffi_tramp_46();
    fn xmas_ffi_tramp_47();
    fn xmas_ffi_tramp_48();
    fn xmas_ffi_tramp_49();
    fn xmas_ffi_tramp_50();
    fn xmas_ffi_tramp_51();
    fn xmas_ffi_tramp_52();
    fn xmas_ffi_tramp_53();
    fn xmas_ffi_tramp_54();
    fn xmas_ffi_tramp_55();
    fn xmas_ffi_tramp_56();
    fn xmas_ffi_tramp_57();
    fn xmas_ffi_tramp_58();
    fn xmas_ffi_tramp_59();
    fn xmas_ffi_tramp_60();
    fn xmas_ffi_tramp_61();
    fn xmas_ffi_tramp_62();
    fn xmas_ffi_tramp_63();
}

#[cfg(all(target_arch = "x86_64", unix))]
fn trampoline_addr(slot: usize) -> usize {
    static TABLE: [unsafe extern "C" fn(); MAX_CALLBACKS] = [
        xmas_ffi_tramp_0,
        xmas_ffi_tramp_1,
        xmas_ffi_tramp_2,
        xmas_ffi_tramp_3,
        xmas_ffi_tramp_4,
        xmas_ffi_tramp_5,
        xmas_ffi_tramp_6,
        xmas_ffi_tramp_7,
        xmas_ffi_tramp_8,
        xmas_ffi_tramp_9,
        xmas_ffi_tramp_10,
        xmas_ffi_tramp_11,
        xmas_ffi_tramp_12,
        xmas_ffi_tramp_13,
        xmas_ffi_tramp_14,
        xmas_ffi_tramp_15,
        xmas_ffi_tramp_16,
        xmas_ffi_tramp_17,
        xmas_ffi_tramp_18,
        xmas_ffi_tramp_19,
        xmas_ffi_tramp_20,
        xmas_ffi_tramp_21,
        xmas_ffi_tramp_22,
        xmas_ffi_tramp_23,
        xmas_ffi_tramp_24,
        xmas_ffi_tramp_25,
        xmas_ffi_tramp_26,
        xmas_ffi_tramp_27,
        xmas_ffi_tramp_28,
        xmas_ffi_tramp_29,
        xmas_ffi_tramp_30,
        xmas_ffi_tramp_31,
        xmas_ffi_tramp_32,
        xmas_ffi_tramp_33,
        xmas_ffi_tramp_34,
        xmas_ffi_tramp_35,
        xmas_ffi_tramp_36,
        xmas_ffi_tramp_37,
        xmas_ffi_tramp_38,
        xmas_ffi_tramp_39,
        xmas_ffi_tramp_40,
        xmas_ffi_tramp_41,
        xmas_ffi_tramp_42,
        xmas_ffi_tramp_43,
        xmas_ffi_tramp_44,
        xmas_ffi_tramp_45,
        xmas_ffi_tramp_46,
        xmas_ffi_tramp_47,
        xmas_ffi_tramp_48,
        xmas_ffi_tramp_49,
        xmas_ffi_tramp_50,
        xmas_ffi_tramp_51,
        xmas_ffi_tramp_52,
        xmas_ffi_tramp_53,
        xmas_ffi_tramp_54,
        xmas_ffi_tramp_55,
        xmas_ffi_tramp_56,
        xmas_ffi_tramp_57,
        xmas_ffi_tramp_58,
        xmas_ffi_tramp_59,
        xmas_ffi_tramp_60,
        xmas_ffi_tramp_61,
        xmas_ffi_tramp_62,
        xmas_ffi_tramp_63,
    ];
    TABLE[slot] as usize
}

#[cfg(not(all(target_arch = "x86_64", unix)))]
fn trampoline_addr(_slot: usize) -> usize {
    0
}

struct CallbackSlotEntry(*const CallbackData);
unsafe impl Send for CallbackSlotEntry {}

static CALLBACK_SLOTS: Mutex<[Option<CallbackSlotEntry>; MAX_CALLBACKS]> =
    Mutex::new([const { None }; MAX_CALLBACKS]);

fn alloc_callback_slot(data: *const CallbackData) -> Option<(usize, usize)> {
    let mut table = CALLBACK_SLOTS.lock().unwrap();
    for (idx, entry) in table.iter_mut().enumerate() {
        if entry.is_none() {
            let addr = trampoline_addr(idx);
            if addr == 0 {
                return None;
            }
            *entry = Some(CallbackSlotEntry(data));
            return Some((idx, addr));
        }
    }
    None
}

fn free_callback_slot(slot: usize) {
    if slot < MAX_CALLBACKS {
        CALLBACK_SLOTS.lock().unwrap()[slot] = None;
    }
}

struct CallbackData {
    function: CallableRef,
    args: Vec<Ty>,
    returns: Ty,
    thread: ThreadId,
    mailbox: Option<Mailbox>,
}

unsafe impl Sync for CallbackData {}

enum Owned {
    Slot(u64),
    Text(Option<String>),
}

struct Posted(Vec<Owned>);

fn extract_sysv_args(regs: &CallbackRegs, tys: &[Ty]) -> Vec<Slot> {
    let mut gpr = 0usize;
    let mut xmm = 0usize;
    let mut stk = 0usize;
    let mut out = Vec::with_capacity(tys.len());
    for &ty in tys {
        let raw = if ty.is_float() {
            if xmm < 8 {
                let v = regs.xmms[xmm];
                xmm += 1;
                v
            } else {
                let v = unsafe { *regs.stack_args.add(stk) };
                stk += 1;
                v
            }
        } else if ty == Ty::Void {
            0
        } else if gpr < 6 {
            let v = regs.gprs[gpr];
            gpr += 1;
            v
        } else {
            let v = unsafe { *regs.stack_args.add(stk) };
            stk += 1;
            v
        };
        out.push(Slot { u: raw });
    }
    out
}

fn post_to_mailbox(mailbox: &Mailbox, data: &CallbackData, slots: &[Slot]) {
    let mut owned = Vec::with_capacity(data.args.len());
    for (&slot, &ty) in slots.iter().zip(data.args.iter()) {
        owned.push(match ty {
            Ty::CString => {
                let p = unsafe { slot.p };
                Owned::Text((!p.is_null()).then(|| unsafe { c_string(p as *const u8, None) }))
            }
            _ => Owned::Slot(unsafe { slot.u }),
        });
    }
    mailbox.post(Box::new(Posted(owned)));
}

fn fail(message: &str) -> ! {
    eprintln!("xmas:ffi: {message}; aborting");
    std::process::abort()
}

#[unsafe(no_mangle)]
extern "C" fn xmas_ffi_callback_dispatch(slot_idx: u32, regs_ptr: *mut CallbackRegs) {
    let regs = unsafe { &mut *regs_ptr };
    let data_ptr = {
        let table = CALLBACK_SLOTS.lock().unwrap();
        table
            .get(slot_idx as usize)
            .and_then(|e| e.as_ref().map(|c| c.0))
    };
    let Some(data_ptr) = data_ptr else {
        return;
    };
    let data = unsafe { &*data_ptr };
    let arg_slots = extract_sysv_args(regs, &data.args);

    let on_js_thread = std::thread::current().id() == data.thread;
    if !on_js_thread {
        match &data.mailbox {
            Some(mailbox) => {
                post_to_mailbox(mailbox, data, &arg_slots);
                return;
            }
            None => fail(
                "a JSCallback was called from a thread other than the JS thread without threadsafe: true",
            ),
        }
    }

    let frame = FRAMES.with(|frames| {
        frames
            .borrow()
            .last()
            .map(|f| (f.scope, f.thrown.is_some()))
    });
    let Some((scope_ptr, already_thrown)) = frame else {
        match &data.mailbox {
            Some(mailbox) => {
                post_to_mailbox(mailbox, data, &arg_slots);
                return;
            }
            None => fail("a JSCallback was called on the JS thread while no FFI call was running"),
        }
    };
    if already_thrown {
        return;
    }

    let scope = unsafe { &mut *(scope_ptr as *mut Scope<'static>) };
    let outcome = (|| -> Result<(), RuntimeError> {
        let mut values = Vec::with_capacity(data.args.len());
        for (&slot, &ty) in arg_slots.iter().zip(data.args.iter()) {
            values.push(from_slot(slot, ty)?);
        }
        let returned = scope.call(&data.function, Value::Undefined, &values)?;
        let mut keep = Vec::new();
        let slot = match data.returns {
            Ty::Void => return Ok(()),
            Ty::CString if matches!(returned, Value::String(_)) => {
                return Err(super::throw(
                    scope,
                    "a JSCallback returning cstring must return a pointer, not a string",
                ));
            }
            ty => to_slot(scope, &returned, ty, 0, &mut keep)?,
        };
        unsafe {
            match data.returns {
                Ty::F32 => regs.ret_xmm0 = u64::from(slot.f.to_bits()),
                Ty::F64 => regs.ret_xmm0 = slot.d.to_bits(),
                Ty::Char | Ty::I8 => regs.ret_rax = i64::from(slot.u as u8 as i8) as u64,
                Ty::I16 => regs.ret_rax = i64::from(slot.u as u16 as i16) as u64,
                Ty::I32 => regs.ret_rax = i64::from(slot.u as u32 as i32) as u64,
                Ty::U8 | Ty::Bool => regs.ret_rax = u64::from(slot.u as u8),
                Ty::U16 => regs.ret_rax = u64::from(slot.u as u16),
                Ty::U32 => regs.ret_rax = u64::from(slot.u as u32),
                _ => regs.ret_rax = slot.u,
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

fn deliver(function: CallableRef, args: Vec<Ty>, console: Console) -> Deliver {
    Box::new(move |context: &mut Context, letter: Letter| {
        let Ok(posted) = letter.downcast::<Posted>() else {
            return;
        };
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
        if let Err(err) = outcome {
            console.line(Level::Error, &format!("threadsafe JSCallback threw: {err}"));
        }
    })
}

struct Callback {
    slot: usize,
    data: *mut CallbackData,
    posted: Option<(Mailbox, u64, Pending)>,
}

impl Drop for Callback {
    fn drop(&mut self) {
        free_callback_slot(self.slot);
        if let Some((mailbox, listener, pending)) = self.posted.take() {
            mailbox.close();
            pending.detach(listener);
        }
        drop(unsafe { Box::from_raw(self.data) });
    }
}

struct LibraryEntry {
    _lib: Option<libloading::Library>,
    open: Rc<Cell<bool>>,
}

#[derive(Default)]
struct State {
    next_id: u32,
    libraries: HashMap<u32, LibraryEntry>,
    callbacks: HashMap<u32, Callback>,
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

struct Deallocator {
    base: usize,
    function: usize,
    context: usize,
}

impl Drop for Deallocator {
    fn drop(&mut self) {
        if self.function != 0 {
            let f: unsafe extern "C" fn(*mut c_void, *mut c_void) =
                unsafe { std::mem::transmute(self.function) };
            unsafe { f(self.base as *mut c_void, self.context as *mut c_void) };
        }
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
    let k = PropertyKey::from_js_string(JsString::try_from_utf8(name).expect("ffi key"));
    driver
        .context()
        .set_property(global, &k, Value::Object(func.into_object()))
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
    let val = scope.arg(index);
    match address(scope, &val, 0)? {
        Some(0) | None => Err(super::throw(
            scope,
            &format!("{what} must be a non-null pointer"),
        )),
        Some(found) => Ok(found),
    }
}

fn offset_arg(scope: &mut Scope<'_>, index: usize) -> Result<usize, RuntimeError> {
    if matches!(scope.arg(index), Value::Undefined) {
        return Ok(0);
    }
    let n = number_arg(scope, index);
    if !(0.0..=SAFE).contains(&n) || n.fract() != 0.0 {
        return Err(super::throw(
            scope,
            "byteOffset must be a non-negative integer",
        ));
    }
    Ok(n as usize)
}

fn length_arg(scope: &mut Scope<'_>, index: usize) -> Result<Option<usize>, RuntimeError> {
    if matches!(scope.arg(index), Value::Undefined | Value::Null) {
        return Ok(None);
    }
    let n = number_arg(scope, index);
    if n.is_nan() || n.fract() != 0.0 || n > SAFE {
        return Err(super::throw(
            scope,
            "byteLength must be a non-negative integer",
        ));
    }
    Ok((n >= 0.0).then_some(n as usize))
}

pub fn install(driver: &mut Driver) -> Result<(), String> {
    let global = driver
        .context()
        .global_object()
        .map_err(|e| format!("global: {e}"))?;
    let state: Shared = Rc::new(RefCell::new(State::default()));

    {
        let state = state.clone();
        define(
            driver,
            &global,
            "__ffi_open",
            1,
            move |scope: &mut Scope<'_>| {
                let path = scope.arg(0);
                let opened = match &path {
                    Value::Null | Value::Undefined => this_process(),
                    Value::String(text) => {
                        let name = text.to_utf8_lossy();
                        let name = match crate::vfs::contains(&name) {
                            true => match crate::vfs::real_path(&name) {
                                Ok(real) => real.to_string_lossy().into_owned(),
                                Err(err) => {
                                    return Ok(Value::String(JsString::try_from_utf8(&format!(
                                        "dlopen failed: {name}: {err}"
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
                        Ok(Value::Float(f64::from(id)))
                    }
                    Err(err) => Ok(Value::String(JsString::try_from_utf8(&format!(
                        "dlopen failed: {err}"
                    ))?)),
                }
            },
        )?;
    }

    {
        let state = state.clone();
        define(
            driver,
            &global,
            "__ffi_link",
            0,
            move |_: &mut Scope<'_>| {
                let mut st = state.borrow_mut();
                let id = st.next_id();
                st.libraries.insert(
                    id,
                    LibraryEntry {
                        _lib: None,
                        open: Rc::new(Cell::new(true)),
                    },
                );
                Ok(Value::Float(f64::from(id)))
            },
        )?;
    }

    {
        let state = state.clone();
        define(
            driver,
            &global,
            "__ffi_symbol",
            2,
            move |scope: &mut Scope<'_>| {
                let id = number_arg(scope, 0) as u32;
                let Value::String(sym_name) = scope.arg(1) else {
                    return Err(super::throw(scope, "a symbol name must be a string"));
                };
                let name = sym_name.to_utf8_lossy();
                let st = state.borrow();
                let Some(lib) = st.libraries.get(&id).and_then(|e| e._lib.as_ref()) else {
                    drop(st);
                    return Err(error(scope, "this library is closed"));
                };
                let mut bytes = name.as_bytes().to_vec();
                bytes.push(0);
                let found = unsafe { lib.get::<*const c_void>(bytes.as_slice()) };
                match found {
                    Ok(sym) => Ok(Value::Float(*sym as usize as f64)),
                    Err(err) => {
                        drop(st);
                        Err(error(scope, &format!("symbol \"{name}\" not found: {err}")))
                    }
                }
            },
        )?;
    }

    {
        let state = state.clone();
        define(
            driver,
            &global,
            "__ffi_is_open",
            1,
            move |scope: &mut Scope<'_>| {
                let id = number_arg(scope, 0) as u32;
                let st = state.borrow();
                let open = st.libraries.get(&id).is_some_and(|e| e.open.get());
                Ok(Value::Bool(open))
            },
        )?;
    }

    {
        let state = state.clone();
        define(
            driver,
            &global,
            "__ffi_close",
            1,
            move |scope: &mut Scope<'_>| {
                let id = number_arg(scope, 0) as u32;
                let removed = state.borrow_mut().libraries.remove(&id);
                if let Some(entry) = removed {
                    entry.open.set(false);
                    drop(entry._lib);
                }
                Ok(Value::Undefined)
            },
        )?;
    }

    // Exact 64-bit integer/pointer call path (up to 6 GPR args) for i64/u64 fidelity beyond f64's 53-bit mantissa.
    define(
        driver,
        &global,
        "__ffi_call_exact64",
        3,
        move |scope: &mut Scope<'_>| {
            let target = pointer_arg(scope, 0, "exact64 target")?;
            let args_val = scope.arg(1);
            let ret_code = number_arg(scope, 2);
            let Some(ret_ty) = Ty::from_code(ret_code) else {
                return Err(super::throw(scope, "unknown return type"));
            };
            let mut gpr = [0u64; 6];
            if let Value::Object(arr) = args_val {
                let len = match scope.get_property(&arr, &key("length"))? {
                    Value::Int(n) if n > 0 => n as usize,
                    Value::Float(n) if n > 0.0 => n as usize,
                    _ => 0,
                };
                if len > 6 {
                    return Err(super::throw(scope, "exact64 supports at most 6 arguments"));
                }
                for (i, slot) in gpr.iter_mut().enumerate().take(len) {
                    let ik = PropertyKey::from_js_string(JsString::try_from_utf8(&i.to_string())?);
                    let v = scope.get_property(&arr, &ik)?;
                    *slot = match v {
                        Value::Int(n) => (n as i64) as u64,
                        Value::Float(n) if n.is_finite() => (n.trunc() as i128) as u64,
                        Value::Bool(b) => u64::from(b),
                        Value::BigInt(ref big) => bigint_value(big).unwrap_or(0) as u64,
                        Value::Null | Value::Undefined => 0,
                        _ => 0,
                    };
                }
            }
            let guard = FrameGuard::push(scope);
            let f: unsafe extern "C" fn(u64, u64, u64, u64, u64, u64) -> u64 =
                unsafe { std::mem::transmute(target) };
            let raw = unsafe { f(gpr[0], gpr[1], gpr[2], gpr[3], gpr[4], gpr[5]) };
            if let Some(thrown) = guard.take_thrown() {
                return Err(thrown);
            }
            from_slot(Slot { u: raw }, ret_ty)
        },
    )?;

    define(
        driver,
        &global,
        "__ffi_call_with_frame",
        2,
        move |scope: &mut Scope<'_>| {
            let Value::Object(fn_obj) = scope.arg(0) else {
                return Err(super::throw(
                    scope,
                    "__ffi_call_with_frame: expected function",
                ));
            };
            let Some(callable) = scope.as_callable(&fn_obj)? else {
                return Err(super::throw(
                    scope,
                    "__ffi_call_with_frame: expected function",
                ));
            };
            let args_val = scope.arg(1);
            let mut call_args = Vec::new();
            if let Value::Object(arr) = args_val {
                let len = match scope.get_property(&arr, &key("length"))? {
                    Value::Int(n) if n > 0 => n as usize,
                    Value::Float(n) if n > 0.0 => n as usize,
                    _ => 0,
                };
                for i in 0..len {
                    let ik = PropertyKey::from_js_string(JsString::try_from_utf8(&i.to_string())?);
                    call_args.push(scope.get_property(&arr, &ik)?);
                }
            }
            let guard = FrameGuard::push(scope);
            let res = scope.call(&callable, Value::Undefined, &call_args);
            if let Some(thrown) = guard.take_thrown() {
                return Err(thrown);
            }
            res
        },
    )?;

    define(
        driver,
        &global,
        "__ffi_check_arg",
        3,
        move |scope: &mut Scope<'_>| {
            let code = number_arg(scope, 0);
            let value = scope.arg(1);
            let index = number_arg(scope, 2) as usize;
            let Some(ty) = Ty::from_code(code) else {
                return Err(super::throw(scope, "unknown FFI type"));
            };
            match ty {
                Ty::Char | Ty::I8 | Ty::U8 | Ty::I16 | Ty::U16 | Ty::I32 | Ty::U32 => {
                    let n = integer(scope, &value, ty, index)?;
                    Ok(Value::Float(n as f64))
                }
                Ty::I64 | Ty::U64 | Ty::I64Fast | Ty::U64Fast => {
                    let n = integer(scope, &value, ty, index)?;
                    if (n as f64).abs() <= SAFE {
                        Ok(Value::Float(n as f64))
                    } else {
                        Ok(Value::BigInt(JsBigInt::from(n)))
                    }
                }
                Ty::F32 | Ty::F64 => match value {
                    Value::Int(n) => Ok(Value::Float(f64::from(n))),
                    Value::Float(n) => Ok(Value::Float(n)),
                    other => Err(mismatch(scope, &other, ty, index)),
                },
                Ty::Bool => match value {
                    Value::Bool(b) => Ok(Value::Bool(b)),
                    Value::Int(n) => Ok(Value::Bool(n != 0)),
                    Value::Float(n) => Ok(Value::Bool(n != 0.0)),
                    other => Err(mismatch(scope, &other, ty, index)),
                },
                Ty::Ptr | Ty::Function => match address(scope, &value, 0)? {
                    Some(found) => Ok(Value::Float(found as f64)),
                    None => Err(mismatch(scope, &value, ty, index)),
                },
                Ty::Buffer => match &value {
                    Value::Object(obj) => match view_address(scope, obj)? {
                        Some(found) => Ok(Value::Float(found as f64)),
                        None => Err(mismatch(scope, &value, ty, index)),
                    },
                    other => Err(mismatch(scope, other, ty, index)),
                },
                Ty::CString => {
                    if matches!(value, Value::String(_)) {
                        Ok(value)
                    } else {
                        match address(scope, &value, 0)? {
                            Some(found) => Ok(Value::Float(found as f64)),
                            None => Err(mismatch(scope, &value, ty, index)),
                        }
                    }
                }
                Ty::Void => Ok(Value::Undefined),
            }
        },
    )?;

    {
        let state = state.clone();
        let pending = driver.host.pending.clone();
        let console = driver.host.console.clone();
        define(
            driver,
            &global,
            "__ffi_callback",
            4,
            move |scope: &mut Scope<'_>| {
                let arg0 = scope.arg(0);
                let function: CallableRef = FromJs::from_js(scope, arg0)
                    .map_err(|_| super::throw(scope, "JSCallback needs a function"))?;
                let arg1 = scope.arg(1);
                let arg_codes: Vec<f64> = FromJs::from_js(scope, arg1)?;
                let ret_code = number_arg(scope, 2);
                let threadsafe = matches!(scope.arg(3), Value::Bool(true));
                let mut args = Vec::with_capacity(arg_codes.len());
                for code in arg_codes {
                    let Some(ty) = Ty::from_code(code) else {
                        return Err(super::throw(scope, "JSCallback: unknown argument type"));
                    };
                    if ty == Ty::Buffer {
                        return Err(super::throw(
                            scope,
                            "a JSCallback cannot take a buffer argument; use ptr",
                        ));
                    }
                    args.push(ty);
                }
                let Some(returns) = Ty::from_code(ret_code) else {
                    return Err(super::throw(scope, "JSCallback: unknown return type"));
                };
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
                    mailbox: posted.as_ref().map(|(m, _, _)| m.clone()),
                }));
                let Some((slot, pointer)) = alloc_callback_slot(data) else {
                    drop(unsafe { Box::from_raw(data) });
                    return Err(error(
                        scope,
                        "JSCallback: no free trampoline slots (max 64)",
                    ));
                };
                let mut st = state.borrow_mut();
                let id = st.next_id();
                st.callbacks.insert(id, Callback { slot, data, posted });
                drop(st);
                let pair = scope.new_array_from_values(vec![
                    Value::Float(f64::from(id)),
                    Value::Float(pointer as f64),
                ])?;
                Ok(Value::Object(pair))
            },
        )?;
    }

    {
        let state = state.clone();
        define(
            driver,
            &global,
            "__ffi_callback_close",
            1,
            move |scope: &mut Scope<'_>| {
                let id = number_arg(scope, 0) as u32;
                let removed = state.borrow_mut().callbacks.remove(&id);
                drop(removed);
                Ok(Value::Undefined)
            },
        )?;
    }

    define(driver, &global, "__ffi_ptr", 1, |scope: &mut Scope<'_>| {
        let value = scope.arg(0);
        let found = match &value {
            Value::Object(object) => view_address(scope, object)?,
            _ => None,
        };
        match found {
            Some(found) => Ok(Value::Float(found as f64)),
            None => Err(super::throw(
                scope,
                "ptr() needs a TypedArray, an ArrayBuffer or a DataView",
            )),
        }
    })?;

    define(
        driver,
        &global,
        "__ffi_to_array_buffer",
        5,
        |scope: &mut Scope<'_>| {
            let base = pointer_arg(scope, 0, "toArrayBuffer's ptr")?;
            let offset = offset_arg(scope, 1)?;
            let start = base + offset;
            let length = match length_arg(scope, 2)? {
                Some(len) => len,
                None => unsafe { std::ffi::CStr::from_ptr(start as *const std::ffi::c_char) }
                    .to_bytes()
                    .len(),
            };
            let context = {
                let val = scope.arg(3);
                address(scope, &val, 0)?.unwrap_or(0)
            };
            let function = {
                let val = scope.arg(4);
                match val {
                    Value::Undefined | Value::Null => 0,
                    v => match address(scope, &v, 0)? {
                        Some(found) => found,
                        None => {
                            return Err(super::throw(
                                scope,
                                "the deallocator must be a function pointer",
                            ));
                        }
                    },
                }
            };
            let owner = Box::new(Deallocator {
                base: start,
                function,
                context,
            });
            let buffer =
                unsafe { scope.new_array_buffer_over(start as *mut u8, length, length, 0, owner) }?;
            Ok(Value::Object(buffer))
        },
    )?;

    define(driver, &global, "__ffi_read", 3, |scope: &mut Scope<'_>| {
        let code = number_arg(scope, 0);
        let base = pointer_arg(scope, 1, "read's ptr")?;
        let offset = offset_arg(scope, 2)?;
        let at = (base + offset) as *const u8;
        let Some(ty) = Ty::from_code(code) else {
            return Err(super::throw(scope, "unknown read type"));
        };
        let slot = unsafe {
            match ty {
                Ty::I8 | Ty::U8 => Slot { u: u64::from(*at) },
                Ty::I16 | Ty::U16 => Slot {
                    u: u64::from((at as *const u16).read_unaligned()),
                },
                Ty::I32 | Ty::U32 => Slot {
                    u: u64::from((at as *const u32).read_unaligned()),
                },
                Ty::F32 => Slot {
                    f: (at as *const f32).read_unaligned(),
                },
                Ty::F64 => Slot {
                    d: (at as *const f64).read_unaligned(),
                },
                _ => Slot {
                    u: (at as *const u64).read_unaligned(),
                },
            }
        };
        match ty {
            Ty::Ptr => Ok(Value::Float(unsafe { slot.u } as usize as f64)),
            Ty::I64Fast => Ok(Value::Float(unsafe { slot.i } as f64)),
            ty => from_slot(slot, ty),
        }
    })?;

    define(
        driver,
        &global,
        "__ffi_strlen",
        2,
        |scope: &mut Scope<'_>| {
            let base = pointer_arg(scope, 0, "CString's ptr")?;
            let offset = offset_arg(scope, 1)?;
            let length =
                unsafe { std::ffi::CStr::from_ptr((base + offset) as *const std::ffi::c_char) }
                    .to_bytes()
                    .len();
            Ok(Value::Float(length as f64))
        },
    )?;

    define(
        driver,
        &global,
        "__ffi_cstring",
        3,
        |scope: &mut Scope<'_>| {
            let base = pointer_arg(scope, 0, "CString's ptr")?;
            let offset = offset_arg(scope, 1)?;
            let length = length_arg(scope, 2)?;
            let text = unsafe { c_string((base + offset) as *const u8, length) };
            Ok(Value::String(JsString::try_from_utf8(&text)?))
        },
    )?;

    driver
        .eval(&format!(
            "globalThis.__ffi_platform = {};",
            super::quote(super::node_platform())
        ))
        .map_err(|e| format!("__ffi_platform: {e}"))?;
    driver.eval(PRELUDE).map_err(|e| format!("ffi.js: {e}"))?;
    let module = driver
        .eval("globalThis.__ffi_module")
        .map_err(|e| format!("__ffi_module: {e}"))?;
    let exports = super::collect(driver, &module, EXPORTS)?;
    super::define_name(driver, "xmas:ffi", exports)
}
