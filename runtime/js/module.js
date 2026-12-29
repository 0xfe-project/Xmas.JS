(function () {
  // node:module. createRequire gives a function that serves the names the runtime ships, and the
  // files the compiler saw it asked for by literal (see `load` below).
  const builtinModules = ['assert', 'buffer', 'child_process', 'crypto', 'diagnostics_channel', 'events', 'fs', 'fs/promises', 'http2', 'os', 'path', 'path/posix', 'path/win32', 'perf_hooks', 'process', 'stream', 'stream/web', 'string_decoder', 'timers', 'timers/promises', 'tty', 'url', 'util', 'v8', 'zlib'];
  // Prefix-only builtins (matching Node 24: `node:sqlite` is never exposed as bare `sqlite`).
  const prefixOnlyShips = {
    'node:sqlite': () => globalThis.__node_sqlite_module,
  };
  const isBuiltin = (name) => {
    const s = String(name);
    if (Object.prototype.hasOwnProperty.call(prefixOnlyShips, s)) {
      return prefixOnlyShips[s]() !== undefined;
    }
    const bare = s.replace(/^node:/, '');
    return !bare.startsWith('node:') && builtinModules.includes(bare);
  };
  // Every module the runtime ships keeps its API on the global object under one of these names.
  // They are read lazily, when require() is called: this prelude installs before fs, crypto and
  // stream do, so reading them now would find nothing.
  const ships = {
    'assert': () => globalThis.assert,
    'buffer': () => globalThis.__buffer_module,
    'child_process': () => globalThis.__child_process_module,
    'crypto': () => globalThis.crypto,
    'diagnostics_channel': () => globalThis.__diagnostics_channel_module,
    'events': () => globalThis.__events_module,
    'fs': () => globalThis.fs,
    'fs/promises': () => globalThis.__fs_promises,
    'http2': () => globalThis.__http2_module,
    'os': () => globalThis.os,
    'path': () => globalThis.path,
    'path/posix': () => globalThis.path && globalThis.path.posix,
    'path/win32': () => globalThis.__path_win32,
    'perf_hooks': () => globalThis.__perf_hooks_module,
    'process': () => globalThis.process,
    'stream': () => globalThis.stream,
    'stream/web': () => globalThis.__stream_web,
    'string_decoder': () => globalThis.__string_decoder,
    'timers': () => globalThis.__timers_module,
    'timers/promises': () => globalThis.__timers_promises,
    'tty': () => globalThis.__tty_module,
    'url': () => globalThis.__url_module,
    'util': () => globalThis.util,
    'zlib': () => globalThis.__zlib_module,
  };

  // The CommonJS module table, shared by every require there is: the CommonJS shell's (see
  // runtime/src/cjs.rs, `wrap`), the ones createRequire makes, `module.require` and
  // `Module._cache`. It is keyed by resolved path and holds Module objects, as in node; a builtin
  // never goes in.
  //
  // Two other tables stand behind it. `registry` holds the record each CommonJS shell made when the
  // engine evaluated it: that is the module an `import` of the file sees, and its first run is the
  // one the shell starts in Node's order. `bodies` holds each shell's body as a function of a fresh
  // module, so a file taken out of the cache runs again when it is next required, the way node
  // reads it again.
  const registry = (globalThis[Symbol.for('xmas.cjs')] ??= new Map());
  const cache = Object.create(null);
  const bodies = new Map();
  const parents = new WeakMap();
  // The modules createRequire makes to stand for the file it was given. One of them asking for a
  // file first does not make it that file's parent: it is mostly an ES module asking for a file it
  // also imports, and node gives a file an ES module loaded no parent.
  const proxies = new WeakSet();
  const ownRequire = Symbol('xmas.cjs.require');
  const jsonRead = new Set();
  let mainModule;

  const dirname = (file) => {
    const at = Math.max(file.lastIndexOf('/'), file.lastIndexOf('\\'));
    if (at < 0) return '.';
    if (at === 0) return file[0];
    // `C:\file` stays `C:\`.
    if (at === 2 && file[1] === ':') return file.slice(0, 3);
    return file.slice(0, at);
  };

  // Where node would look for packages from `dir`: every ancestor's node_modules, deepest first,
  // skipping the ones that are node_modules themselves.
  const nodeModulePaths = (dir) => {
    const sep = dir.includes('\\') && !dir.includes('/') ? '\\' : '/';
    const parts = String(dir).split(/[\\/]/);
    while (parts.length > 1 && parts[parts.length - 1] === '') parts.pop();
    const paths = [];
    for (let end = parts.length; end > 0; end--) {
      if (parts[end - 1] === 'node_modules') continue;
      paths.push(parts.slice(0, end).join(sep) + sep + 'node_modules');
    }
    return paths;
  };

  const updateChildren = (parent, child, scan) => {
    const children = parent && parent.children;
    if (Array.isArray(children) && !(scan && children.includes(child))) children.push(child);
  };

  function Module(id = '', parent) {
    this.id = id;
    this.path = dirname(id);
    this.exports = {};
    parents.set(this, parent);
    updateChildren(parent, this, false);
    this.filename = null;
    this.loaded = false;
    this.children = [];
  }
  Object.defineProperty(Module.prototype, 'parent', {
    get() { return parents.get(this); },
    set(value) { parents.set(this, value); },
    configurable: true,
  });
  Module.prototype.require = function (id) {
    if (typeof id !== 'string' || id === '') {
      throw Object.assign(new TypeError('The "id" argument must be a non-empty string'), { code: 'ERR_INVALID_ARG_VALUE' });
    }
    const own = this[ownRequire];
    return own ? own(id) : requireFrom(this, this.filename, id);
  };
  Module._cache = cache;
  Module.Module = Module;
  Module._nodeModulePaths = nodeModulePaths;

  const fileModule = (path, parent) => {
    const module = new Module(path, parent);
    module.filename = path;
    module.paths = nodeModulePaths(dirname(path));
    return module;
  };

  // A record the shell's own run fills in. Its working parts stay out of `Object.keys(module)`.
  const record = (path) => {
    let module = registry.get(path);
    if (module) return module;
    module = fileModule(path, undefined);
    parents.delete(module);
    for (const name of ['cjs', '__exec', '__sync', '__started', '__wait']) {
      Object.defineProperty(module, name, { value: undefined, writable: true, configurable: true, enumerable: false });
    }
    registry.set(path, module);
    cache[path] = module;
    return module;
  };

  // A module whose run threw is taken out again, as node does: the next require tries afresh.
  const drop = (module) => {
    const path = module.filename;
    if (path != null && cache[path] === module) delete cache[path];
    const parent = parents.get(module);
    if (parent && Array.isArray(parent.children)) {
      const at = parent.children.lastIndexOf(module);
      if (at >= 0) parent.children.splice(at, 1);
    }
  };

  const fresh = (path, parent, body) => {
    const module = fileModule(path, parent);
    cache[path] = module;
    let done = false;
    try {
      body(module);
      done = true;
    } finally {
      if (!done) drop(module);
    }
    module.loaded = true;
    return module.exports;
  };

  const notLoaded = (path, name) => Object.assign(
    new Error("Cannot require '" + name + "' (" + path + "): require is resolved by static scan, so the specifier must be a string literal (or the file required elsewhere first)"),
    { code: 'MODULE_NOT_FOUND' },
  );

  // require() of the file at `path`, for `parent`. `ns` is the namespace the static scan imported
  // for it, when there is one.
  const miss = Symbol('xmas.cjs.miss');
  const loadPath = (path, parent, ns, name, soft) => {
    const cached = cache[path];
    if (cached !== undefined) {
      const first = registry.get(path) === cached;
      if (first && parent !== undefined && !proxies.has(parent) && !parents.has(cached)) parents.set(cached, parent);
      updateChildren(parent, cached, true);
      // The shell's own run, in the order the requires ask for it (a cycle defers it).
      if (first && cached.__exec && !cached.__started) return cached.__exec();
      return cached != null ? cached.exports : undefined;
    }
    const body = bodies.get(path);
    if (body) return fresh(path, parent, body);
    const shell = registry.get(path);
    if (shell && shell.cjs) return shell.__exec ? shell.__exec() : shell.exports;
    let exports;
    if (path.endsWith('.json')) {
      const fs = globalThis.fs;
      if (jsonRead.has(path) && fs && typeof fs.readFileSync === 'function') {
        exports = JSON.parse(String(fs.readFileSync(path, 'utf8')).replace(/^\uFEFF/, ''));
      } else if (ns !== undefined) {
        exports = ns.default;
      } else {
        if (soft) return miss;
        throw notLoaded(path, name);
      }
      jsonRead.add(path);
    } else {
      if (ns === undefined) {
        if (soft) return miss;
        throw notLoaded(path, name);
      }
      try {
        void ns.default;
        exports = ns;
      } catch (error) {
        // A CommonJS file in a cycle whose shell has not run yet: its exports as they stand.
        if (error instanceof ReferenceError) {
          const early = record(path);
          if (parent !== undefined && !proxies.has(parent) && !parents.has(early)) parents.set(early, parent);
          updateChildren(parent, early, true);
          return early.exports;
        }
        throw error;
      }
    }
    const module = fileModule(path, parent);
    module.exports = exports;
    module.loaded = true;
    cache[path] = module;
    return exports;
  };

  // require() by a name only known when the call is made: a file already in the table, or one whose
  // shell has run somewhere, is there to be had. `soft` answers `miss` rather than throwing when
  // there is nothing to be had, so the caller can say why in its own words.
  const requireFrom = (parent, from, name, soft) => {
    const stand = cachedBuiltin(name);
    if (stand !== miss) return stand;
    const found = lookup(name);
    if (found !== undefined) return found;
    let path;
    try {
      path = __xmas_require_resolve(from || 'file:///', String(name));
    } catch (error) {
      if (soft) return miss;
      const code = typeof name === 'string' && name.startsWith('node:') ? 'ERR_UNKNOWN_BUILTIN_MODULE' : 'MODULE_NOT_FOUND';
      throw Object.assign(new Error("Cannot find module '" + name + "'" + (error && error.message ? ': ' + error.message : '')), { code });
    }
    return loadPath(path, parent, undefined, name, soft);
  };

  const lookup = (name) => {
    const s = String(name);
    if (Object.prototype.hasOwnProperty.call(prefixOnlyShips, s)) {
      return prefixOnlyShips[s]();
    }
    const bare = s.replace(/^node:/, '');
    if (!Object.prototype.hasOwnProperty.call(ships, bare)) return undefined;
    return ships[bare]();
  };

  // A builtin asked for by its bare name: node looks in the cache first, so a file can stand in
  // for one there. `node:fs` always gets the builtin.
  const cachedBuiltin = (name) => {
    if (typeof name !== 'string' || name.startsWith('node:') || !isBuiltin(name)) return miss;
    const cached = cache[name];
    return cached !== undefined && cached !== null ? cached.exports : miss;
  };

  globalThis[Symbol.for('xmas.cjs.rt')] = {
    builtin: cachedBuiltin,
    cache,
    record,
    drop,
    // The shell's body, to run again for a fresh module once the file leaves the cache.
    define(path, body) { bodies.set(path, body); },
    // The module the program started at.
    setMain(module) {
      module.id = '.';
      parents.set(module, null);
      mainModule = module;
    },
    main: () => mainModule,
    own(module, require) {
      if (module) Object.defineProperty(module, ownRequire, { value: require, writable: true, configurable: true });
    },
    load: loadPath,
    dynamic: requireFrom,
    miss,
  };

  // A file a createRequire'd require asks for. Nothing can be loaded while code runs, so the
  // compiler did it beforehand: every literal call on a createRequire result is imported ahead of
  // the module that makes it, and its namespace filed under the resolved path (runtime/src/cjs.rs,
  // created_requires). What comes back is what the CommonJS shell's own require gives for the same
  // file, out of the same table.
  const load = (path, name, parent) => {
    const loaded = globalThis[Symbol.for('xmas.cjs.ns')];
    const ns = loaded && (loaded.get(path) ?? loaded.get(String(name)));
    return loadPath(path, parent, ns, name);
  };

  // `file:///a/b.js` as `/a/b.js` (`file:///C:/a` as `C:/a`); anything else as it is.
  const pathOf = (from) => {
    if (!from.startsWith('file:')) return from;
    try {
      const path = decodeURIComponent(new URL(from).pathname);
      return /^\/[A-Za-z]:/.test(path) ? path.slice(1) : path;
    } catch {
      return from;
    }
  };

  // A runtime-made require serves the modules the runtime ships: a package that asks for "fs" by
  // name wants this runtime's fs, and there is no file on disk behind that name to scan for.
  // Anything else is a file, found by the resolver and served from what was loaded ahead of time.
  const createRequire = (filename) => {
    // The module a createRequire'd require is relative to: this is what makes 'package.json' and
    // './sibling.js' resolve the way they do next to the file that asked.
    // A URL object (`createRequire(new URL(import.meta.url))`) names the same place as its href.
    const named = filename !== null && typeof filename === 'object' && typeof filename.href === 'string'
      ? filename.href
      : filename;
    const from = typeof named === 'string' && named.length > 0
      ? named
      : (globalThis.__xmas_main_url || 'file:///');

    // The module this require stands for, as in node: not in the cache, but its children are the
    // files it asked for.
    const parent = fileModule(pathOf(from), undefined);
    proxies.add(parent);

    const where = (name) => {
      if (typeof __xmas_require_resolve !== 'function') return undefined;
      try {
        return __xmas_require_resolve(from, String(name));
      } catch {
        return undefined;
      }
    };

    const require = (name) => {
      const stand = cachedBuiltin(name);
      if (stand !== miss) return stand;
      const found = lookup(name);
      if (found !== undefined) return found;
      const path = where(name);
      if (path !== undefined) return load(path, name, parent);
      const code = typeof name === 'string' && name.startsWith('node:') ? 'ERR_UNKNOWN_BUILTIN_MODULE' : 'MODULE_NOT_FOUND';
      throw Object.assign(
        new Error("Cannot require '" + name + "': no such module"),
        { code },
      );
    };
    require.resolve = (name) => {
      const path = where(name);
      if (path !== undefined) return path;
      if (lookup(name) !== undefined) {
        const s = String(name);
        return Object.prototype.hasOwnProperty.call(prefixOnlyShips, s) ? s : s.replace(/^node:/, '');
      }
      throw Object.assign(new Error("Cannot resolve '" + name + "'"), { code: 'MODULE_NOT_FOUND' });
    };
    require.cache = cache;
    Object.defineProperty(require, 'main', { get: () => mainModule, set(value) { mainModule = value; }, enumerable: true, configurable: true });
    return require;
  };

  // node:module is the Module class, with the rest hung on it.
  Module.builtinModules = builtinModules;
  Module.isBuiltin = isBuiltin;
  Module.createRequire = createRequire;
  globalThis.__module_module = Module;
})();
