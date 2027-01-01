//! WebAssembly, the standard JS API, on top of WNJR.
//!
//! The shape is the one every module in js/ uses: js/wasm.js owns the classes,
//! the prototypes and the argument shapes, and this file owns the state and the
//! calls into the engine.
//!
//! A Module, an Instance, a Memory, a Table and a Global each hold a host object
//! whose slot is the Rust side of it. A Func exported by an instance is not a
//! host object: it is a plain JS function created at instantiation that closes
//! over the instance and the export name.
//!
//! Growing a memory detaches the ArrayBuffer that was its `.buffer`. WNJR's grow
//! leaves the base address alone, so the bytes are the same bytes; only the JS
//! object that names them changes. The engine's grow listener sets a flag on the
//! memory slot, and the next moment the realm's thread is back in host code --
//! after an exported call returns, at the entry of an imported function -- the
//! flag is flushed: the old buffer is detached and a new one is made over the
//! same base at the new length. Nothing runs in the listener itself, which keeps
//! it free of engine calls and locks.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tachyon::engine::api::core::{
    CallableRef, JsBigInt, JsString, NativeErrorKind, ObjectRef, PropertyKey, RuntimeError, Scope,
    Value,
};
use wnjr_core::{
    Engine, Extern, ExternKind, Import, ImportKind, Instance, InstanceId, Module as WasmModule,
    RefValue, RuntimeWorld, WasmError, WorldAccess,
};

use crate::driver::Driver;

const PRELUDE: &str = include_str!("../../js/wasm.js");

thread_local! {
    /// The `Scope` of the host function wasm is running under, for the length of that run.
    ///
    /// An imported wasm function has to call back into JS, and the only handle that
    /// can call JS is a `Scope`; it lives exactly as long as a host function does.
    /// The engine cannot lend a second one: inside a host function the runtime's
    /// inner state is borrowed, so `Context::*` answers `Reentered`. So the host
    /// function that drives wasm parks its scope here and the import closures read
    /// it, which is sound because wasm runs synchronously inside that call: the
    /// scope outlives every import the run makes, on this thread, and is cleared
    /// before the host function returns.
    static RUNNING: RefCell<Option<*mut Scope<'static>>> = const { RefCell::new(None) };

    /// What an imported JS function threw, while wasm is unwinding from it.
    ///
    /// A wasm trap carries a fixed message, and it has to: WNJR's error is a value that cannot
    /// hold a JS exception. The thrown thing is a JS value, which only a `Scope` may touch, so it
    /// is parked here and read back after the run returns. This is the difference between
    /// `RuntimeError: an imported function threw` and the message the import actually threw.
    static THROWN: RefCell<Option<RuntimeError>> = const { RefCell::new(None) };
}

