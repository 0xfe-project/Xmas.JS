(function () {
  // xmas:ffi, in the shape of bun:ffi. The calls, the closures and every touch of raw memory are
  // native (src/modules/ffi.rs); what is here is the API scripts see: the type names, the parsing of
  // declarations, CString, read, toBuffer.

  // Bun's FFIType numbering and every name Bun accepts for each type.
  const FFIType = {
    char: 0,
    int8_t: 1, i8: 1,
    uint8_t: 2, u8: 2,
    int16_t: 3, i16: 3,
    uint16_t: 4, u16: 4,
    int32_t: 5, i32: 5, int: 5,
    uint32_t: 6, u32: 6,
    int64_t: 7, i64: 7, isize: 7,
    uint64_t: 8, u64: 8, usize: 8,
    double: 9, f64: 9,
    float: 10, f32: 10,
    bool: 11,
    ptr: 12, pointer: 12, 'void*': 12, 'char*': 12,
    void: 13,
    cstring: 14,
    i64_fast: 15,
    u64_fast: 16,
    function: 17, fn: 17, callback: 17,
    napi_env: 18,
    napi_value: 19,
    buffer: 20,
  };
  Object.freeze(FFIType);
  const NAMES = new Map(Object.entries(FFIType));
  const CODES = new Set(Object.values(FFIType));

  function typeCode(type, where) {
    if (type === undefined) return FFIType.void;
    let code;
    if (typeof type === 'number') code = CODES.has(type) ? type : undefined;
    else if (typeof type === 'string') code = NAMES.get(type);
    if (code === undefined) {
      throw new TypeError(`${where}: unknown FFI type ${typeof type === 'string' ? JSON.stringify(type) : String(type)}`);
    }
    if (code === FFIType.napi_env || code === FFIType.napi_value) {
      throw new TypeError(`${where}: napi_env and napi_value are not supported by xmas:ffi`);
    }
    return code;
  }

  function signatureOf(name, declaration) {
    if (declaration === null || typeof declaration !== 'object') {
      throw new TypeError(`${name}: a symbol is declared as { args, returns }`);
    }
    const args = declaration.args === undefined ? [] : declaration.args;
    if (!Array.isArray(args)) throw new TypeError(`${name}: args must be an array of FFI types`);
    return {
      args: args.map((type, index) => typeCode(type, `${name} argument ${index}`)),
      returns: typeCode(declaration.returns, `${name} return type`),
    };
  }

  function library(id, declarations, address) {
    if (declarations === null || typeof declarations !== 'object') {
      __ffi_close(id);
      throw new TypeError('symbols must be an object of { name: { args, returns } }');
    }
    const symbols = {};
    try {
      for (const name of Object.keys(declarations)) {
        const declaration = declarations[name];
        const { args, returns } = signatureOf(name, declaration);
        const at = address(name, declaration);
        const bound = __ffi_bind(id, at, name, args, returns);
        // Bun puts the function's address on it, and code passes it on to C as a function pointer.
        Object.defineProperty(bound, 'ptr', { value: typeof at === 'bigint' ? Number(at) : at, enumerable: true });
        symbols[name] = bound;
      }
    } catch (error) {
      __ffi_close(id);
      throw error;
    }
    let open = true;
    return {
      symbols,
      close() {
        if (!open) return;
        open = false;
        __ffi_close(id);
      },
    };
  }

  function dlopen(path, symbols) {
    if (path instanceof URL) path = path.pathname;
    if (path !== null && path !== undefined && typeof path !== 'string') {
      throw new TypeError('dlopen: path must be a string');
    }
    const id = __ffi_open(path);
    if (typeof id === 'string') throw new Error(id);
    // Bun looks a symbol up by its key; a declared `ptr` is linkSymbols's, not dlopen's.
    return library(id, symbols, (name) => __ffi_symbol(id, name));
  }

  // cc({ source, symbols, include?, define?, flags? }): the C at `source` (a path, a file: URL, or
  // an array of them) compiled in memory by TinyCC, and its functions bound as dlopen binds a
  // library's. Only builds that have TinyCC define __ffi_cc.
  const list = (value, what) => {
    if (value === undefined || value === null) return [];
    const items = Array.isArray(value) ? value : [value];
    return items.map((item) => {
      if (item instanceof URL) return decodeURIComponent(item.pathname.replace(/^\/([A-Za-z]:)/, '$1'));
      if (typeof item !== 'string') throw new TypeError(`cc: ${what} must be a string or an array of strings`);
      if (item.startsWith('file:')) return decodeURIComponent(new URL(item).pathname.replace(/^\/([A-Za-z]:)/, '$1'));
      return item;
    });
  };

  function cc(options) {
    if (typeof __ffi_cc !== 'function') {
      throw new Error('cc() is not in this build of xmas: TinyCC has no code generator for this CPU');
    }
    if (options === null || typeof options !== 'object') {
      throw new TypeError('cc needs { source, symbols }');
    }
    if (options.library !== undefined && options.library !== null &&
        !(Array.isArray(options.library) && options.library.length === 0)) {
      throw new TypeError(
        'cc: library is not supported by xmas:ffi; dlopen the library and pass the C code its function pointers (see docs/ffi.md)',
      );
    }
    const sources = list(options.source, 'source');
    if (sources.length === 0) throw new TypeError('cc needs a source');
    const includes = list(options.include, 'include');
    const defines = [];
    if (options.define !== undefined && options.define !== null) {
      if (typeof options.define !== 'object') throw new TypeError('cc: define must be an object');
      for (const [name, value] of Object.entries(options.define)) defines.push(String(name), value === undefined || value === null ? '' : String(value));
    }
    const flags = options.flags === undefined || options.flags === null
      ? []
      : (Array.isArray(options.flags) ? options.flags : String(options.flags).split(/\s+/)).map(String).filter(Boolean);
    const id = __ffi_cc(sources, includes, defines, flags);
    if (typeof id === 'string') throw new Error(id);
    return library(id, options.symbols, (name) => __ffi_symbol(id, name));
  }

  function linkSymbols(symbols) {
    const id = __ffi_link();
    return library(id, symbols, (name, declaration) => {
      if (declaration.ptr === undefined || declaration.ptr === null) {
        throw new TypeError(`${name}: linkSymbols needs a ptr for every symbol`);
      }
      return declaration.ptr;
    });
  }

  function CFunction(declaration) {
    const { symbols, close } = linkSymbols({ fn: declaration });
    const fn = symbols.fn;
    fn.close = close;
    return fn;
  }

  class JSCallback {
    #id;
    #ptr;
    #threadsafe;
    constructor(callback, definition) {
      if (typeof callback !== 'function') throw new TypeError('JSCallback needs a function');
      definition = definition ?? {};
      const threadsafe = Boolean(definition.threadsafe);
      const { args, returns } = signatureOf('JSCallback', definition);
      const [id, address] = __ffi_callback(callback, args, returns, threadsafe);
      this.#id = id;
      this.#ptr = address;
      this.#threadsafe = threadsafe;
    }
    get ptr() {
      return this.#ptr;
    }
    get threadsafe() {
      return this.#threadsafe;
    }
    close() {
      if (this.#ptr === null) return;
      __ffi_callback_close(this.#id);
      this.#ptr = null;
    }
    [Symbol.dispose]() {
      this.close();
    }
  }

  function ptr(view, byteOffset) {
    const base = __ffi_ptr(view);
    if (byteOffset === undefined) return base;
    if (typeof byteOffset !== 'number' || !Number.isInteger(byteOffset)) {
      throw new TypeError('ptr: byteOffset must be an integer');
    }
    return base + byteOffset;
  }

  function toArrayBuffer(pointer, byteOffset, byteLength, context, deallocator) {
    return __ffi_to_array_buffer(pointer, byteOffset, byteLength, context, deallocator);
  }

  function toBuffer(pointer, byteOffset, byteLength, context, deallocator) {
    return Buffer.from(toArrayBuffer(pointer, byteOffset, byteLength, context, deallocator));
  }

  class CString extends String {
    constructor(pointer, byteOffset, byteLength) {
      const offset = byteOffset ?? 0;
      const length = byteLength ?? __ffi_strlen(pointer, offset);
      super(__ffi_cstring(pointer, offset, length));
      this.ptr = pointer;
      this.byteOffset = offset;
      this.byteLength = length;
    }
  }

  const read = {};
  for (const [name, code] of [
    ['i8', FFIType.i8], ['u8', FFIType.u8],
    ['i16', FFIType.i16], ['u16', FFIType.u16],
    ['i32', FFIType.i32], ['u32', FFIType.u32],
    ['i64', FFIType.i64], ['u64', FFIType.u64],
    ['f32', FFIType.f32], ['f64', FFIType.f64],
    ['ptr', FFIType.ptr], ['intptr', FFIType.i64_fast],
  ]) {
    read[name] = (pointer, byteOffset) => __ffi_read(code, pointer, byteOffset);
  }
  Object.freeze(read);

  const platform = __ffi_platform;
  const suffix = platform === 'win32' ? 'dll' : platform === 'darwin' ? 'dylib' : 'so';

  const ffi = {
    dlopen,
    cc,
    linkSymbols,
    CFunction,
    FFIType,
    JSCallback,
    CString,
    ptr,
    toArrayBuffer,
    toBuffer,
    read,
    suffix,
  };
  globalThis.__ffi_module = { ...ffi, default: ffi };
})();
