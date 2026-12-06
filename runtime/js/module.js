(function () {
  // node:module. createRequire gives a function that serves the names the runtime ships, and the
  // files the compiler saw it asked for by literal (see `load` below).
  const builtinModules = ['assert', 'buffer', 'child_process', 'crypto', 'diagnostics_channel', 'events', 'fs', 'fs/promises', 'os', 'path', 'path/posix', 'path/win32', 'perf_hooks', 'process', 'stream', 'stream/web', 'string_decoder', 'timers', 'timers/promises', 'tty', 'url', 'util', 'v8', 'zlib'];
  const isBuiltin = (name) => builtinModules.includes(String(name).replace(/^node:/, ''));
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

  // A file on disk. Nothing can be loaded while code runs, so the compiler did it beforehand: every
  // literal call on a createRequire result is imported ahead of the module that makes it, and its
  // namespace filed under the resolved path (runtime/src/cjs.rs, created_requires). What comes back
  // is what the CommonJS shell's own require gives for the same file.
  const load = (path, name) => {
    const loaded = globalThis[Symbol.for('xmas.cjs.ns')];
    const ns = loaded && (loaded.get(path) ?? loaded.get(String(name)));
    if (ns === undefined) {
      throw Object.assign(
        new Error("Cannot require '" + name + "' (" + path + "): a createRequire'd require is resolved by static scan, so it must be called by the name createRequire's result was bound to, with a string literal"),
        { code: 'MODULE_NOT_FOUND' },
      );
    }
    const registry = globalThis[Symbol.for('xmas.cjs')];
    const record = registry && registry.get(path);
    if (record && record.cjs) return record.__exec ? record.__exec() : record.exports;
    if (path.endsWith('.json')) return ns.default;
    try {
      void ns.default;
      return ns;
    } catch (error) {
      // A CommonJS file in a cycle whose body has not run yet: its exports as they stand.
      if (error instanceof ReferenceError && record) return record.exports;
      throw error;
    }
  };

  // A runtime-made require serves the modules the runtime ships: a package that asks for "fs" by
  // name wants this runtime's fs, and there is no file on disk behind that name to scan for.
  // Anything else is a file, found by the resolver and served from what was loaded ahead of time.
  const createRequire = (filename) => {
    const lookup = (name) => {
      const bare = String(name).replace(/^node:/, '');
      if (!Object.prototype.hasOwnProperty.call(ships, bare)) return undefined;
      return ships[bare]();
    };

    // The module a createRequire'd require is relative to: this is what makes 'package.json' and
    // './sibling.js' resolve the way they do next to the file that asked.
    // A URL object (`createRequire(new URL(import.meta.url))`) names the same place as its href.
    const named = filename !== null && typeof filename === 'object' && typeof filename.href === 'string'
      ? filename.href
      : filename;
    const from = typeof named === 'string' && named.length > 0
      ? named
      : (globalThis.__xmas_main_url || 'file:///');

    const where = (name) => {
      if (typeof __xmas_require_resolve !== 'function') return undefined;
      try {
        return __xmas_require_resolve(from, String(name));
      } catch {
        return undefined;
      }
    };

    const require = (name) => {
      const found = lookup(name);
      if (found !== undefined) return found;
      const path = where(name);
      if (path !== undefined) return load(path, name);
      throw Object.assign(
        new Error("Cannot require '" + name + "': no such module"),
        { code: 'MODULE_NOT_FOUND' },
      );
    };
    require.resolve = (name) => {
      const path = where(name);
      if (path !== undefined) return path;
      if (lookup(name) !== undefined) return String(name).replace(/^node:/, '');
      throw Object.assign(new Error("Cannot resolve '" + name + "'"), { code: 'MODULE_NOT_FOUND' });
    };
    require.cache = Object.create(null);
    require.main = undefined;
    return require;
  };

  globalThis.__module_module = { builtinModules, isBuiltin, createRequire };
})();