struct ScopeGuard(Option<*mut Scope<'static>>);

impl Drop for ScopeGuard {
    fn drop(&mut self) {
        RUNNING.with(|cell| {
            cell.replace(self.0);
        });
    }
}

/// Run `body` with `scope` as the one imports call back through.
///
/// The lifetime is erased for the length of the call and restored when the guard drops,
/// which is the only place the pointer is made.
fn with_scope<T>(scope: &mut Scope<'_>, body: impl FnOnce() -> T) -> T {
    let previous = RUNNING.with(|cell| {
        let pointer: *mut Scope<'static> = unsafe { std::mem::transmute(&mut *scope) };
        cell.replace(Some(pointer))
    });
    let _guard = ScopeGuard(previous);
    body()
}

/// The exception the last import threw, if the run ended because of one.
///
/// Taken, not borrowed: one throw answers one trap, and the next run must not see it.
fn take_thrown() -> Option<RuntimeError> {
    THROWN.with(|cell| cell.borrow_mut().take())
}

fn park_thrown(error: RuntimeError) {
    THROWN.with(|cell| *cell.borrow_mut() = Some(error));
}

/// The scope wasm is running under, while it runs.
fn running_scope<T>(body: impl FnOnce(&mut Scope<'_>) -> T) -> Option<T> {
    let pointer = RUNNING.with(|cell| *cell.borrow())?;
    // The pointer was made by `with_scope` from a live `&mut Scope`, and wasm
    // cannot outlive that borrow.
    let scope: &mut Scope<'_> = unsafe { &mut *pointer };
    Some(body(scope))
}

/// The page size of a wasm linear memory, fixed by the spec.
const PAGE_SIZE: usize = 65_536;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ValKind {
    I32,
    I64,
    F32,
    F64,
    Other,
}

impl ValKind {
    fn from_byte(byte: u8) -> Self {
        match byte {
            0x7f => Self::I32,
            0x7e => Self::I64,
            0x7d => Self::F32,
            0x7c => Self::F64,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Debug, Default)]
struct FuncSig {
    params: Vec<ValKind>,
    results: Vec<ValKind>,
}

#[derive(Clone, Debug, Default)]
struct ModuleSignatures {
    func_types: Vec<Option<FuncSig>>,
    import_funcs: HashMap<(String, String), FuncSig>,
    export_funcs: HashMap<String, (usize, Option<FuncSig>)>,
}

/// One compiled module. WNJR's Module is Clone, so an embedding that instantiates
/// the same module twice shares this slot.
pub(crate) struct ModuleSlot {
    module: WasmModule,
    signatures: ModuleSignatures,
}

/// One instantiated module, plus the slots of the memories it exports and function signatures.
///
/// Backed by a `RuntimeWorld` + `WorldAccess` handle so host callbacks invoked during a wasm call
/// can re-enter exports or table funcrefs without aliasing an outer mutable borrow.
pub(crate) struct InstanceSlot {
    world: RuntimeWorld,
    id: InstanceId,
    access: WorldAccess,
    memories: RefCell<Vec<Rc<MemorySlot>>>,
    signatures: ModuleSignatures,
    func_refs: HashMap<RefValue, (usize, Option<FuncSig>)>,
}

impl InstanceSlot {
    fn instance(&self) -> Option<&Instance> {
        self.world.instance(self.id)
    }

    /// The slot for one memory this instance exports, made once and shared.
    fn memory(self: &Rc<Self>, name: &str) -> Option<Rc<MemorySlot>> {
        let mut memories = self.memories.borrow_mut();
        if let Some(slot) = memories.iter().find(|slot| slot.name == name) {
            return Some(Rc::clone(slot));
        }
        let handle = self.instance()?.memory_handle(name).ok().flatten()?;
        let slot = MemorySlot::new(name.to_string(), handle);
        memories.push(Rc::clone(&slot));
        Some(slot)
    }
}

/// A linear memory and the ArrayBuffer currently naming it.
///
/// The base address does not move: WNJR reserves the maximum up front and
/// commits pages in place, so growing changes the length and nothing else. The
/// JS object that names those bytes does change -- `buffer` says which one is
/// current, and `stale` says a grow happened since it was made.
pub(crate) struct MemorySlot {
    name: String,
    handle: wnjr_core::MemHandle,
    key: u64,
    shared: bool,
    stale: Arc<AtomicBool>,
    buffer: RefCell<Option<Value>>,
}

impl MemorySlot {
    fn new(name: String, handle: wnjr_core::MemHandle) -> Rc<Self> {
        let slot = Rc::new(MemorySlot {
            name,
            key: handle.id(),
            shared: handle.limits().is_shared(),
            handle,
            stale: Arc::new(AtomicBool::new(true)),
            buffer: RefCell::new(None),
        });
        // The listener only sets the flag. It runs inside the grow, while WNJR
        // still holds the instance, so it must not touch the engine, and it is
        // Send + Sync because a memory can be grown from any thread.
        let flag = Arc::clone(&slot.stale);
        slot.handle
            .set_grow_listener(Some(Box::new(move |_id, _len| {
                flag.store(true, Ordering::Release);
            })));
        slot
    }

    /// The ArrayBuffer naming the current bytes, remade if a grow happened.
    fn refresh_buffer(self: &Rc<Self>, scope: &mut Scope<'_>) -> Result<(), RuntimeError> {
        if !self.stale.swap(false, Ordering::AcqRel) {
            return Ok(());
        }
        // Detach the old one: its bytes are still there, but the spec says a
        // grow detaches what came before, and code that kept it must find out.
        if let Some(old) = self.buffer.borrow_mut().take() {
            let _ = scope.detach_array_buffer(&old);
        }
        let owner = Box::new(self.handle.clone());
        let base = self.handle.base();
        let len = self.handle.len();
        let capacity = self.handle.capacity();
        // SAFETY: WNJR's handle owns the reservation, keeps the base address
        // fixed, and is cloned into the owner so the bytes outlive the buffer.
        let object = unsafe {
            if self.shared {
                scope.new_shared_array_buffer_over(base, len, capacity, self.key, owner)
            } else {
                scope.new_array_buffer_over(base, len, capacity, self.key, owner)
            }
        }?;
        *self.buffer.borrow_mut() = Some(Value::Object(object));
        Ok(())
    }
}

/// A table this instance exports, and the instance itself.
///
/// The instance is here because a funcref is only callable through the instance
/// that owns it: `table.get(i)` hands out a function that closes over both.
pub(crate) struct TableSlot {
    export: Extern,
    instance: Rc<InstanceSlot>,
}

/// A global this instance exports.
pub(crate) struct GlobalSlot {
    export: Extern,
    instance: Rc<InstanceSlot>,
}

/// What a host object in this module holds.
#[derive(Clone)]
pub(crate) enum Slot {
    Module(Rc<ModuleSlot>),
    Instance(Rc<InstanceSlot>),
    Memory(Rc<MemorySlot>),
    Table(Rc<TableSlot>),
    Global(Rc<GlobalSlot>),
}

// The JS values that externref slots name.
//
// An externref is an index, not a pointer: WNJR's RefValue::externref carries a host label, and
// the label is a slot in this table. Per realm, because the values in it belong to one realm's
// heap. A slot is never reused and never freed, which is the price of not having a cycle
// collector over wasm references; an externref-heavy program growing this table without bound is
// a leak this version accepts.
thread_local! {
    static EXTERNREFS: RefCell<Vec<Option<Value>>> = const { RefCell::new(Vec::new()) };
}

/// The label for a JS value, stored so `table.get` can hand it back.
fn intern_externref(value: Value) -> usize {
    EXTERNREFS.with(|slots| {
        let mut slots = slots.borrow_mut();
        slots.push(Some(value));
        slots.len() - 1
    })
}

/// A function reference read out of a table or a global.
///
/// The reference is a wasm value, not a JS one: it names a function of one
/// instance, and calling it means going back through that instance. A slot
/// carries both halves so `table.get(i)` can hand out something callable.
#[derive(Clone)]
pub(crate) struct RefSlot {
    instance: Rc<InstanceSlot>,
    value: wnjr_core::Value,
}

/// One export of an instance, by name.
fn export_of(
    scope: &mut Scope<'_>,
    instance: &Rc<InstanceSlot>,
    name: &str,
) -> Result<Option<Extern>, RuntimeError> {
    let inst = instance.instance().ok_or_else(|| {
        wasm_error(
            scope,
            "RuntimeError",
            "instantiated module missing from runtime world",
        )
    })?;
    inst.get_export(name)
        .map_err(|error| wasm_error(scope, "RuntimeError", &error.to_string()))
}

fn host(scope: &mut Scope<'_>, value: &Value) -> Result<Option<Slot>, RuntimeError> {
    let Value::Object(object) = value else {
        return Ok(None);
    };
    Ok(scope.host_data::<Slot>(object)?.map(|slot| (*slot).clone()))
}

fn want(scope: &mut Scope<'_>, value: &Value, what: &str) -> Result<Slot, RuntimeError> {
    match host(scope, value)? {
        Some(slot) => Ok(slot),
        None => Err(type_error(scope, &format!("expected a WebAssembly.{what}"))),
    }
}

fn type_error(scope: &mut Scope<'_>, message: &str) -> RuntimeError {
    match scope.new_native_error(NativeErrorKind::Type, message) {
        Ok(value) => RuntimeError::Exception(value),
        Err(error) => error,
    }
}

/// A WebAssembly error: the three classes live on the `WebAssembly` object the
/// prelude builds, because the engine only knows the built-in error kinds.
fn wasm_error(scope: &mut Scope<'_>, class: &str, message: &str) -> RuntimeError {
    let constructor = match wasm_error_constructor(scope, class) {
        Ok(constructor) => constructor,
        Err(error) => return error,
    };
    let text = match JsString::try_from_utf8(message) {
        Ok(text) => Value::String(text),
        Err(error) => return RuntimeError::from(error),
    };
    match scope.construct(&constructor, &[text]) {
        Ok(value) => RuntimeError::Exception(value),
        Err(error) => error,
    }
}

/// `WebAssembly.<class>`, read off the global by name.
fn wasm_error_constructor(scope: &mut Scope<'_>, class: &str) -> Result<CallableRef, RuntimeError> {
    let global = scope.global_object()?;
    let key = PropertyKey::from_js_string(JsString::from_static("WebAssembly"));
    let Value::Object(namespace) = scope.get_property(&global, &key)? else {
        return Err(scope.throw_error(NativeErrorKind::Internal, "WebAssembly is not installed"));
    };
    let key = PropertyKey::from_js_string(JsString::try_from_utf8(class)?);
    let Value::Object(constructor) = scope.get_property(&namespace, &key)? else {
        return Err(scope.throw_error(
            NativeErrorKind::Internal,
            &format!("WebAssembly.{class} is not a constructor"),
        ));
    };
    match scope.as_callable(&constructor)? {
        Some(callable) => Ok(callable),
        None => Err(scope.throw_error(
            NativeErrorKind::Internal,
            &format!("WebAssembly.{class} is not callable"),
        )),
    }
}

fn wasm_engine() -> Engine {
    Engine::with_defaults()
}

fn compile_error(scope: &mut Scope<'_>, error: wnjr_core::WasmError) -> RuntimeError {
    wasm_error(scope, "CompileError", &error.to_string())
}

fn link_error(scope: &mut Scope<'_>, message: &str) -> RuntimeError {
    wasm_error(scope, "LinkError", message)
}

pub fn install(driver: &mut Driver) -> Result<(), String> {
    let global = driver
        .context()
        .global_object()
        .map_err(|error| format!("global: {error}"))?;

    driver
        .context()
        .define_function(
            &global,
            "__wasm_validate",
            1,
            move |scope: &mut Scope<'_>| {
                let value = scope.arg(0);
                let bytes = bytes_of(scope, &value)?.ok_or_else(|| {
                    type_error(scope, "expected a BufferSource of WebAssembly bytes")
                })?;
                // validate answers, it never throws: bad bytes are `false`.
                match WasmModule::new("", &bytes) {
                    Ok(_) => Ok(Value::Bool(true)),
                    Err(_) => Ok(Value::Bool(false)),
                }
            },
        )
        .map_err(|error| format!("__wasm_validate: {error}"))?;

    driver
        .context()
        .define_function(
            &global,
            "__wasm_compile",
            1,
            move |scope: &mut Scope<'_>| {
                let value = scope.arg(0);
                let bytes = bytes_of(scope, &value)?.ok_or_else(|| {
                    type_error(scope, "expected a BufferSource of WebAssembly bytes")
                })?;
                let module =
                    WasmModule::new("", &bytes).map_err(|error| compile_error(scope, error))?;
                let signatures = parse_module_signatures(&bytes);
                let prototype = prototype_of(scope, "Module")?;
                let slot = Slot::Module(Rc::new(ModuleSlot { module, signatures }));
                Ok(Value::Object(
                    scope.new_host_object(slot, Some(&prototype))?,
                ))
            },
        )
        .map_err(|error| format!("__wasm_compile: {error}"))?;

    driver
        .context()
        .define_function(
            &global,
            "__wasm_instantiate",
            2,
            move |scope: &mut Scope<'_>| {
                let value = scope.arg(0);
                let import_object = scope.arg(1);
                let slot = match want(scope, &value, "Module") {
                    Ok(slot) => slot,
                    Err(error) => return Err(error),
                };
                let slot = match slot {
                    Slot::Module(slot) => slot,
                    _ => {
                        return Err(type_error(
                            scope,
                            "expected a WebAssembly.Module (the slot is not one)",
                        ));
                    }
                };
                let imports = imports_from(scope, &import_object, &slot.module, &slot.signatures)?;
                let engine = wasm_engine();
                let mut world = RuntimeWorld::new();
                let access = world.handle();
                let id = with_scope(scope, || {
                    world.instantiate(&engine, slot.module.clone(), &imports)
                })
                .map_err(|error| match take_thrown() {
                    Some(thrown) => thrown,
                    None => link_error(scope, &error.into_parts().1.to_string()),
                })?;
                let inst = world.instance(id).ok_or_else(|| {
                    link_error(scope, "instantiated module missing from runtime world")
                })?;
                let mut func_refs = HashMap::new();
                for (index, sig) in slot.signatures.func_types.iter().enumerate() {
                    if let Some(func) = inst.get_func_by_index(index)
                        && let wnjr_core::Value::Ref(reference, _) = func.to_value()
                    {
                        func_refs.insert(reference, (index, sig.clone()));
                    }
                }
                let slot = Slot::Instance(Rc::new(InstanceSlot {
                    world,
                    id,
                    access,
                    memories: RefCell::new(Vec::new()),
                    signatures: slot.signatures.clone(),
                    func_refs,
                }));
                let prototype = prototype_of(scope, "Instance")?;
                Ok(Value::Object(
                    scope.new_host_object(slot, Some(&prototype))?,
                ))
            },
        )
        .map_err(|error| format!("__wasm_instantiate: {error}"))?;

    driver
        .context()
        .define_function(&global, "__wasm_call", 3, move |scope: &mut Scope<'_>| {
            let instance = scope.arg(0);
            let name = scope.arg(1);
            let Slot::Instance(slot) = want(scope, &instance, "Instance")? else {
                return Err(type_error(scope, "expected a WebAssembly.Instance"));
            };
            let Value::String(name) = name else {
                return Err(type_error(scope, "expected an export name"));
            };
            let name = name.to_utf8_lossy();
            let Some((func_idx, sig)) = slot.signatures.export_funcs.get(name.as_str()) else {
                return Err(wasm_error(
                    scope,
                    "RuntimeError",
                    &format!("unknown export {name:?}"),
                ));
            };
            let args = scope.arg(2);
            let args = match sig.as_ref() {
                Some(sig) => to_wasm_args_typed(scope, &args, &sig.params)?,
                None => to_wasm_args(scope, &args)?,
            };
            let outcome = with_scope(scope, || slot.access.invoke(slot.id, *func_idx, &args));
            let results = match outcome {
                Ok(results) => results,
                // An import threw: the exception is the answer, not the trap that carried it
                // out. This is what the spec asks for and what the caller can act on.
                Err(error) => match take_thrown() {
                    Some(thrown) => return Err(thrown),
                    None => return Err(wasm_error(scope, "RuntimeError", &error.to_string())),
                },
            };
            from_wasm_results(scope, &results)
        })
        .map_err(|error| format!("__wasm_call: {error}"))?;

    driver
        .context()
        .define_function(
            &global,
            "__wasm_new_memory",
            3,
            move |scope: &mut Scope<'_>| {
                let initial = scope.arg(0);
                let maximum = scope.arg(1);
                let shared = scope.arg(2);
                let Value::Int(initial) = initial else {
                    return Err(type_error(scope, "expected an initial page count"));
                };
                let maximum = match maximum {
                    Value::Int(pages) if pages >= 0 => Some(pages as usize),
                    _ => None,
                };
                let shared = matches!(shared, Value::Bool(true));
                let handle = if shared {
                    let Some(maximum) = maximum else {
                        return Err(type_error(scope, "a shared memory needs a maximum"));
                    };
                    wnjr_core::MemHandle::new_shared(initial as usize, maximum)
                } else {
                    wnjr_core::MemHandle::new(initial as usize, maximum)
                }
                .map_err(|error| wasm_error(scope, "RuntimeError", &error.to_string()))?;
                let slot = Slot::Memory(MemorySlot::new(String::new(), handle));
                let prototype = prototype_of(scope, "Memory")?;
                Ok(Value::Object(
                    scope.new_host_object(slot, Some(&prototype))?,
                ))
            },
        )
        .map_err(|error| format!("__wasm_new_memory: {error}"))?;

    driver
        .context()
        .define_function(&global, "__wasm_memory", 2, move |scope: &mut Scope<'_>| {
            let value = scope.arg(0);
            let name = scope.arg(1);
            let Slot::Instance(slot) = want(scope, &value, "Instance")? else {
                return Err(type_error(scope, "expected a WebAssembly.Instance"));
            };
            let Value::String(name) = name else {
                return Err(type_error(scope, "expected an export name"));
            };
            let name = name.to_utf8_lossy();
            let Some(slot) = slot.memory(&name) else {
                return Err(type_error(
                    scope,
                    &format!("the instance has no memory named {name:?}"),
                ));
            };
            let prototype = prototype_of(scope, "Memory")?;
            let slot = Slot::Memory(slot);
            Ok(Value::Object(
                scope.new_host_object(slot, Some(&prototype))?,
            ))
        })
        .map_err(|error| format!("__wasm_memory: {error}"))?;

    driver
        .context()
        .define_function(
            &global,
            "__wasm_memory_length",
            1,
            move |scope: &mut Scope<'_>| {
                let value = scope.arg(0);
                let Slot::Memory(slot) = want(scope, &value, "Memory")? else {
                    return Err(type_error(scope, "expected a WebAssembly.Memory"));
                };
                if !slot.shared {
                    slot.refresh_buffer(scope)?;
                }
                Ok(Value::Int((slot.handle.len() / PAGE_SIZE) as i32))
            },
        )
        .map_err(|error| format!("__wasm_memory_length: {error}"))?;

    driver
        .context()
        .define_function(
            &global,
            "__wasm_memory_grow",
            2,
            move |scope: &mut Scope<'_>| {
                let value = scope.arg(0);
                let delta = scope.arg(1);
                let Slot::Memory(slot) = want(scope, &value, "Memory")? else {
                    return Err(type_error(scope, "expected a WebAssembly.Memory"));
                };
                let Value::Int(delta) = delta else {
                    return Err(type_error(scope, "expected a number of pages"));
                };
                if delta < 0 {
                    return Ok(Value::Int(-1));
                }
                match slot.handle.grow(delta as usize) {
                    Ok(previous) => {
                        // The listener marked it stale; the flush detaches the old
                        // buffer and makes one over the new length.
                        slot.refresh_buffer(scope)?;
                        Ok(Value::Int(previous as i32))
                    }
                    // A grow past the maximum is -1, not an error, as the spec says.
                    Err(_) => Ok(Value::Int(-1)),
                }
            },
        )
        .map_err(|error| format!("__wasm_memory_grow: {error}"))?;

    driver
        .context()
        .define_function(
            &global,
            "__wasm_memory_buffer",
            1,
            move |scope: &mut Scope<'_>| {
                let value = scope.arg(0);
                let Slot::Memory(slot) = want(scope, &value, "Memory")? else {
                    return Err(type_error(scope, "expected a WebAssembly.Memory"));
                };
                if !slot.shared {
                    slot.refresh_buffer(scope)?;
                }
                let buffer = slot.buffer.borrow().clone();
                Ok(buffer.unwrap_or(Value::Undefined))
            },
        )
        .map_err(|error| format!("__wasm_memory_buffer: {error}"))?;

    // A table and a global are an Extern and nothing else: every operation
    // either reads or writes through one, so they share the two slots.
    driver
        .context()
        .define_function(&global, "__wasm_table", 2, move |scope: &mut Scope<'_>| {
            let value = scope.arg(0);
            let name = scope.arg(1);
            let Slot::Instance(slot) = want(scope, &value, "Instance")? else {
                return Err(type_error(scope, "expected a WebAssembly.Instance"));
            };
            let Value::String(name) = name else {
                return Err(type_error(scope, "expected an export name"));
            };
            let name = name.to_utf8_lossy();
            let Some(export) = export_of(scope, &slot, &name)? else {
                return Err(type_error(
                    scope,
                    &format!("the instance has no export named {name:?}"),
                ));
            };
            let prototype = prototype_of(scope, "Table")?;
            let slot = Slot::Table(Rc::new(TableSlot {
                export,
                instance: Rc::clone(&slot),
            }));
            Ok(Value::Object(
                scope.new_host_object(slot, Some(&prototype))?,
            ))
        })
        .map_err(|error| format!("__wasm_table: {error}"))?;

    driver
        .context()
        .define_function(&global, "__wasm_global", 2, move |scope: &mut Scope<'_>| {
            let value = scope.arg(0);
            let name = scope.arg(1);
            let Slot::Instance(slot) = want(scope, &value, "Instance")? else {
                return Err(type_error(scope, "expected a WebAssembly.Instance"));
            };
            let Value::String(name) = name else {
                return Err(type_error(scope, "expected an export name"));
            };
            let name = name.to_utf8_lossy();
            let Some(export) = export_of(scope, &slot, &name)? else {
                return Err(type_error(
                    scope,
                    &format!("the instance has no export named {name:?}"),
                ));
            };
            let prototype = prototype_of(scope, "Global")?;
            let slot = Slot::Global(Rc::new(GlobalSlot {
                export,
                instance: Rc::clone(&slot),
            }));
            Ok(Value::Object(
                scope.new_host_object(slot, Some(&prototype))?,
            ))
        })
        .map_err(|error| format!("__wasm_global: {error}"))?;

    driver
        .context()
        .define_function(
            &global,
            "__wasm_table_length",
            1,
            move |scope: &mut Scope<'_>| {
                let value = scope.arg(0);
                let Slot::Table(slot) = want(scope, &value, "Table")? else {
                    return Err(type_error(scope, "expected a WebAssembly.Table"));
                };
                Ok(Value::Int(slot.export.table_size().unwrap_or(0) as i32))
            },
        )
        .map_err(|error| format!("__wasm_table_length: {error}"))?;

    driver
        .context()
        .define_function(
            &global,
            "__wasm_table_get",
            2,
            move |scope: &mut Scope<'_>| {
                let value = scope.arg(0);
                let index = scope.arg(1);
                let Slot::Table(slot) = want(scope, &value, "Table")? else {
                    return Err(type_error(scope, "expected a WebAssembly.Table"));
                };
                let Value::Int(index) = index else {
                    return Err(type_error(scope, "expected an element index"));
                };
                let Some(size) = slot.export.table_size() else {
                    return Err(type_error(scope, "expected a WebAssembly.Table"));
                };
                // Out of range is a RangeError, as the spec says; a table has no
                // element there to hand back.
                if index < 0 || index as usize >= size {
                    return Err(
                        match scope.new_native_error(
                            NativeErrorKind::Range,
                            &format!("{index} is outside a table of {size} elements"),
                        ) {
                            Ok(value) => RuntimeError::Exception(value),
                            Err(error) => error,
                        },
                    );
                }
                let Some(element) = slot.export.table_get(index as usize) else {
                    return Err(type_error(scope, "expected a WebAssembly.Table"));
                };
                let element = element
                    .map_err(|error| wasm_error(scope, "RuntimeError", &error.to_string()))?;
                if matches!(element, wnjr_core::Value::Ref(reference, _) if reference.is_null()) {
                    return Ok(Value::Null);
                }
                // A funcref is only callable through the instance that owns it, and
                // the only thing that can call is a JS function closing over it.
                let reference = Rc::new(RefSlot {
                    instance: Rc::clone(&slot.instance),
                    value: element,
                });
                Ok(Value::Object(scope.new_host_object(reference, None)?))
            },
        )
        .map_err(|error| format!("__wasm_table_get: {error}"))?;

    driver
        .context()
        .define_function(
            &global,
            "__wasm_table_set",
            3,
            move |scope: &mut Scope<'_>| {
                let value = scope.arg(0);
                let index = scope.arg(1);
                let element = scope.arg(2);
                let Slot::Table(slot) = want(scope, &value, "Table")? else {
                    return Err(type_error(scope, "expected a WebAssembly.Table"));
                };
                let Value::Int(index) = index else {
                    return Err(type_error(scope, "expected an element index"));
                };
                let Some(size) = slot.export.table_size() else {
                    return Err(type_error(scope, "expected a WebAssembly.Table"));
                };
                if index < 0 || index as usize >= size {
                    return Err(
                        match scope.new_native_error(
                            NativeErrorKind::Range,
                            &format!("{index} is outside a table of {size} elements"),
                        ) {
                            Ok(value) => RuntimeError::Exception(value),
                            Err(error) => error,
                        },
                    );
                }
                // The only element this version can put in a table is "nothing there": a funcref
                // needs a closure over this instance's function index, and there is no way to make
                // one from JS yet. Saying so beats writing a slot that is wrong.
                // A funcref cannot be made from JS yet: it names a function of one instance, and
                // storing one means going back through that instance to get its index.
                let element = match element {
                    Value::Null | Value::Undefined => wnjr_core::Value::Ref(
                        wnjr_core::RefValue::null(),
                        wnjr_core::value_type::RefType::nullfuncref(),
                    ),
                    other => wnjr_core::Value::Ref(
                        wnjr_core::RefValue::externref(intern_externref(other)),
                        wnjr_core::value_type::RefType::externref(),
                    ),
                };
                slot.export
                    .table_set(index as usize, element)
                    .map_err(|error| wasm_error(scope, "RuntimeError", &error.to_string()))?;
                Ok(Value::Undefined)
            },
        )
        .map_err(|error| format!("__wasm_table_set: {error}"))?;

    driver
        .context()
        .define_function(
            &global,
            "__wasm_global_value",
            1,
            move |scope: &mut Scope<'_>| {
                let value = scope.arg(0);
                let Slot::Global(slot) = want(scope, &value, "Global")? else {
                    return Err(type_error(scope, "expected a WebAssembly.Global"));
                };
                let Some(value) = slot.export.global_value() else {
                    return Err(type_error(scope, "expected a WebAssembly.Global"));
                };
                // A global holding a funcref reads back as something callable, the
                // same way a table element does.
                if let wnjr_core::Value::Ref(reference, _) = value {
                    if reference.is_null() {
                        return Ok(Value::Null);
                    }
                    let reference = Rc::new(RefSlot {
                        instance: Rc::clone(&slot.instance),
                        value,
                    });
                    return Ok(Value::Object(scope.new_host_object(reference, None)?));
                }
                from_wasm_value(scope, &value)
            },
        )
        .map_err(|error| format!("__wasm_global_value: {error}"))?;

    driver
        .context()
        .define_function(
            &global,
            "__wasm_global_set",
            2,
            move |scope: &mut Scope<'_>| {
                let value = scope.arg(0);
                let incoming = scope.arg(1);
                let Slot::Global(slot) = want(scope, &value, "Global")? else {
                    return Err(type_error(scope, "expected a WebAssembly.Global"));
                };
                if slot.export.is_mutable() != Some(true) {
                    return Err(type_error(scope, "this global is not mutable"));
                }
                let incoming = match slot.export.global_value() {
                    Some(wnjr_core::Value::I32(_)) => to_wasm_typed(scope, incoming, ValKind::I32)?,
                    Some(wnjr_core::Value::I64(_)) => to_wasm_typed(scope, incoming, ValKind::I64)?,
                    Some(wnjr_core::Value::F32(_)) => to_wasm_typed(scope, incoming, ValKind::F32)?,
                    Some(wnjr_core::Value::F64(_)) => to_wasm_typed(scope, incoming, ValKind::F64)?,
                    _ => to_wasm_value(scope, incoming, 0)?,
                };
                slot.export
                    .set_global_value(incoming)
                    .map_err(|error| wasm_error(scope, "RuntimeError", &error.to_string()))?;
                Ok(Value::Undefined)
            },
        )
        .map_err(|error| format!("__wasm_global_set: {error}"))?;

    driver
        .context()
        .define_function(
            &global,
            "__wasm_ref_call",
            2,
            move |scope: &mut Scope<'_>| {
                let value = scope.arg(0);
                let Value::Object(object) = value else {
                    return Err(type_error(scope, "expected a function reference"));
                };
                let Some(reference) = scope.host_data::<Rc<RefSlot>>(&object)? else {
                    return Err(type_error(scope, "expected a function reference"));
                };
                let args = scope.arg(1);
                let Some(&(func_idx, ref sig)) = (match &reference.value {
                    wnjr_core::Value::Ref(rv, _) => reference.instance.func_refs.get(rv),
                    _ => None,
                }) else {
                    return Err(wasm_error(
                        scope,
                        "RuntimeError",
                        "the reference is not callable",
                    ));
                };
                let args = match sig.as_ref() {
                    Some(sig) => to_wasm_args_typed(scope, &args, &sig.params)?,
                    None => to_wasm_args(scope, &args)?,
                };
                let outcome = with_scope(scope, || {
                    reference
                        .instance
                        .access
                        .invoke(reference.instance.id, func_idx, &args)
                });
                let results = match outcome {
                    Ok(out) => out,
                    Err(error) => match take_thrown() {
                        Some(thrown) => return Err(thrown),
                        None => return Err(wasm_error(scope, "RuntimeError", &error.to_string())),
                    },
                };
                from_wasm_results(scope, &results)
            },
        )
        .map_err(|error| format!("__wasm_ref_call: {error}"))?;

    driver
        .context()
        .define_function(
            &global,
            "__wasm_exports",
            1,
            move |scope: &mut Scope<'_>| {
                let value = scope.arg(0);
                let Slot::Instance(slot) = want(scope, &value, "Instance")? else {
                    return Err(type_error(scope, "expected a WebAssembly.Instance"));
                };
                let inst = slot.instance().ok_or_else(|| {
                    wasm_error(
                        scope,
                        "RuntimeError",
                        "instantiated module missing from runtime world",
                    )
                })?;
                let names = inst
                    .exports()
                    .map_err(|error| wasm_error(scope, "RuntimeError", &error.to_string()))?;
                let mut pairs = Vec::with_capacity(names.len());
                for (name, export) in names {
                    let kind = match export.kind() {
                        ExternKind::Func => "function",
                        ExternKind::Memory => "memory",
                        ExternKind::Table => "table",
                        ExternKind::Global => "global",
                        ExternKind::Tag => "tag",
                    };
                    pairs.push((name, kind));
                }
                pairs_to_array(scope, &pairs)
            },
        )
        .map_err(|error| format!("__wasm_exports: {error}"))?;

    driver
        .eval(PRELUDE)
        .map_err(|error| format!("wasm prelude: {error}"))?;
    let module = driver
        .eval("globalThis.__wasm")
        .map_err(|error| format!("__wasm: {error}"))?;
    let exports = super::collect(driver, &module, &["WebAssembly", "default"])?;
    super::define_with_alias(driver, "wasm", exports)
}

