//! `cc()`: C source compiled in memory by TinyCC (third_party/tinycc, built by build.rs), and its
//! symbols bound like a library's. See docs/ffi.md.

use std::ffi::{CStr, CString, c_char, c_int, c_void};

#[repr(C)]
struct TccState {
    _private: [u8; 0],
}

/// `TCC_OUTPUT_MEMORY` in libtcc.h.
const OUTPUT_MEMORY: c_int = 1;

unsafe extern "C" {
    fn tcc_new() -> *mut TccState;
    fn tcc_delete(state: *mut TccState);
    fn tcc_set_error_func(
        state: *mut TccState,
        opaque: *mut c_void,
        func: unsafe extern "C" fn(*mut c_void, *const c_char),
    );
    fn tcc_set_options(state: *mut TccState, options: *const c_char) -> c_int;
    fn tcc_set_output_type(state: *mut TccState, kind: c_int) -> c_int;
    fn tcc_add_include_path(state: *mut TccState, path: *const c_char) -> c_int;
    fn tcc_define_symbol(state: *mut TccState, name: *const c_char, value: *const c_char);
    fn tcc_add_file(state: *mut TccState, path: *const c_char) -> c_int;
    fn tcc_relocate(state: *mut TccState) -> c_int;
    fn tcc_get_symbol(state: *mut TccState, name: *const c_char) -> *mut c_void;
    fn xmas_tcc_nostdlib(state: *mut TccState);
}

/// Code TinyCC compiled into memory. It lives, and its functions can be called, until it drops.
pub(super) struct Compiled {
    state: *mut TccState,
}

impl Drop for Compiled {
    fn drop(&mut self) {
        // SAFETY: `state` came from tcc_new and is deleted once, here.
        unsafe { tcc_delete(self.state) };
    }
}

impl Compiled {
    pub(super) fn symbol(&self, name: &str) -> Option<usize> {
        let name = CString::new(name).ok()?;
        // SAFETY: the state is relocated, which is when tcc_get_symbol answers.
        let found = unsafe { tcc_get_symbol(self.state, name.as_ptr()) };
        (!found.is_null()).then_some(found as usize)
    }
}

/// What `cc()` was asked for.
pub(super) struct Request {
    pub sources: Vec<String>,
    pub includes: Vec<String>,
    pub defines: Vec<(String, String)>,
    pub flags: Vec<String>,
}

/// TinyCC's diagnostics, collected for the error a failed compile throws.
unsafe extern "C" fn collect(opaque: *mut c_void, message: *const c_char) {
    // SAFETY: `opaque` is the Vec compile() passed, alive for the whole compile; tcc hands a
    // NUL-terminated message.
    let messages = unsafe { &mut *(opaque as *mut Vec<String>) };
    messages.push(unsafe { CStr::from_ptr(message) }.to_string_lossy().into_owned());
}

fn c(text: &str, what: &str) -> Result<CString, String> {
    CString::new(text).map_err(|_| format!("cc: {what} contains a NUL byte"))
}

pub(super) fn compile(request: &Request) -> Result<Compiled, String> {
    // Boxed so its address is stable while tcc holds it.
    let mut messages: Box<Vec<String>> = Box::default();
    // SAFETY: tcc_new has no preconditions; a null state is out of memory.
    let state = unsafe { tcc_new() };
    if state.is_null() {
        return Err("cc: TinyCC could not start".into());
    }
    let compiled = Compiled { state };
    let failed = |messages: &Vec<String>, what: &str| -> String {
        if messages.is_empty() { format!("cc: {what}") } else { format!("cc: {what}:\n{}", messages.join("\n")) }
    };
    // SAFETY: every call below is on a live state, with NUL-terminated strings that outlive it.
    unsafe {
        tcc_set_error_func(state, &mut *messages as *mut Vec<String> as *mut c_void, collect);
        tcc_set_output_type(state, OUTPUT_MEMORY);
        let base = c("-std=c11", "flags")?;
        tcc_set_options(state, base.as_ptr());
        xmas_tcc_nostdlib(state);
        for flag in &request.flags {
            let flag = c(flag, "a flag")?;
            if tcc_set_options(state, flag.as_ptr()) < 0 {
                return Err(failed(&messages, "a flag was refused"));
            }
        }
        for path in &request.includes {
            let path = c(path, "an include path")?;
            tcc_add_include_path(state, path.as_ptr());
        }
        for (name, value) in &request.defines {
            let name = c(name, "a define")?;
            let value = c(value, "a define")?;
            tcc_define_symbol(state, name.as_ptr(), value.as_ptr());
        }
        for source in &request.sources {
            let path = c(source, "a source path")?;
            if tcc_add_file(state, path.as_ptr()) < 0 {
                return Err(failed(&messages, &format!("{source} did not compile")));
            }
        }
        if tcc_relocate(state) < 0 {
            return Err(failed(&messages, "linking failed"));
        }
    }
    // The error function is not called once the state is relocated; the messages can go.
    drop(messages);
    Ok(compiled)
}
