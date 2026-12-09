(function () {
  // What is read back is an ArrayBuffer; to get a Buffer, wrap it with Buffer.from
  const wrap = (buffer) => Buffer.from(buffer);
  const textOf = (buffer, encoding) => Buffer.from(buffer).toString(encoding || 'utf8');
  const pathOf = (path) => (path instanceof URL ? globalThis.__url_module.fileURLToPath(path) : String(path));
  const mkdirArgs = (options) => {
    if (typeof options === 'number') return [false, options];
    if (options && typeof options === 'object') {
      const recursive = !!options.recursive;
      const rawMode = options.mode;
      const mode = rawMode === undefined || rawMode === null
        ? -1
        : (typeof rawMode === 'number' ? rawMode : parseInt(String(rawMode), 8));
      return [recursive, Number.isFinite(mode) && mode >= 0 ? mode : -1];
    }
    return [false, -1];
  };
  const dataOf = (data, encoding) => typeof data === "string" ? Buffer.from(data, encoding || "utf8") : Buffer.from(data);

  const constants = JSON.parse(__fs_constants());
  class Stats {
    constructor(info) {
      Object.assign(this, info);
      this.atime = new Date(info.atimeMs);
      this.mtime = new Date(info.mtimeMs);
      this.ctime = new Date(info.ctimeMs);
      this.birthtime = new Date(info.birthtimeMs);
    }
    _is(type) { return (this.mode & constants.S_IFMT) === type; }
    isFile() { return this._is(constants.S_IFREG); }
    isDirectory() { return this._is(constants.S_IFDIR); }
    isSymbolicLink() { return this._is(constants.S_IFLNK); }
    isFIFO() { return this._is(0o010000); }
    isSocket() { return this._is(0o140000); }
    isCharacterDevice() { return this._is(0o020000); }
    isBlockDevice() { return this._is(0o060000); }
  }
  class Dirent {
    constructor(name, parentPath, item) { this.name = name; this.parentPath = parentPath; this.path = parentPath; this._item = item; }
    isFile() { return !this._item.dir && !this._item.link; }
    isDirectory() { return !!this._item.dir; }
    isSymbolicLink() { return !!this._item.link; }
    isFIFO() { return false; }
    isSocket() { return false; }
    isCharacterDevice() { return false; }
    isBlockDevice() { return false; }
  }
  const direntsOf = (json, parent) => JSON.parse(json).map((item) => new Dirent(item.name, parent, item));

  const readAll = (fd) => {
    const chunks = [];
    for (;;) {
      const chunk = new Uint8Array(__fs_read_sync(fd, 65536, -1));
      if (chunk.length === 0) break;
      chunks.push(chunk);
    }
    return Buffer.concat(chunks);
  };
  class FileHandle {
    constructor(fd) { this.fd = fd; }
    async read(buffer, offset = 0, length, position = null) {
      const bytesRead = sync.readSync(this.fd, buffer, offset, length, position);
      return { bytesRead, buffer };
    }
    async write(data, ...rest) {
      const bytesWritten = sync.writeSync(this.fd, data, ...rest);
      return { bytesWritten, buffer: data };
    }
    async readFile(options) {
      const encoding = typeof options === 'string' ? options : options && options.encoding;
      const all = readAll(this.fd);
      return encoding ? all.toString(encoding) : all;
    }
    async writeFile(data, options) {
      const encoding = typeof options === 'string' ? options : options && options.encoding;
      sync.writeSync(this.fd, dataOf(data, encoding));
    }
    async appendFile(data, options) { return this.writeFile(data, options); }
    async stat() { return sync.fstatSync(this.fd); }
    async sync() { sync.fsyncSync(this.fd); }
    async datasync() { sync.fdatasyncSync(this.fd); }
    async truncate(length = 0) { sync.ftruncateSync(this.fd, length); }
    async close() { if (this.fd >= 0) { __fs_close_sync(this.fd); this.fd = -1; } }
    async [Symbol.asyncDispose]() { return this.close(); }
  }

  // Host errors arrive as 'ENOENT: message'; Node's carry the same text as error.code.
  const coded = (error) => {
    if (error && typeof error.message === 'string' && error.code === undefined) {
      const m = /^([A-Z][A-Z0-9]{1,15}): /.exec(error.message);
      if (m) error.code = m[1];
    }
    return error;
  };
  for (const key of Object.getOwnPropertyNames(FileHandle.prototype)) {
    const original = FileHandle.prototype[key];
    if (key === 'constructor' || typeof original !== 'function') continue;
    FileHandle.prototype[key] = async function (...args) {
      try { return await original.apply(this, args); } catch (error) { throw coded(error); }
    };
  }

  const promises = {
    readFile(path, options) {
      const encoding = typeof options === 'string' ? options : options && options.encoding;
      return __fs_read_file(pathOf(path)).then((buffer) => encoding ? textOf(buffer, encoding) : wrap(buffer));
    },
    writeFile(path, data, options) {
      const encoding = typeof options === 'string' ? options : options && options.encoding;
      return __fs_write_file(pathOf(path), dataOf(data), false, encoding || 'utf8');
    },
    appendFile(path, data, options) {
      const encoding = typeof options === 'string' ? options : options && options.encoding;
      return __fs_write_file(pathOf(path), dataOf(data), true, encoding || 'utf8');
    },
    mkdir(path, options) {
      const [recursive, mode] = mkdirArgs(options);
      return __fs_mkdir(pathOf(path), recursive, mode);
    },
    rm(path, options) {
      const settings = options || {};
      return __fs_rm(pathOf(path), !!settings.recursive, !!settings.force);
    },
    unlink(path) { return __fs_rm(pathOf(path), false, false); },
    rmdir(path, options) {
      return __fs_rmdir(pathOf(path), !!(options && options.recursive));
    },
    rename(from, to) { return __fs_rename(pathOf(from), pathOf(to)); },
    copyFile(from, to) { return __fs_copy(pathOf(from), pathOf(to)); },
    realpath(path) { return __fs_realpath(pathOf(path)); },
    readdir(path, options) {
      const withTypes = !!(options && typeof options === 'object' && options.withFileTypes);
      const parent = pathOf(path);
      return __fs_readdir(parent).then((json) => withTypes ? direntsOf(json, parent) : JSON.parse(json).map((item) => item.name));
    },
    stat(path) { return __fs_stat(pathOf(path)).then((json) => new Stats(JSON.parse(json))); },
    lstat(path) { return __fs_lstat(pathOf(path)).then((json) => new Stats(JSON.parse(json))); },
    async mkdtemp(prefix) {
      const chars = 'abcdefghijklmnopqrstuvwxyz0123456789';
      for (let attempt = 0; attempt < 20; attempt++) {
        let suffix = '';
        for (let i = 0; i < 6; i++) suffix += chars[Math.floor(Math.random() * chars.length)];
        const path = String(prefix) + suffix;
        try { await promises.stat(path); } catch { await promises.mkdir(path); return path; }
      }
      throw new Error('mkdtemp: could not find a free name for ' + prefix);
    },
    async chmod(path, mode) {
      try { __fs_chmod_sync(pathOf(path), (typeof mode === 'number' ? mode : parseInt(mode, 8)).toString(8)); } catch (error) { throw coded(error); }
    },
    async symlink(target, path) {
      try { __fs_symlink_sync(String(target), pathOf(path)); } catch (error) { throw coded(error); }
    },
    async readlink(path) {
      try { return __fs_readlink_sync(pathOf(path)); } catch (error) { throw coded(error); }
    },
    async link(existing, path) {
      try { __fs_link_sync(pathOf(existing), pathOf(path)); } catch (error) { throw coded(error); }
    },
    // cp: a tree copy, walked here because Node's cp is a walk too. options are accepted for
    // shape; the behaviour is the default one (an existing target is overwritten, symlinks are
    // copied as links, not followed).
    async cp(from, to, options) {
      void options;
      const source = pathOf(from);
      const target = pathOf(to);
      const info = await promises.lstat(source);
      if (info.isSymbolicLink()) {
        const link = await promises.readlink(source);
        await promises.symlink(link, target);
        return;
      }
      if (info.isDirectory()) {
        await promises.mkdir(target, { recursive: true });
        for (const entry of await promises.readdir(source, { withFileTypes: true })) {
          await promises.cp(source + '/' + entry.name, target + '/' + entry.name);
        }
        return;
      }
      await promises.copyFile(source, target);
    },
    async opendir(path) { return new Dir(pathOf(path)); },
    access(path, mode = constants.F_OK) {
      const bits = typeof mode === 'number' ? mode : accessBits(mode);
      return __fs_access(pathOf(path), bits).then(() => undefined);
    },
    async open(path, flags = 'r', mode = 0o666) {
      try { return new FileHandle(Number(__fs_open_sync(pathOf(path), String(flags), mode))); } catch (error) { throw coded(error); }
    },
    async exists(path) {
      try { await promises.stat(path); return true; } catch { return false; }
    },
  };

  // opendir: Node's Dir. The entries are read once, on the first read(), and iteration is over
  // that snapshot -- so a directory that changes while it is being walked does not shuffle the walk.
  class Dir {
    constructor(path) {
      this.path = path;
      this.__entries = null;
      this.__index = 0;
      this.__closed = false;
    }
    async read() {
      if (this.__closed) return null;
      if (this.__entries === null) this.__entries = await promises.readdir(this.path, { withFileTypes: true });
      if (this.__index >= this.__entries.length) { this.__closed = true; return null; }
      return this.__entries[this.__index++];
    }
    async close() { this.__closed = true; }
    async *[Symbol.asyncIterator]() {
      for (;;) {
        const entry = await this.read();
        if (entry === null) return;
        yield entry;
      }
    }
  }

  // fs.watch: a polling watcher. There is no inotify behind this: every interval it reads the
  // directory and compares it with the last reading, so the cost is one readdir per tick and the
  // latency is up to one interval (100ms). What it reports is Node's two event names:
  //   'rename'  an entry appeared or disappeared (Node's name for both)
  //   'change'  an entry that is still there has a different size or modification time
  // The first reading is taken when the watcher is made, so a write that happens before the
  // caller returns is not reported -- which is the same window Node has.
  class FSWatcher extends globalThis.EventEmitter {
    constructor(target, options, listener) {
      super();
      this._target = target;
      this._options = options || {};
      this._interval = Number(this._options.interval) > 0 ? Number(this._options.interval) : 100;
      this._closed = false;
      this._missing = false;
      this._snapshot = this._read();
      // Node calls the listener with (eventType, filename) for both names, so it is registered
      // for both rather than only for 'change'.
      if (typeof listener === 'function') {
        this.on('change', listener);
        this.on('rename', listener);
      }
      const tick = () => {
        if (this._closed) return;
        const next = this._read();
        const before = this._snapshot;
        this._snapshot = next;
        if (before === null || next === null) return;
        // Node hands the listener the event type as well as the name, so both are passed. The
        // listener registered by the constructor is on both event names, which is why one
        // occurrence produces exactly one call.
        for (const [name, mark] of next) {
          const old = before.get(name);
          if (old === undefined) this.emit('rename', 'rename', name);
          else if (old !== mark) this.emit('change', 'change', name);
        }
        for (const name of before.keys()) if (!next.has(name)) this.emit('rename', 'rename', name);
      };
      this._timer = setInterval(tick, this._interval);
      // persistent: false means "do not keep the process alive for me", which is unref in one word.
      if (this._options.persistent === false && typeof this._timer.unref === 'function') this._timer.unref();
    }

    _read() {
      const target = this._target;
      const marks = new Map();
      let info;
      try {
        info = JSON.parse(__fs_stat_sync(target, true));
      } catch (error) {
        if (!this._missing) {
          this._missing = true;
          this.emit('error', error);
        }
        return null;
      }
      this._missing = false;
      // stat's JSON carries the mode, not a directory flag; Stats is what knows how to read it.
      if (!new Stats(info).isDirectory()) {
        marks.set(target, info.mtimeMs + ':' + info.size);
        return marks;
      }
      let entries;
      try {
        entries = JSON.parse(__fs_readdir_sync(target));
      } catch (error) {
        this.emit('error', error);
        return null;
      }
      for (const entry of entries) {
        try {
          const stat = JSON.parse(__fs_stat_sync(target + '/' + entry.name, true));
          marks.set(entry.name, stat.mtimeMs + ':' + stat.size);
        } catch (error) {
          marks.set(entry.name, 'unreadable');
        }
      }
      return marks;
    }

    close() {
      if (this._closed) return;
      this._closed = true;
      clearInterval(this._timer);
      this.emit('close');
    }

    ref() {
      if (this._timer && typeof this._timer.ref === 'function') this._timer.ref();
      return this;
    }

    unref() {
      if (this._timer && typeof this._timer.unref === 'function') this._timer.unref();
      return this;
    }
  }

  const watch = (target, options, listener) => {
    if (typeof options === 'function') {
      listener = options;
      options = {};
    }
    return new FSWatcher(pathOf(target), options || {}, listener);
  };

  // Node's *Sync calls. They block the realm thread, which is what they are for: a script that wants
  // a file now should not have to become a state machine to get one.
  const modeOf = (mode) => (typeof mode === 'number' ? mode : parseInt(mode, 8));
  // 'rwx' means read+write+execute to access(2); 'r' alone is just read.
  const accessBits = (mode) => {
    if (typeof mode === 'number') return mode;
    let bits = 0;
    for (const letter of String(mode)) {
      if (letter === 'r') bits |= 4;
      else if (letter === 'w') bits |= 2;
      else if (letter === 'x') bits |= 1;
    }
    return bits;
  };
  const millisOf = (value) => {
    if (value === undefined || value === null) return Date.now();
    if (value instanceof Date) return value.getTime();
    if (typeof value === 'number') return value * 1000;
    const parsed = Date.parse(String(value));
    return Number.isNaN(parsed) ? Date.now() : parsed;
  };
  const sync = {
    readdirSync(path, options) {
      const withTypes = !!(options && typeof options === 'object' && options.withFileTypes);
      const parent = pathOf(path);
      const json = __fs_readdir_sync(parent);
      return withTypes ? direntsOf(json, parent) : JSON.parse(json).map((item) => item.name);
    },
    statSync(path, options) {
      try { return new Stats(JSON.parse(__fs_stat_sync(pathOf(path), true))); } catch (error) {
        if (options && options.throwIfNoEntry === false && /^ENOENT\b/.test(String(error && error.message))) return undefined;
        throw error;
      }
    },
    lstatSync(path, options) {
      try { return new Stats(JSON.parse(__fs_stat_sync(pathOf(path), false))); } catch (error) {
        if (options && options.throwIfNoEntry === false && /^ENOENT\b/.test(String(error && error.message))) return undefined;
        throw error;
      }
    },
    fsyncSync(fd) { __fs_fsync_sync(fd, 0); },
    fdatasyncSync(fd) { __fs_fsync_sync(fd, 1); },
    ftruncateSync(fd, length = 0) { __fs_ftruncate_sync(fd, length); },
    fstatSync(fd) { return new Stats(JSON.parse(__fs_fstat_sync(fd))); },
    existsSync(path) {
      try {
        __fs_stat_sync(pathOf(path), true);
        return true;
      } catch (error) {
        return false;
      }
    },
    mkdirSync(path, options) {
      const [recursive, mode] = mkdirArgs(options);
      __fs_mkdir_sync(pathOf(path), recursive, mode);
    },
    // access(mode): Node's constants are the access(2) bits, and a string of letters is accepted
    // here because that is what a hand-written check usually looks like.
    accessSync(path, mode = constants.F_OK) {
      const bits = typeof mode === 'number' ? mode : accessBits(mode);
      return __fs_access_sync(pathOf(path), bits);
    },
    unlinkSync(path) { __fs_unlink_sync(pathOf(path)); },
    rmdirSync(path, options) {
      const recursive = !!(options && typeof options === 'object' && options.recursive);
      __fs_rmdir_sync(pathOf(path), recursive);
    },
    copyFileSync(from, to) { __fs_copy_sync(pathOf(from), pathOf(to)); },
    truncateSync(path, length = 0) { __fs_truncate_sync(pathOf(path), length); },
    // Node reads a bare number as seconds and a Date as itself; both land here as milliseconds.
    utimesSync(path, atime, mtime) {
      __fs_utimes_sync(pathOf(path), millisOf(atime), millisOf(mtime));
    },
    writeFileSync(path, data, options) {
      const encoding = typeof options === 'string' ? options : options && options.encoding;
      __fs_write_file_sync(pathOf(path), dataOf(data, encoding), options && options.flag === 'a');
    },
    appendFileSync(path, data, options) {
      const encoding = typeof options === 'string' ? options : options && options.encoding;
      __fs_write_file_sync(pathOf(path), dataOf(data, encoding), true);
    },
    // Streams over the synchronous calls. Writable/Readable are looked up when called, because the
    // stream module is installed after this one.
    createWriteStream(path, options) {
      const target = pathOf(path);
      const flags = typeof options === 'object' && options ? options.flags : undefined;
      const encoding = typeof options === 'string' ? options : options && options.encoding;
      let append = flags === 'a' || flags === 'a+';
      return new globalThis.__stream_module.Writable({
        write(chunk, enc, callback) {
          try {
            __fs_write_file_sync(target, dataOf(chunk, typeof chunk === 'string' ? (encoding || enc) : undefined), append);
            append = true;
            callback();
          } catch (error) { callback(error); }
        },
        final(callback) {
          try { if (!append) __fs_write_file_sync(target, dataOf('', undefined), false); callback(); } catch (error) { callback(error); }
        },
      });
    },
    // The bytes, read once, then handed out in highWaterMark pieces; `start`/`end` (inclusive) and
    // `encoding` as node takes them.
    createReadStream(path, options) {
      const target = pathOf(path);
      const settings = typeof options === 'string' ? { encoding: options } : (options || {});
      const size = settings.highWaterMark > 0 ? settings.highWaterMark : 65536;
      let data = null;
      let at = 0;
      const stream = new globalThis.__stream_module.Readable({
        read() {
          try {
            if (data === null) {
              const all = Buffer.from(__fs_read_bytes_sync(target));
              const first = Number.isInteger(settings.start) ? settings.start : 0;
              const last = Number.isInteger(settings.end) ? settings.end + 1 : all.length;
              data = all.subarray(first, Math.max(first, last));
            }
            if (at >= data.length) { this.push(null); return; }
            const piece = data.subarray(at, at + size);
            at += piece.length;
            this.push(piece);
          } catch (error) { this.destroy(coded(error)); }
        },
      });
      if (settings.encoding) stream.setEncoding(settings.encoding);
      stream.path = target;
      return stream;
    },
    realpathSync(path) { return __fs_realpath_sync(pathOf(path)); },
    renameSync(from, to) { __fs_rename_sync(pathOf(from), pathOf(to)); },
    rmSync(path, options) { const o = options || {}; __fs_rm_sync(pathOf(path), (o.recursive ? 'r' : '') + (o.force ? 'f' : '')); },
    symlinkSync(target, path) { __fs_symlink_sync(String(target), pathOf(path)); },
    readlinkSync(path) { return __fs_readlink_sync(pathOf(path)); },
    linkSync(from, to) { __fs_link_sync(pathOf(from), pathOf(to)); },
    mkdtempSync(prefix) {
      const chars = 'abcdefghijklmnopqrstuvwxyz0123456789';
      for (let attempt = 0; attempt < 20; attempt++) {
        let suffix = '';
        for (let i = 0; i < 6; i++) suffix += chars[Math.floor(Math.random() * chars.length)];
        const path = String(prefix) + suffix;
        if (!sync.existsSync(path)) { sync.mkdirSync(path); return path; }
      }
      throw new Error('mkdtempSync: no free name for ' + prefix);
    },
    openSync(path, flags = 'r', mode = 0o666) { return Number(__fs_open_sync(pathOf(path), String(flags), modeOf(mode))); },
    closeSync(fd) { __fs_close_sync(fd); },
    readSync(fd, buffer, offsetOrOptions, length, position) {
      let offset = offsetOrOptions;
      if (offset !== null && typeof offset === 'object') ({ offset = 0, length, position } = offset);
      offset = offset || 0;
      if (length === undefined || length === null) length = buffer.byteLength - offset;
      const where = position === undefined || position === null || position === -1 ? -1 : Number(position);
      const got = new Uint8Array(__fs_read_sync(fd, length, where));
      new Uint8Array(buffer.buffer, buffer.byteOffset + offset, got.length).set(got);
      return got.length;
    },
    writeSync(fd, data, a, b, c) {
      if (typeof data === 'string') {
        const position = typeof a === 'number' ? a : -1;
        return Number(__fs_write_fd_sync(fd, dataOf(data, typeof b === 'string' ? b : 'utf8'), position));
      }
      const view = new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
      const offset = typeof a === 'number' ? a : 0;
      const length = typeof b === 'number' ? b : view.length - offset;
      const position = typeof c === 'number' ? c : -1;
      return Number(__fs_write_fd_sync(fd, view.slice(offset, offset + length), position));
    },
    chmodSync(path, mode) { __fs_chmod_sync(pathOf(path), (typeof mode === 'number' ? mode : parseInt(mode, 8)).toString(8)); },
    readFileSync(path, options) {
      // Node's two answers: no encoding gives a Buffer, an encoding gives text. The text read is
      // only taken when an encoding was asked for, so a binary file never has to survive UTF-8.
      const encoding = typeof options === 'string'
        ? options
        : (options && typeof options === 'object' ? options.encoding : undefined);
      if (encoding === undefined || encoding === null) {
        return Buffer.from(__fs_read_bytes_sync(pathOf(path)));
      }
      const text = __fs_read_file_sync(pathOf(path));
      return String(encoding).replace(/-/g, '').toLowerCase() === 'utf8'
        ? text
        : Buffer.from(text).toString(encoding);
    },
  };

  // Host errors arrive as 'ENOENT: message'; Node's carry the same text as error.code and a name of Error.
  for (const key of Object.keys(sync)) {
    const original = sync[key];
    if (typeof original !== 'function' || key.startsWith('create')) continue;
    sync[key] = function (...args) {
      try { return original.apply(this, args); } catch (error) {
        if (error && typeof error.message === 'string' && error.code === undefined) {
          const m = /^([A-Z][A-Z0-9]{1,15}): /.exec(error.message);
          if (m) error.code = m[1];
        }
        throw error;
      }
    };
  }

  // For convenience in the probe: scripts can just use fs.readFile(...) directly. The official API goes through import.
  globalThis.fs = promises;
  globalThis.__fs_promises = promises;
  globalThis.__fs_sync = sync;
  promises.constants = constants;
  promises.FileHandle = FileHandle;
  // Node's callback API: fs.readdir(path, options, callback). With no callback the promise comes back,
  // which is what the promise-style top-level names here have always done.
  const withCallback = (name) => {
    const original = promises[name];
    return function (...args) {
      const last = args[args.length - 1];
      if (typeof last !== 'function') return original.apply(this, args);
      const callback = args.pop();
      original.apply(this, args).then((value) => callback(null, value), (error) => callback(error));
    };
  };
  const callbackNames = ['readFile', 'writeFile', 'appendFile', 'mkdir', 'rm', 'unlink', 'rmdir', 'rename', 'copyFile', 'realpath', 'readdir', 'stat', 'lstat', 'mkdtemp', 'chmod', 'access', 'open', 'symlink', 'readlink'];
  const callbacks = {};
  for (const name of callbackNames) if (typeof promises[name] === 'function') callbacks[name] = withCallback(name);
  // fs.exists(path, cb) is Node's odd one: cb(boolean), no error argument. Without a callback the
  // promise comes back, like the other promise-style top-level names.
  callbacks.exists = function (path, callback) {
    if (typeof callback !== 'function') return promises.exists(path);
    promises.exists(path).then((found) => callback(found));
  };
  globalThis.__fs_module = { promises, watch, ...sync, ...promises, ...callbacks, constants, Stats, Dirent, Dir };
  // `import fs from 'node:fs'` is the whole module, as in node; `fs.readFile` stays the promise one.
  globalThis.__fs_module.default = globalThis.__fs_module;
})();