/// The bytes a BufferSource names, copied: the engine's buffer may detach or be
/// written while the module is compiled.
fn bytes_of(scope: &mut Scope<'_>, value: &Value) -> Result<Option<Vec<u8>>, RuntimeError> {
    let Value::Object(object) = value else {
        return Ok(None);
    };
    if let Some(length) = scope.array_buffer_len(object)? {
        let mut bytes = vec![0; length];
        scope.with_array_buffer_bytes(object, |source| bytes.copy_from_slice(source))?;
        return Ok(Some(bytes));
    }
    let Some(view) = scope.typed_array_view(object)? else {
        return Ok(None);
    };
    // A view whose buffer detached reports no length; the spec treats that as
    // empty bytes rather than an error.
    let length = view.length.unwrap_or(0);
    let mut bytes = vec![0; length * view.kind.size()];
    if !bytes.is_empty() {
        let length = bytes.len();
        scope.with_array_buffer_bytes(&view.buffer, |source| {
            let start = view.byte_offset;
            bytes.copy_from_slice(&source[start..start + length]);
        })?;
    }
    Ok(Some(bytes))
}

/// The JS import object, resolved against what the module actually asks for.
///
/// The module's own import list drives this, not the object's keys: a module that
/// asks for nothing is instantiated whatever the object holds, and a module that
/// asks for something the object does not have is a link error naming both.
///
/// Only a function can be imported in this version. A memory, a table and a
/// global have no JS wrapper class yet, so an object that offers one is refused
/// with the reason rather than linked against something invented.
fn imports_from(
    scope: &mut Scope<'_>,
    import_object: &Value,
    module: &WasmModule,
    signatures: &ModuleSignatures,
) -> Result<Vec<Import>, RuntimeError> {
    let Value::Object(object) = import_object else {
        return Err(type_error(scope, "expected an import object"));
    };
    let mut imports = Vec::new();
    for decl in module.imports() {
        let key = key_of(decl.module)?;
        let namespace = scope.get_property(object, &key)?;
        let Value::Object(namespace) = namespace else {
            return Err(link_error(
                scope,
                &format!("the import object has no module named {:?}", decl.module),
            ));
        };
        let key = key_of(decl.name)?;
        let value = scope.get_property(&namespace, &key)?;
        match decl.kind {
            ImportKind::Func => {
                let Value::Object(function) = value else {
                    return Err(link_error(
                        scope,
                        &format!(
                            "{}.{} is not a function; importing anything else is not supported yet",
                            decl.module, decl.name
                        ),
                    ));
                };
                let Some(callable) = scope.as_callable(&function)? else {
                    return Err(link_error(
                        scope,
                        &format!("{}.{} is not a function", decl.module, decl.name),
                    ));
                };
                let module_name = decl.module.to_string();
                let field = decl.name.to_string();
                let expected_results = signatures
                    .import_funcs
                    .get(&(module_name.clone(), field.clone()))
                    .map(|sig| sig.results.clone())
                    .unwrap_or_default();
                imports.push(Import::func(
                    &module_name,
                    &field,
                    move |_caller, args, results| {
                        // A trap carries only a fixed message, so the JS exception itself is parked
                        // for the host function that started this run to pick up afterwards.
                        let Some(outcome) = running_scope(|scope| {
                            call_imported(scope, &callable, args, &expected_results)
                        }) else {
                            return Err(WasmError::trap("an import was called outside a wasm run"));
                        };
                        match outcome {
                            Ok(values) => {
                                for (slot, value) in results.iter_mut().zip(values) {
                                    *slot = value;
                                }
                                Ok(())
                            }
                            Err(error) => {
                                park_thrown(error);
                                Err(WasmError::trap("an imported function threw"))
                            }
                        }
                    },
                ));
            }
            kind => {
                return Err(link_error(
                    scope,
                    &format!(
                        "{}.{} is a {}; importing one needs a JS wrapper that does not exist yet",
                        decl.module,
                        decl.name,
                        match kind {
                            ImportKind::Memory => "memory",
                            ImportKind::Table => "table",
                            ImportKind::Global => "global",
                            _ => "tag",
                        }
                    ),
                ));
            }
        }
    }
    Ok(imports)
}

/// Call one JS function from inside a wasm run and turn its result into wasm values.
fn call_imported(
    scope: &mut Scope<'_>,
    callable: &CallableRef,
    args: &[wnjr_core::Value],
    expected_results: &[ValKind],
) -> Result<Vec<wnjr_core::Value>, RuntimeError> {
    let mut js_args = Vec::with_capacity(args.len());
    for value in args {
        js_args.push(from_wasm_value(scope, value)?);
    }
    let result = scope.call(callable, Value::Undefined, &js_args)?;
    match expected_results.len() {
        0 => Ok(Vec::new()),
        1 => Ok(vec![to_wasm_typed(scope, result, expected_results[0])?]),
        count => {
            let Value::Object(array) = &result else {
                return Err(type_error(scope, "expected an iterable result array"));
            };
            let mut out = Vec::with_capacity(count);
            for (index, &kind) in expected_results.iter().enumerate() {
                let item = scope.get_property(array, &PropertyKey::index(index as u32))?;
                out.push(to_wasm_typed(scope, item, kind)?);
            }
            Ok(out)
        }
    }
}

fn key_of(text: &str) -> Result<PropertyKey, RuntimeError> {
    Ok(PropertyKey::from_js_string(JsString::try_from_utf8(text)?))
}

/// An array of `[name, kind]` pairs, which is what the prelude walks.
fn pairs_to_array(scope: &mut Scope<'_>, pairs: &[(String, &str)]) -> Result<Value, RuntimeError> {
    let array = scope.new_array()?;
    for (index, (name, kind)) in pairs.iter().enumerate() {
        let pair = scope.new_array()?;
        let text = Value::String(JsString::try_from_utf8(name)?);
        scope.set_property(&pair, &PropertyKey::index(0), text.clone())?;
        let kind = Value::String(JsString::try_from_utf8(kind)?);
        scope.set_property(&pair, &PropertyKey::index(1), kind)?;
        scope.set_property(
            &array,
            &PropertyKey::index(index as u32),
            Value::Object(pair),
        )?;
    }
    Ok(Value::Object(array))
}

/// The JS arguments of an exported call, as wasm values.
///
/// An i32 is a JS number, an i64 is a BigInt, and the floats are numbers. The
/// engine sees no other kind from JS: a reference needs a table and a function
/// reference needs a closure, and neither is in this version.
/// Convert only the JS arguments declared by the WASM signature; extra arguments are ignored
/// and omitted arguments become `undefined` (spec-compliant ToWebAssemblyValue semantics).
fn to_wasm_args_typed(
    scope: &mut Scope<'_>,
    args: &Value,
    params: &[ValKind],
) -> Result<Vec<wnjr_core::Value>, RuntimeError> {
    let Value::Object(array) = args else {
        return Err(type_error(scope, "expected an array of arguments"));
    };
    let mut values = Vec::with_capacity(params.len());
    for (index, &kind) in params.iter().enumerate() {
        let value = scope.get_property(array, &PropertyKey::index(index as u32))?;
        values.push(to_wasm_typed(scope, value, kind)?);
    }
    Ok(values)
}

fn to_wasm_typed(
    scope: &mut Scope<'_>,
    value: Value,
    kind: ValKind,
) -> Result<wnjr_core::Value, RuntimeError> {
    match kind {
        ValKind::I32 => Ok(wnjr_core::Value::I32(f64_to_i32(js_to_f64(scope, value)?))),
        ValKind::I64 => Ok(wnjr_core::Value::I64(js_to_i64(scope, value)?)),
        ValKind::F32 => Ok(wnjr_core::Value::F32(js_to_f64(scope, value)? as f32)),
        ValKind::F64 => Ok(wnjr_core::Value::F64(js_to_f64(scope, value)?)),
        ValKind::Other => to_wasm_value(scope, value, 0),
    }
}

fn js_to_f64(scope: &mut Scope<'_>, value: Value) -> Result<f64, RuntimeError> {
    match value {
        Value::Int(number) => Ok(f64::from(number)),
        Value::Float(number) => Ok(number),
        Value::Bool(flag) => Ok(if flag { 1.0 } else { 0.0 }),
        Value::Null => Ok(0.0),
        Value::Undefined => Ok(f64::NAN),
        Value::BigInt(_) => Err(type_error(
            scope,
            "Cannot convert a BigInt value to a number",
        )),
        other => {
            let helper = global_helper(scope, "__wasm_to_number")?;
            match scope.call(&helper, Value::Undefined, &[other])? {
                Value::Int(number) => Ok(f64::from(number)),
                Value::Float(number) => Ok(number),
                _ => Ok(f64::NAN),
            }
        }
    }
}

fn js_to_i64(scope: &mut Scope<'_>, value: Value) -> Result<i64, RuntimeError> {
    match value {
        Value::BigInt(ref bi) => {
            if let Some(exact) = bi.as_i64() {
                return Ok(exact);
            }
            let wrapped = bi
                .as_int_n(64)
                .map_err(|e| type_error(scope, &format!("BigInt conversion failed: {e}")))?;
            wrapped
                .as_i64()
                .ok_or_else(|| type_error(scope, "BigInt out of i64 range"))
        }
        Value::Int(_) | Value::Float(_) | Value::Null | Value::Undefined => Err(type_error(
            scope,
            "Cannot convert non-BigInt number/null/undefined to an i64 WebAssembly value",
        )),
        other => {
            let helper = global_helper(scope, "__wasm_to_i64")?;
            let wrapped = scope.call(&helper, Value::Undefined, &[other])?;
            let Value::BigInt(bi) = wrapped else {
                return Err(type_error(scope, "Cannot convert value to a BigInt"));
            };
            bi.as_i64()
                .ok_or_else(|| type_error(scope, "BigInt conversion failed"))
        }
    }
}

fn global_helper(scope: &mut Scope<'_>, name: &str) -> Result<CallableRef, RuntimeError> {
    let global = scope.global_object()?;
    let key = key_of(name)?;
    let Value::Object(object) = scope.get_property(&global, &key)? else {
        return Err(scope.throw_error(
            NativeErrorKind::Internal,
            &format!("{name} is not installed"),
        ));
    };
    scope.as_callable(&object)?.ok_or_else(|| {
        scope.throw_error(
            NativeErrorKind::Internal,
            &format!("{name} is not callable"),
        )
    })
}

fn f64_to_i32(number: f64) -> i32 {
    if !number.is_finite() || number == 0.0 {
        return 0;
    }
    const TWO32: f64 = 4_294_967_296.0;
    let wrapped = number.trunc().rem_euclid(TWO32);
    if wrapped >= TWO32 {
        0
    } else {
        (wrapped as u32) as i32
    }
}

fn from_wasm_results(
    scope: &mut Scope<'_>,
    results: &[wnjr_core::Value],
) -> Result<Value, RuntimeError> {
    match results.len() {
        0 => Ok(Value::Undefined),
        1 => from_wasm_value(scope, &results[0]),
        _ => {
            let array = scope.new_array()?;
            for (index, item) in results.iter().enumerate() {
                let value = from_wasm_value(scope, item)?;
                scope.set_property(&array, &PropertyKey::index(index as u32), value)?;
            }
            Ok(Value::Object(array))
        }
    }
}

fn to_wasm_args(
    scope: &mut Scope<'_>,
    args: &Value,
) -> Result<Vec<wnjr_core::Value>, RuntimeError> {
    let Value::Object(array) = args else {
        return Err(type_error(scope, "expected an array of arguments"));
    };
    let mut values = Vec::new();
    for index in 0..64u32 {
        let key = PropertyKey::index(index);
        let value = scope.get_property(array, &key)?;
        if matches!(value, Value::Undefined) {
            let next = PropertyKey::index(index + 1);
            if matches!(scope.get_property(array, &next)?, Value::Undefined) {
                break;
            }
            values.push(wnjr_core::Value::I32(0));
            continue;
        }
        values.push(to_wasm_value(scope, value, index)?);
    }
    Ok(values)
}

fn to_wasm_value(
    scope: &mut Scope<'_>,
    value: Value,
    index: u32,
) -> Result<wnjr_core::Value, RuntimeError> {
    match value {
        Value::Int(number) => Ok(wnjr_core::Value::I32(number)),
        Value::Float(number) => Ok(wnjr_core::Value::F64(number)),
        Value::Bool(flag) => Ok(wnjr_core::Value::I32(i32::from(flag))),
        _ => Err(type_error(
            scope,
            &format!(
                "argument {index} is not a number; i64 arguments need BigInt, which this engine \
                 cannot convert yet"
            ),
        )),
    }
}

fn from_wasm_value(scope: &mut Scope<'_>, value: &wnjr_core::Value) -> Result<Value, RuntimeError> {
    match *value {
        wnjr_core::Value::I32(number) => Ok(Value::Int(number)),
        // An i64 crosses as a BigInt, as the JS API says. There is no i64
        // constructor on JsBigInt, so the decimal text is what it parses.
        wnjr_core::Value::I64(number) => {
            let text = number.to_string();
            let big = JsBigInt::parse_js_string(&text)
                .map_err(|_| RuntimeError::Invariant("an i64's decimal text is a BigInt"))?;
            Ok(Value::BigInt(big))
        }
        wnjr_core::Value::F32(number) => Ok(Value::Float(f64::from(number))),
        wnjr_core::Value::F64(number) => Ok(Value::Float(number)),
        _ => Err(type_error(scope, "this result type is not supported yet")),
    }
}

/// `WebAssembly.<name>.prototype`, for the host objects this module makes.
fn prototype_of(scope: &mut Scope<'_>, name: &str) -> Result<ObjectRef, RuntimeError> {
    let global = scope.global_object()?;
    let key = PropertyKey::from_js_string(JsString::from_static("WebAssembly"));
    let Value::Object(namespace) = scope.get_property(&global, &key)? else {
        return Err(scope.throw_error(NativeErrorKind::Internal, "WebAssembly is not installed"));
    };
    let key = PropertyKey::from_js_string(JsString::try_from_utf8(name)?);
    let Value::Object(constructor) = scope.get_property(&namespace, &key)? else {
        return Err(scope.throw_error(
            NativeErrorKind::Internal,
            &format!("WebAssembly.{name} is not a constructor"),
        ));
    };
    let key = PropertyKey::from_js_string(JsString::from_static("prototype"));
    let Value::Object(prototype) = scope.get_property(&constructor, &key)? else {
        return Err(scope.throw_error(
            NativeErrorKind::Internal,
            &format!("WebAssembly.{name}.prototype is not an object"),
        ));
    };
    Ok(prototype)
}

/// Parse the WASM module's binary sections (Type, Import, Function, Export) to extract
/// exact parameter and result types for imported, exported, and table-indexed functions.
fn parse_module_signatures(bytes: &[u8]) -> ModuleSignatures {
    let mut out = ModuleSignatures::default();
    if bytes.len() < 8 || &bytes[..4] != b"\0asm" || &bytes[4..8] != b"\x01\0\0\0" {
        return out;
    }
    let mut reader = WasmReader::new(&bytes[8..]);
    let mut types: Vec<Option<FuncSig>> = Vec::new();

    while !reader.is_empty() {
        let Some(section_id) = reader.read_byte() else {
            break;
        };
        let Some(section_len) = reader.read_u32() else {
            break;
        };
        let Some(section_bytes) = reader.read_bytes(section_len as usize) else {
            break;
        };
        let mut section = WasmReader::new(section_bytes);
        match section_id {
            1 => {
                let Some(count) = section.read_u32() else {
                    continue;
                };
                for _ in 0..count {
                    let Some(form) = section.read_byte() else {
                        break;
                    };
                    if form != 0x60 {
                        types.push(None);
                        break;
                    }
                    let Some(param_count) = section.read_u32() else {
                        break;
                    };
                    let mut params = Vec::with_capacity((param_count as usize).min(256));
                    for _ in 0..param_count {
                        let Some(kind) = section.read_valtype() else {
                            break;
                        };
                        params.push(kind);
                    }
                    let Some(result_count) = section.read_u32() else {
                        break;
                    };
                    let mut results = Vec::with_capacity((result_count as usize).min(64));
                    for _ in 0..result_count {
                        let Some(kind) = section.read_valtype() else {
                            break;
                        };
                        results.push(kind);
                    }
                    types.push(Some(FuncSig { params, results }));
                }
            }
            2 => {
                let Some(count) = section.read_u32() else {
                    continue;
                };
                for _ in 0..count {
                    let Some(module_name) = section.read_name() else {
                        break;
                    };
                    let Some(field_name) = section.read_name() else {
                        break;
                    };
                    let Some(kind) = section.read_byte() else {
                        break;
                    };
                    match kind {
                        0x00 => {
                            let Some(type_idx) = section.read_u32() else {
                                break;
                            };
                            let sig = types.get(type_idx as usize).cloned().flatten();
                            if let Some(ref s) = sig {
                                out.import_funcs
                                    .insert((module_name, field_name), s.clone());
                            }
                            out.func_types.push(sig);
                        }
                        0x01 => {
                            if section.read_valtype().is_none() || !section.skip_limits() {
                                break;
                            }
                        }
                        0x02 => {
                            if !section.skip_limits() {
                                break;
                            }
                        }
                        0x03 => {
                            if section.read_valtype().is_none() || section.read_byte().is_none() {
                                break;
                            }
                        }
                        0x04 => {
                            if section.read_byte().is_none() || section.read_u32().is_none() {
                                break;
                            }
                        }
                        _ => break,
                    }
                }
            }
            3 => {
                let Some(count) = section.read_u32() else {
                    continue;
                };
                for _ in 0..count {
                    let Some(type_idx) = section.read_u32() else {
                        break;
                    };
                    let sig = types.get(type_idx as usize).cloned().flatten();
                    out.func_types.push(sig);
                }
            }
            7 => {
                let Some(count) = section.read_u32() else {
                    continue;
                };
                for _ in 0..count {
                    let Some(name) = section.read_name() else {
                        break;
                    };
                    let Some(kind) = section.read_byte() else {
                        break;
                    };
                    let Some(index) = section.read_u32() else {
                        break;
                    };
                    if kind == 0x00 {
                        let idx = index as usize;
                        let sig = out.func_types.get(idx).cloned().flatten();
                        out.export_funcs.insert(name, (idx, sig));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

struct WasmReader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> WasmReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn is_empty(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn read_byte(&mut self) -> Option<u8> {
        let byte = *self.bytes.get(self.pos)?;
        self.pos += 1;
        Some(byte)
    }

    fn read_bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(len)?;
        if end > self.bytes.len() {
            return None;
        }
        let slice = &self.bytes[self.pos..end];
        self.pos = end;
        Some(slice)
    }

    fn read_u32(&mut self) -> Option<u32> {
        let mut result: u32 = 0;
        let mut shift = 0u32;
        for _ in 0..5 {
            let byte = self.read_byte()?;
            result |= u32::from(byte & 0x7f).checked_shl(shift)?;
            if byte & 0x80 == 0 {
                return Some(result);
            }
            shift += 7;
        }
        None
    }

    fn skip_sleb(&mut self) -> Option<()> {
        for _ in 0..5 {
            let byte = self.read_byte()?;
            if byte & 0x80 == 0 {
                return Some(());
            }
        }
        None
    }

    fn read_valtype(&mut self) -> Option<ValKind> {
        let byte = self.read_byte()?;
        if matches!(byte, 0x63 | 0x64) {
            self.skip_sleb()?;
            return Some(ValKind::Other);
        }
        Some(ValKind::from_byte(byte))
    }

    fn read_name(&mut self) -> Option<String> {
        let len = self.read_u32()? as usize;
        let bytes = self.read_bytes(len)?;
        Some(String::from_utf8_lossy(bytes).into_owned())
    }

    fn skip_u64(&mut self) -> bool {
        for _ in 0..10 {
            let Some(byte) = self.read_byte() else {
                return false;
            };
            if byte & 0x80 == 0 {
                return true;
            }
        }
        false
    }

    fn skip_limits(&mut self) -> bool {
        let Some(flags) = self.read_byte() else {
            return false;
        };
        if !self.skip_u64() {
            return false;
        }
        if (flags & 0x01) != 0 && !self.skip_u64() {
            return false;
        }
        true
    }
}
